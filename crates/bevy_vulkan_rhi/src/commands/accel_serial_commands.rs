//! Recording acceleration structure serialization into memory and
//! deserialization back out of it.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::accel_commands::check_bottom_levels;
use super::recorder::CommandRecorder;
use crate::accel::{
    check_address, functions, AccelError, AccelerationStructure, BufferSlice, BuildRecord,
    BuiltState, Generation, SERIAL_ALIGNMENT,
};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Serializes `source` into memory at `destination`, in the layout
    /// [`SerializedHeader`](crate::accel::SerializedHeader) reads.
    ///
    /// # Safety
    ///
    /// - When this runs, `source` must hold what was last recorded into it
    ///   before this, since the checks here go by that.
    /// - `destination` must hold the serialized size a query reported.
    /// - Barriers must order the source's build before this, and this
    ///   before any use of the memory.
    pub unsafe fn serialize_acceleration_structure(
        &mut self,
        source: &Arc<AccelerationStructure>,
        destination: BufferSlice<'_>,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_structure(source)?;
        self.require_own_buffer(destination.buffer)?;
        if source.built().is_none() {
            return Err(AccelError::Invalid("only a built structure serializes").into());
        }
        let address = serial_address("the serialized memory", destination)?;
        let info = vk::CopyAccelerationStructureToMemoryInfoKHR::default()
            .src(source.raw())
            .dst(vk::DeviceOrHostAddressKHR {
                device_address: address,
            })
            .mode(vk::CopyAccelerationStructureModeKHR::SERIALIZE);
        // SAFETY: the source is built and the address aligned; the caller
        // vouches for the memory's size and the ordering.
        unsafe { fns.cmd_copy_acceleration_structure_to_memory(self.raw(), &info) };
        self.retain(source.clone());
        self.buffers.push(destination.buffer.clone());
        Ok(())
    }

    /// Deserializes the structure at `source` into `destination`, which a
    /// top level's `bottom_levels` then stay alive for, until it is written
    /// again.
    ///
    /// # Safety
    ///
    /// - The memory must hold a serialized structure of `destination`'s
    ///   level that
    ///   [`AccelerationStructure::is_compatible`] accepts, and
    ///   `destination` must be at least its deserialized size.
    /// - The data must hold no blocks for `VK_KHR_opacity_micromap`, which
    ///   this crate doesn't support. Structures serialized here have none.
    /// - A top level's bottom-level handles must name `bottom_levels`.
    /// - Every earlier use of `destination`, on any queue, must be ordered
    ///   before this, rays traced through a top level that instances it
    ///   included. What its old contents named is let go of once this has
    ///   finished.
    /// - If the original attached micromaps, each must be deserialized from
    ///   its own serialized data before the destination is copied,
    ///   serialized or traced through. The destination and its copies go on
    ///   reading those micromaps, so each must then be kept, unchanged,
    ///   until none of them is used any more.
    /// - Barriers must order writes of the memory before this, and this
    ///   before any use of the destination.
    pub unsafe fn deserialize_acceleration_structure(
        &mut self,
        source: BufferSlice<'_>,
        destination: &Arc<AccelerationStructure>,
        bottom_levels: &[&Arc<AccelerationStructure>],
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_buffer(source.buffer)?;
        for structure in bottom_levels.iter().chain([&destination]) {
            self.require_own_structure(structure)?;
        }
        check_bottom_levels(destination.level(), bottom_levels)?;
        let address = serial_address("the serialized structure", source)?;
        let info = vk::CopyMemoryToAccelerationStructureInfoKHR::default()
            .src(vk::DeviceOrHostAddressConstKHR {
                device_address: address,
            })
            .dst(destination.raw())
            .mode(vk::CopyAccelerationStructureModeKHR::DESERIALIZE);
        // SAFETY: the address is aligned; the caller vouches for the
        // data, the destination's size and the ordering.
        unsafe { fns.cmd_copy_memory_to_acceleration_structure(self.raw(), &info) };
        self.buffers.push(source.buffer.clone());
        // How the original was built isn't known, so neither updates nor
        // compaction are allowed.
        let state = BuiltState {
            flags: vk::BuildAccelerationStructureFlagsKHR::empty(),
            shapes: Vec::new(),
        };
        let built = BuildRecord {
            state,
            forms: Vec::new(),
            compacted_size: None,
            generation: Arc::new(Generation::of_bottom_levels(bottom_levels)),
        };
        self.note_structure_write(destination, built);
        Ok(())
    }
}

fn serial_address(what: &'static str, slice: BufferSlice<'_>) -> Result<u64, VulkanError> {
    let address = slice.address()?;
    check_address(what, address, SERIAL_ALIGNMENT)?;
    Ok(address)
}
