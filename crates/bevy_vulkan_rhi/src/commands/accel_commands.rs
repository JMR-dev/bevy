//! Recording acceleration structure builds, copies and property queries.
//! Each is checked against the structures' levels and last recorded
//! builds, and retains what it reads and writes.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::queue_rules::COMPUTE;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::accel::{
    attached_micromaps, build_info, check_compaction, check_scratch, check_update,
    check_update_forms, functions, sized_geometries, AccelError, AccelerationStructure,
    BufferSlice, BuildDesc, BuildRecord, BuiltState, Form, Generation, Geometry, Level,
    RawGeometries, Shape,
};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};

/// How a copy lays out the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyMode {
    /// An exact copy, into a structure at least as large.
    Clone,
    /// A compacted copy, into a structure of the compacted size a query
    /// reported.
    Compact,
}

impl CommandRecorder<'_> {
    /// Builds or updates `build.destination`.
    ///
    /// # Safety
    ///
    /// - The inputs must hold what the geometries describe: positions up to
    ///   `max_vertex`, indices below it, and instances naming only
    ///   `bottom_levels`, which must be built before this runs.
    /// - An update must name either no `bottom_levels`, which keeps those
    ///   of its source, or all that its instances name afterward. Any others
    ///   are let go of.
    /// - Every earlier use of `destination`, on any queue, must be ordered
    ///   before this, rays traced through a top level that instances it
    ///   included. What its old contents named is let go of once this has
    ///   finished.
    /// - An instance may set `DISABLE_OPACITY_MICROMAPS_EXT` only if its
    ///   bottom level was built with `ALLOW_DISABLE_OPACITY_MICROMAPS_EXT`.
    ///   It may set that or `FORCE_OPACITY_MICROMAP_2_STATE_EXT` only if the
    ///   `micromap` feature is enabled.
    /// - When this runs, an update's source and each attached micromap must
    ///   hold what was last recorded into them before this, since the
    ///   checks here go by that. A list that was dropped or refused counts
    ///   as recorded.
    /// - An attached micromap's indices, with its base triangle added,
    ///   must name its triangles or be special values. Without indices,
    ///   a micromap that was deserialized, or copied from one that was,
    ///   must hold a triangle for each of the geometry's from the base
    ///   triangle on. The usage counts must be those of the micromap
    ///   triangles the geometry uses.
    /// - The structure and its copies go on reading the micromaps it
    ///   attaches. Once such a micromap is written again, the structure and
    ///   each copy must be rebuilt, or updated if their flags allow such a
    ///   change, before any other use.
    /// - An update's indices must be the ones its source was last built
    ///   with, and it must keep active primitives active and inactive
    ///   ones inactive.
    /// - An update must attach a micromap to each geometry that had one in
    ///   the original build, and to no other. It must be the same micromap
    ///   unless that build had `ALLOW_OPACITY_MICROMAP_UPDATE_EXT` or
    ///   `ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT`.
    /// - Barriers must order writes of the inputs before the build, and
    ///   the build before any use of the structure or the scratch memory.
    pub unsafe fn build_acceleration_structure(
        &mut self,
        build: &BuildDesc<'_>,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let device = self.device_shared();
        let fns = functions(device)?;
        self.require_own_build(build)?;
        let checked = check_build(device, build)?;
        let source = build.mode.source();
        let destination = build.destination;
        let mode = match source {
            Some(_) => vk::BuildAccelerationStructureModeKHR::UPDATE,
            None => vk::BuildAccelerationStructureModeKHR::BUILD,
        };
        let raw = &checked.raw;
        let mut info = build_info(destination.level(), build.flags, &raw.geometries)
            .mode(mode)
            .dst_acceleration_structure(destination.raw())
            .scratch_data(vk::DeviceOrHostAddressKHR {
                device_address: checked.scratch,
            });
        if let Some(source) = source {
            info = info.src_acceleration_structure(source.raw());
        }
        // SAFETY: the build was checked against the structures and the
        // device, in the form recorded here; the caller vouches for the
        // inputs and ordering.
        unsafe { fns.cmd_build_acceleration_structures(self.raw(), &[info], &[&raw.ranges]) };
        for input in build.geometries.iter().flat_map(Geometry::inputs) {
            self.buffers.push(input.buffer.clone());
        }
        self.buffers.push(build.scratch.buffer.clone());
        if let Some(source) = source {
            self.retain(source.clone());
        }
        self.note_structure_write(destination, checked.record);
        Ok(())
    }

    /// Copies `source` into `destination`, whole or compacted.
    ///
    /// # Safety
    ///
    /// - When this runs, `source` must hold what was last recorded into it
    ///   before this, since the checks here go by that, and so does what
    ///   `destination` keeps alive. A list that was dropped or refused
    ///   counts as recorded.
    /// - Every earlier use of `destination`, on any queue, must be ordered
    ///   before this, rays traced through a top level that instances it
    ///   included. What its old contents named is let go of once this has
    ///   finished.
    /// - A compacting copy's destination must be at least the compacted size
    ///   a query reported for the source.
    /// - Barriers must order the source's build before the copy, and the
    ///   copy before any use of the destination.
    pub unsafe fn copy_acceleration_structure(
        &mut self,
        source: &Arc<AccelerationStructure>,
        destination: &Arc<AccelerationStructure>,
        mode: CopyMode,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_structure(source)?;
        self.require_own_structure(destination)?;
        let copied = check_copy(source, destination, mode)?;
        let raw_mode = match mode {
            CopyMode::Clone => vk::CopyAccelerationStructureModeKHR::CLONE,
            CopyMode::Compact => vk::CopyAccelerationStructureModeKHR::COMPACT,
        };
        let info = vk::CopyAccelerationStructureInfoKHR::default()
            .src(source.raw())
            .dst(destination.raw())
            .mode(raw_mode);
        // SAFETY: the copy was checked; the caller vouches for ordering.
        unsafe { fns.cmd_copy_acceleration_structure(self.raw(), &info) };
        self.note_structure_write(destination, copied);
        self.retain(source.clone());
        Ok(())
    }

    /// Writes a property of each of `structures` into `pool`'s queries
    /// from `first`: their compacted, serialized or current sizes.
    ///
    /// # Safety
    ///
    /// - When this runs, each structure must hold what was last recorded into
    ///   it before this, since the checks here go by that.
    /// - The queries must be reset, and barriers must order the structures'
    ///   builds before the query.
    pub unsafe fn write_acceleration_structure_properties(
        &mut self,
        structures: &[&Arc<AccelerationStructure>],
        pool: &Arc<QueryPool>,
        first: u32,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        for structure in structures {
            self.require_own_structure(structure)?;
        }
        self.require_own_pool(pool)?;
        check_properties(structures, pool, first)?;
        let handles: Vec<_> = structures.iter().map(|structure| structure.raw()).collect();
        // SAFETY: the structures are built and the queries fit the pool;
        // the caller vouches for the reset and ordering.
        unsafe {
            fns.cmd_write_acceleration_structures_properties(
                self.raw(),
                &handles,
                pool.kind().raw(),
                pool.raw(),
                first,
            );
        }
        for structure in structures {
            self.retain((*structure).clone());
        }
        self.retain(pool.clone());
        Ok(())
    }

    /// Refuses a build that names any other device's object.
    fn require_own_build(&self, build: &BuildDesc<'_>) -> Result<(), CommandError> {
        self.require_own_structure(build.destination)?;
        if let Some(source) = build.mode.source() {
            self.require_own_structure(source)?;
        }
        for bottom in build.bottom_levels {
            self.require_own_structure(bottom)?;
        }
        for input in build.geometries.iter().flat_map(Geometry::inputs) {
            self.require_own_buffer(input.buffer)?;
        }
        for micromap in attached_micromaps(build.geometries) {
            self.require_own_micromap(micromap)?;
        }
        self.require_own_buffer(build.scratch.buffer)
    }

    /// Checks acceleration structure and micromap commands may record here.
    pub(super) fn check_build_scope(&self) -> Result<(), CommandError> {
        self.require_queue(COMPUTE)?;
        match self.rendering {
            Some(_) => Err(CommandError::InsideRendering(
                "acceleration structure commands",
            )),
            None => Ok(()),
        }
    }
}

/// A build that passed its checks: what to record, and what that leaves.
struct CheckedBuild<'a> {
    /// The geometries, in the form they were checked in.
    raw: RawGeometries<'a>,
    scratch: vk::DeviceAddress,
    /// What the build leaves in its destination.
    record: BuildRecord,
}

/// Checks a build: its bottom levels, an update's source, the geometries,
/// the destination's size and the scratch memory, in that order.
fn check_build<'a>(
    device: &DeviceShared,
    build: &BuildDesc<'a>,
) -> Result<CheckedBuild<'a>, VulkanError> {
    let destination = build.destination;
    let level = destination.level();
    let shapes: Vec<Shape> = build.geometries.iter().map(Geometry::shape).collect();
    check_bottom_levels(level, build.bottom_levels)?;
    let forms: Vec<Form> = build.geometries.iter().map(Form::new).collect();
    let updated = match build.mode.source() {
        Some(source) => Some(check_source(source, build.flags, &shapes, &forms)?),
        None => None,
    };
    let compacted_size = updated.as_ref().and_then(|record| record.compacted_size);
    let sized = sized_geometries(device, level, build.flags, build.geometries)?;
    check_structure_size(destination, sized.sizes.structure, compacted_size)?;
    let needed = match updated {
        Some(_) => sized.sizes.update_scratch,
        None => sized.sizes.build_scratch,
    };
    let scratch = scratch_address(&build.scratch, needed, sized.scratch_alignment)?;
    let state = BuiltState {
        flags: build.flags,
        shapes,
    };
    let record = BuildRecord {
        state,
        forms,
        compacted_size,
        generation: generation_of(build, updated),
    };
    Ok(CheckedBuild {
        raw: sized.raw,
        scratch,
        record,
    })
}

/// Checks `destination` holds a structure of `built_size` bytes. Updating
/// a compacted structure needs no more than its `compacted_size`.
fn check_structure_size(
    destination: &AccelerationStructure,
    built_size: u64,
    compacted_size: Option<u64>,
) -> Result<(), AccelError> {
    let needed = compacted_size.map_or(built_size, |size| size.min(built_size));
    if destination.size() < needed {
        return Err(AccelError::TooSmall {
            what: "the structure",
            size: destination.size(),
            needed,
        });
    }
    Ok(())
}

/// The address of `scratch`, after checking that it is storage memory on
/// a multiple of `alignment` that holds the `needed` bytes.
fn scratch_address(
    scratch: &BufferSlice<'_>,
    needed: u64,
    alignment: u64,
) -> Result<vk::DeviceAddress, VulkanError> {
    if !scratch
        .buffer
        .usage()
        .contains(vk::BufferUsageFlags::STORAGE_BUFFER)
    {
        return Err(AccelError::Invalid("scratch needs STORAGE_BUFFER usage").into());
    }
    let address = scratch.address()?;
    check_scratch(address, scratch.len(), needed, alignment)?;
    Ok(address)
}

/// What `build` leaves its destination reading: what it names, or what was
/// recorded into its source, `updated`, for an update that names nothing.
fn generation_of(build: &BuildDesc<'_>, updated: Option<BuildRecord>) -> Arc<Generation> {
    let named = Generation::named_by(build);
    match updated {
        Some(source) if named.is_empty() => source.generation,
        _ => Arc::new(named),
    }
}

/// Checks an update of `source`, returning what was last recorded into it.
fn check_source(
    source: &AccelerationStructure,
    flags: vk::BuildAccelerationStructureFlagsKHR,
    shapes: &[Shape],
    forms: &[Form],
) -> Result<BuildRecord, AccelError> {
    let record = source.record();
    check_update(record.as_ref().map(|record| &record.state), flags, shapes)?;
    let Some(record) = record else {
        unreachable!("an update of a source never built was refused");
    };
    check_update_forms(&record.forms, forms)?;
    Ok(record)
}

/// Checks that only a top level names bottom levels, and only those.
pub(super) fn check_bottom_levels(
    level: Level,
    bottom_levels: &[&Arc<AccelerationStructure>],
) -> Result<(), AccelError> {
    if level == Level::Bottom && !bottom_levels.is_empty() {
        return Err(AccelError::Invalid("a bottom level instances nothing"));
    }
    if bottom_levels
        .iter()
        .any(|bottom| bottom.level() != Level::Bottom)
    {
        return Err(AccelError::Invalid(
            "a top level instances bottom levels only",
        ));
    }
    Ok(())
}

/// Checks a copy, returning what it leaves in `destination`.
fn check_copy(
    source: &AccelerationStructure,
    destination: &AccelerationStructure,
    mode: CopyMode,
) -> Result<BuildRecord, AccelError> {
    if source.raw() == destination.raw() {
        return Err(AccelError::Invalid(
            "a copy's source and destination differ",
        ));
    }
    if source.level() != destination.level() {
        return Err(AccelError::Invalid("a copy keeps the structure's level"));
    }
    let record = source.record();
    if mode == CopyMode::Compact {
        check_compaction(record.as_ref().map(|record| &record.state))?;
    }
    let Some(record) = record else {
        return Err(AccelError::Invalid("a copy needs a built source"));
    };
    match mode {
        CopyMode::Compact => Ok(BuildRecord {
            compacted_size: Some(destination.size()),
            ..record
        }),
        CopyMode::Clone if destination.size() < source.size() => Err(AccelError::TooSmall {
            what: "the copy's destination",
            size: destination.size(),
            needed: source.size(),
        }),
        CopyMode::Clone => Ok(record),
    }
}

fn check_properties(
    structures: &[&Arc<AccelerationStructure>],
    pool: &QueryPool,
    first: u32,
) -> Result<(), AccelError> {
    let compacted = match pool.kind() {
        QueryKind::AccelerationStructureCompactedSize => true,
        QueryKind::AccelerationStructureSerializationSize
        | QueryKind::AccelerationStructureSerializationBottomLevelPointers
        | QueryKind::AccelerationStructureSize => false,
        _ => {
            return Err(AccelError::Invalid(
                "the pool doesn't hold acceleration structure properties",
            ))
        }
    };
    if structures.is_empty() {
        return Err(AccelError::Invalid(
            "a property query names at least one structure",
        ));
    }
    let count = u32::try_from(structures.len()).unwrap_or(u32::MAX);
    if first.checked_add(count).is_none_or(|end| end > pool.size()) {
        return Err(AccelError::Invalid("the queries run past the pool"));
    }
    for structure in structures {
        let built = structure.built();
        if compacted {
            check_compaction(built.as_ref())?;
        } else if built.is_none() {
            return Err(AccelError::Invalid(
                "a property query needs a built structure",
            ));
        }
    }
    Ok(())
}
