//! Shader binding table layout: where each group's record goes, and the
//! regions a trace reads. Pure: no Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use super::RayTracingError;

/// The device's shader binding table limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbtLimits {
    /// Bytes of one group handle.
    pub handle_size: u32,
    /// The alignment of each record.
    pub handle_alignment: u32,
    /// The alignment of each region's start.
    pub base_alignment: u32,
    /// The largest stride between records.
    pub max_stride: u32,
}

/// Which pipeline groups fill each region, by group index.
#[derive(Clone, Copy, Debug)]
pub struct SbtGroups<'a> {
    /// The ray generation group.
    pub raygen: u32,
    /// Miss groups, by miss index.
    pub miss: &'a [u32],
    /// Hit groups, by hit group index.
    pub hit: &'a [u32],
    /// Callable groups, by callable index.
    pub callable: &'a [u32],
}

/// One region, relative to the table's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbtRegion {
    /// Bytes from the table's start.
    pub offset: u64,
    /// Bytes from one record to the next.
    pub stride: u64,
    /// Bytes of the whole region.
    pub size: u64,
}

impl SbtRegion {
    /// A region with no records, which a trace reads as none.
    pub const EMPTY: Self = Self {
        offset: 0,
        stride: 0,
        size: 0,
    };

    fn raw(self, base: vk::DeviceAddress) -> vk::StridedDeviceAddressRegionKHR {
        let device_address = if self.size == 0 {
            0
        } else {
            base + self.offset
        };
        vk::StridedDeviceAddressRegionKHR {
            device_address,
            stride: self.stride,
            size: self.size,
        }
    }
}

/// One of a table's four regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SbtRegionKind {
    /// The ray generation record.
    Raygen,
    /// Miss records.
    Miss,
    /// Hit group records.
    Hit,
    /// Callable records.
    Callable,
}

/// Where the four regions sit in a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbtLayout {
    /// The ray generation record.
    pub raygen: SbtRegion,
    /// Miss records.
    pub miss: SbtRegion,
    /// Hit group records.
    pub hit: SbtRegion,
    /// Callable records.
    pub callable: SbtRegion,
    /// Bytes of the whole table.
    pub size: u64,
    /// Bytes of the handle at each record's start.
    pub handle_size: u64,
}

impl SbtLayout {
    /// Lays out `groups`, each record holding a handle and `data` bytes of
    /// the caller's own after it.
    pub fn new(
        limits: &SbtLimits,
        groups: &SbtGroups<'_>,
        data: u32,
    ) -> Result<Self, RayTracingError> {
        let stride = record_stride(limits, data)?;
        let base = u64::from(limits.base_alignment);
        let mut end = 0_u64;
        let mut region = |count: usize| {
            if count == 0 {
                return SbtRegion::EMPTY;
            }
            let offset = end.next_multiple_of(base);
            let size = count as u64 * stride;
            end = offset + size;
            SbtRegion {
                offset,
                stride,
                size,
            }
        };
        let raygen = region(1);
        let miss = region(groups.miss.len());
        let hit = region(groups.hit.len());
        let callable = region(groups.callable.len());
        Ok(Self {
            raygen,
            miss,
            hit,
            callable,
            size: end,
            handle_size: u64::from(limits.handle_size),
        })
    }

    /// The table's bytes: each group's handle, from `handles` in pipeline
    /// group order, at the start of its record; the rest zero.
    pub fn fill(&self, groups: &SbtGroups<'_>, handles: &[u8]) -> Result<Vec<u8>, RayTracingError> {
        let handle_size = self.handle_size;
        let mut table = vec![0_u8; usize::try_from(self.size).unwrap_or(usize::MAX)];
        let placements = [
            (self.raygen, core::slice::from_ref(&groups.raygen)),
            (self.miss, groups.miss),
            (self.hit, groups.hit),
            (self.callable, groups.callable),
        ];
        for (region, members) in placements {
            for (index, &group) in members.iter().enumerate() {
                let size = record_handle_size(handles, handle_size, group)?;
                let source = &handles[group as usize * size..][..size];
                let start = (region.offset + index as u64 * region.stride) as usize;
                table[start..start + size].copy_from_slice(source);
            }
        }
        Ok(table)
    }

    /// Where `len` bytes of data for record `index` of `kind` start in the
    /// table, after the record's handle.
    pub fn data_offset(
        &self,
        kind: SbtRegionKind,
        index: u32,
        len: usize,
    ) -> Result<u64, RayTracingError> {
        let region = match kind {
            SbtRegionKind::Raygen => self.raygen,
            SbtRegionKind::Miss => self.miss,
            SbtRegionKind::Hit => self.hit,
            SbtRegionKind::Callable => self.callable,
        };
        let start = u64::from(index) * region.stride;
        if start >= region.size {
            return Err(RayTracingError::Invalid("a record past its region"));
        }
        if self.handle_size + len as u64 > region.stride {
            return Err(RayTracingError::Invalid("record data past its record"));
        }
        Ok(region.offset + start + self.handle_size)
    }

    /// The regions a trace reads, for a table at `base`.
    pub fn regions(
        &self,
        base: vk::DeviceAddress,
        limits: &SbtLimits,
    ) -> Result<[vk::StridedDeviceAddressRegionKHR; 4], RayTracingError> {
        let alignment = u64::from(limits.base_alignment);
        if !base.is_multiple_of(alignment) {
            return Err(RayTracingError::Unaligned {
                what: "the table's address",
                value: base,
                alignment,
            });
        }
        Ok([self.raygen, self.miss, self.hit, self.callable].map(|region| region.raw(base)))
    }
}

/// The stride of a record holding a handle and `data` bytes.
fn record_stride(limits: &SbtLimits, data: u32) -> Result<u64, RayTracingError> {
    let alignment = u64::from(limits.handle_alignment.max(1));
    let stride = (u64::from(limits.handle_size) + u64::from(data)).next_multiple_of(alignment);
    let max = u64::from(limits.max_stride);
    if stride > max {
        return Err(RayTracingError::Limit {
            what: "a record's stride",
            value: stride,
            max,
        });
    }
    Ok(stride)
}

/// The size of one handle in `handles`, checking `group` has one.
fn record_handle_size(
    handles: &[u8],
    handle_size: u64,
    group: u32,
) -> Result<usize, RayTracingError> {
    let size = usize::try_from(handle_size).unwrap_or(usize::MAX);
    let end = (group as usize + 1).checked_mul(size);
    match end {
        Some(end) if size > 0 && end <= handles.len() => Ok(size),
        _ => Err(RayTracingError::Invalid(
            "a group past the pipeline's handles",
        )),
    }
}
