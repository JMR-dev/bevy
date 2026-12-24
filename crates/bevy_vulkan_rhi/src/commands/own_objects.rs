//! Refusing objects made on a device other than the list's, which drivers
//! may crash on.

use ash::vk;

use super::{CommandError, CommandRecorder};
use crate::accel::AccelerationStructure;
use crate::buffer::Buffer;
use crate::device::DeviceShared;
use crate::image::Image;
use crate::micromap::Micromap;
use crate::query::QueryPool;

impl CommandRecorder<'_> {
    /// Fails with `refusal` unless `object_device`, the device an object was
    /// made on, is the list's.
    pub(super) fn require_own(
        &self,
        object_device: &DeviceShared,
        refusal: &'static str,
    ) -> Result<(), CommandError> {
        self.device_shared()
            .require_same(object_device, CommandError::Invalid(refusal))
    }

    pub(super) fn require_own_buffer(&self, buffer: &Buffer) -> Result<(), CommandError> {
        self.require_own(buffer.device(), "the buffer is from another device")
    }

    pub(super) fn require_own_image(&self, image: &Image) -> Result<(), CommandError> {
        self.require_own(image.device(), "the image is from another device")
    }

    pub(super) fn require_own_pool(&self, pool: &QueryPool) -> Result<(), CommandError> {
        self.require_own(pool.device(), "the query pool is from another device")
    }

    pub(super) fn require_own_structure(
        &self,
        structure: &AccelerationStructure,
    ) -> Result<(), CommandError> {
        let refusal = "the acceleration structure is from another device";
        self.require_own(structure.device(), refusal)
    }

    pub(super) fn require_own_micromap(&self, micromap: &Micromap) -> Result<(), CommandError> {
        self.require_own(micromap.device(), "the micromap is from another device")
    }

    /// Checks `buffer` is the list's device's and was made for `usage`,
    /// which a refusal calls `name`.
    pub(super) fn require_usage(
        &self,
        buffer: &Buffer,
        usage: vk::BufferUsageFlags,
        name: &'static str,
    ) -> Result<(), CommandError> {
        self.require_own_buffer(buffer)?;
        if buffer.usage().contains(usage) {
            Ok(())
        } else {
            Err(CommandError::MissingUsage(name))
        }
    }

    /// The same, for an image.
    pub(super) fn require_image_usage(
        &self,
        image: &Image,
        usage: vk::ImageUsageFlags,
        name: &'static str,
    ) -> Result<(), CommandError> {
        self.require_own_image(image)?;
        if image.usage().contains(usage) {
            Ok(())
        } else {
            Err(CommandError::MissingUsage(name))
        }
    }
}
