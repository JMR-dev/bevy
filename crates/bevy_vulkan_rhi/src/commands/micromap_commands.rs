//! Recording opacity micromap builds, copies and property queries. Each
//! is checked against the micromaps' last recorded builds, and retains
//! what it reads and writes. ash offers these commands only raw.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::recorder::CommandRecorder;
use super::CopyMode;
use crate::accel::{accel_limits, check_scratch, BufferSlice};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::micromap::{
    check_triangles, functions, micromap_build_sizes, micromap_limits, usage_counts, Micromap,
    MicromapBuildDesc, MicromapError, MicromapRecord, TRIANGLE_SIZE,
};
use crate::query::{QueryKind, QueryPool};

/// The alignment of a build's data and triangle array.
const INPUT_ALIGNMENT: u64 = 256;

impl CommandRecorder<'_> {
    /// Builds `build.destination` from its triangles and opacity data.
    ///
    /// # Safety
    ///
    /// - The triangle array must hold `build.triangles` packed, and the
    ///   data the bits they point at.
    /// - Barriers must order writes of the inputs before the build, and
    ///   the build before any use of the micromap or the scratch memory.
    pub unsafe fn build_micromap(
        &mut self,
        build: &MicromapBuildDesc<'_>,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let device = self.device_shared();
        let fns = functions(device)?;
        self.require_own_micromap(build.destination)?;
        for slice in [build.data, build.triangle_array, build.scratch] {
            self.require_own_buffer(slice.buffer)?;
        }
        check_build(device, build)?;
        let counts = usage_counts(build.triangles);
        let input = |slice: BufferSlice<'_>| -> Result<_, VulkanError> {
            Ok(vk::DeviceOrHostAddressConstKHR {
                device_address: slice.address()?,
            })
        };
        let info = vk::MicromapBuildInfoEXT::default()
            .ty(vk::MicromapTypeEXT::OPACITY_MICROMAP)
            .flags(build.flags)
            .mode(vk::BuildMicromapModeEXT::BUILD)
            .dst_micromap(build.destination.raw())
            .usage_counts(&counts)
            .data(input(build.data)?)
            .triangle_array(input(build.triangle_array)?)
            .triangle_array_stride(TRIANGLE_SIZE)
            .scratch_data(vk::DeviceOrHostAddressKHR {
                device_address: build.scratch.address()?,
            });
        // SAFETY: the build was checked against the micromap and device;
        // the caller vouches for the inputs and ordering.
        unsafe { (fns.fp().cmd_build_micromaps_ext)(self.raw(), 1, &info) };
        for slice in [build.data, build.triangle_array, build.scratch] {
            self.buffers.push(slice.buffer.clone());
        }
        self.retain(build.destination.clone());
        build.destination.note_build(MicromapRecord {
            flags: build.flags,
            triangles: Some(build.triangles.len() as u64),
        });
        Ok(())
    }

    /// Copies `source` into `destination`, whole or compacted.
    ///
    /// # Safety
    ///
    /// - When this runs, `source` must hold what was last recorded into it
    ///   before this, since the checks here go by that.
    /// - A compacting copy's destination must be at least the compacted size
    ///   a query reported for the source.
    /// - Barriers must order the source's build before the copy, and the
    ///   copy before any use of the destination.
    pub unsafe fn copy_micromap(
        &mut self,
        source: &Arc<Micromap>,
        destination: &Arc<Micromap>,
        mode: CopyMode,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_micromap(source)?;
        self.require_own_micromap(destination)?;
        let record = check_copy(source, destination, mode)?;
        let raw_mode = match mode {
            CopyMode::Clone => vk::CopyMicromapModeEXT::CLONE,
            CopyMode::Compact => vk::CopyMicromapModeEXT::COMPACT,
        };
        let info = vk::CopyMicromapInfoEXT::default()
            .src(source.raw())
            .dst(destination.raw())
            .mode(raw_mode);
        // SAFETY: the copy was checked; the caller vouches for ordering.
        unsafe { (fns.fp().cmd_copy_micromap_ext)(self.raw(), &info) };
        destination.note_build(record);
        self.retain(source.clone());
        self.retain(destination.clone());
        Ok(())
    }

    /// Writes the compacted or serialized size of each of `micromaps` into
    /// `pool`'s queries from `first`.
    ///
    /// # Safety
    ///
    /// - When this runs, each micromap must hold what was last recorded into
    ///   it before this, since the checks here go by that.
    /// - The queries must be reset, and barriers must order the micromaps'
    ///   builds before the query.
    pub unsafe fn write_micromap_properties(
        &mut self,
        micromaps: &[&Arc<Micromap>],
        pool: &Arc<QueryPool>,
        first: u32,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        for micromap in micromaps {
            self.require_own_micromap(micromap)?;
        }
        self.require_own_pool(pool)?;
        check_properties(micromaps, pool, first)?;
        let handles: Vec<_> = micromaps.iter().map(|micromap| micromap.raw()).collect();
        let count = u32::try_from(handles.len()).unwrap_or(u32::MAX);
        // SAFETY: the micromaps are built and the queries fit the pool;
        // the caller vouches for the reset and ordering.
        unsafe {
            (fns.fp().cmd_write_micromaps_properties_ext)(
                self.raw(),
                count,
                handles.as_ptr(),
                pool.kind().raw(),
                pool.raw(),
                first,
            );
        }
        for micromap in micromaps {
            self.retain((*micromap).clone());
        }
        self.retain(pool.clone());
        Ok(())
    }
}

/// Checks a build's triangles, inputs, destination and scratch.
fn check_build(device: &DeviceShared, build: &MicromapBuildDesc<'_>) -> Result<(), VulkanError> {
    check_triangles(build.triangles, build.data.len(), micromap_limits(device)?)?;
    check_input(build.data)?;
    check_input(build.triangle_array)?;
    let triangles = build.triangles.len() as u64 * TRIANGLE_SIZE;
    if build.triangle_array.len() < triangles {
        return Err(MicromapError::Invalid("the triangle array is short of the triangles").into());
    }
    let sizes = micromap_build_sizes(device, build.triangles, build.flags)?;
    if build.destination.size() < sizes.micromap {
        return Err(MicromapError::Invalid("the micromap is smaller than the build needs").into());
    }
    let scratch = &build.scratch;
    let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
    if !scratch.buffer.usage().contains(storage) {
        return Err(MicromapError::Invalid("scratch needs STORAGE_BUFFER usage").into());
    }
    // Micromap scratch follows the acceleration structure limit.
    let alignment = accel_limits(device)?.scratch_alignment;
    check_scratch(
        scratch.address()?,
        scratch.len(),
        sizes.build_scratch,
        alignment,
    )?;
    Ok(())
}

/// Checks a build input's usage and alignment.
fn check_input(slice: BufferSlice<'_>) -> Result<(), VulkanError> {
    let usage = vk::BufferUsageFlags::MICROMAP_BUILD_INPUT_READ_ONLY_EXT;
    if !slice.buffer.usage().contains(usage) {
        return Err(MicromapError::Invalid(
            "micromap inputs need MICROMAP_BUILD_INPUT_READ_ONLY usage",
        )
        .into());
    }
    if !slice.address()?.is_multiple_of(INPUT_ALIGNMENT) {
        return Err(MicromapError::Invalid("micromap inputs start on 256 bytes").into());
    }
    Ok(())
}

/// Checks a copy, returning what the destination ends up holding.
fn check_copy(
    source: &Micromap,
    destination: &Micromap,
    mode: CopyMode,
) -> Result<MicromapRecord, MicromapError> {
    if source.raw() == destination.raw() {
        return Err(MicromapError::Invalid(
            "a copy's source and destination differ",
        ));
    }
    let record = source
        .built()
        .ok_or(MicromapError::Invalid("a copy needs a built source"))?;
    match mode {
        CopyMode::Compact
            if !record
                .flags
                .contains(vk::BuildMicromapFlagsEXT::ALLOW_COMPACTION) =>
        {
            Err(MicromapError::Invalid(
                "compaction needs a source built with ALLOW_COMPACTION",
            ))
        }
        CopyMode::Clone if destination.size() < source.size() => Err(MicromapError::Invalid(
            "the copy's destination is smaller than its source",
        )),
        CopyMode::Compact | CopyMode::Clone => Ok(record),
    }
}

fn check_properties(
    micromaps: &[&Arc<Micromap>],
    pool: &QueryPool,
    first: u32,
) -> Result<(), MicromapError> {
    let compacted = match pool.kind() {
        QueryKind::MicromapCompactedSize => true,
        QueryKind::MicromapSerializationSize => false,
        _ => {
            return Err(MicromapError::Invalid(
                "the pool doesn't hold micromap properties",
            ))
        }
    };
    if micromaps.is_empty() {
        return Err(MicromapError::Invalid(
            "a property query names at least one micromap",
        ));
    }
    let count = u32::try_from(micromaps.len()).unwrap_or(u32::MAX);
    if first.checked_add(count).is_none_or(|end| end > pool.size()) {
        return Err(MicromapError::Invalid("the queries run past the pool"));
    }
    for micromap in micromaps {
        let record = micromap.built().ok_or(MicromapError::Invalid(
            "a property query needs a built micromap",
        ))?;
        if compacted
            && !record
                .flags
                .contains(vk::BuildMicromapFlagsEXT::ALLOW_COMPACTION)
        {
            return Err(MicromapError::Invalid(
                "a compacted size needs a micromap built with ALLOW_COMPACTION",
            ));
        }
    }
    Ok(())
}
