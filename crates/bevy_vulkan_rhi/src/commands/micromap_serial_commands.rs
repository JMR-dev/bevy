//! Recording opacity micromap serialization into memory and
//! deserialization back out of it. ash offers these commands only raw.

use alloc::sync::Arc;

use ash::vk;

use super::recorder::CommandRecorder;
use crate::accel::BufferSlice;
use crate::error::VulkanError;
use crate::micromap::{functions, Micromap, MicromapError, MicromapRecord};

/// The alignment of serialized micromap memory.
const SERIAL_ALIGNMENT: u64 = 256;

impl CommandRecorder<'_> {
    /// Serializes `source` into memory at `destination`; its first 32
    /// bytes are the version [`Micromap::is_compatible`] reads.
    ///
    /// # Safety
    ///
    /// - When this runs, `source` must hold what was last recorded into it
    ///   before this, since the checks here go by that.
    /// - `destination` must hold the serialized size a query reported.
    /// - Barriers must order the source's build before this, and this
    ///   before any use of the memory.
    pub unsafe fn serialize_micromap(
        &mut self,
        source: &Arc<Micromap>,
        destination: BufferSlice<'_>,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_micromap(source)?;
        self.require_own_buffer(destination.buffer)?;
        if source.built().is_none() {
            return Err(MicromapError::Invalid("only a built micromap serializes").into());
        }
        let info = vk::CopyMicromapToMemoryInfoEXT::default()
            .src(source.raw())
            .dst(vk::DeviceOrHostAddressKHR {
                device_address: serial_address(destination)?,
            })
            .mode(vk::CopyMicromapModeEXT::SERIALIZE);
        // SAFETY: the source is built and the address aligned; the caller
        // vouches for the memory's size and the ordering.
        unsafe { (fns.fp().cmd_copy_micromap_to_memory_ext)(self.raw(), &info) };
        self.retain(source.clone());
        self.buffers.push(destination.buffer.clone());
        Ok(())
    }

    /// Deserializes the micromap at `source` into `destination`.
    ///
    /// # Safety
    ///
    /// - The memory must hold a serialized micromap that
    ///   [`Micromap::is_compatible`] accepts, and `destination` must be at
    ///   least the size of the micromap serialized.
    /// - Barriers must order writes of the memory before this, and this
    ///   before any use of the destination.
    pub unsafe fn deserialize_micromap(
        &mut self,
        source: BufferSlice<'_>,
        destination: &Arc<Micromap>,
    ) -> Result<(), VulkanError> {
        self.check_build_scope()?;
        let fns = functions(self.device_shared())?;
        self.require_own_buffer(source.buffer)?;
        self.require_own_micromap(destination)?;
        let info = vk::CopyMemoryToMicromapInfoEXT::default()
            .src(vk::DeviceOrHostAddressConstKHR {
                device_address: serial_address(source)?,
            })
            .dst(destination.raw())
            .mode(vk::CopyMicromapModeEXT::DESERIALIZE);
        // SAFETY: the address is aligned; the caller vouches for the
        // data, the destination's size and the ordering.
        unsafe { (fns.fp().cmd_copy_memory_to_micromap_ext)(self.raw(), &info) };
        self.buffers.push(source.buffer.clone());
        self.retain(destination.clone());
        // How the original was built isn't known, so compaction isn't
        // allowed.
        destination.note_build(MicromapRecord {
            flags: vk::BuildMicromapFlagsEXT::empty(),
            triangles: None,
        });
        Ok(())
    }
}

/// The slice's address, after checking it is aligned for serialization.
fn serial_address(slice: BufferSlice<'_>) -> Result<u64, VulkanError> {
    let address = slice.address()?;
    if address.is_multiple_of(SERIAL_ALIGNMENT) {
        Ok(address)
    } else {
        Err(MicromapError::Invalid("serialized micromaps start on 256 bytes").into())
    }
}
