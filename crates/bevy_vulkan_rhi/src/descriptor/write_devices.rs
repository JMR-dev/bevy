//! Refusing descriptor writes of resources made on another device.

use super::{DescriptorError, DescriptorWrite, ImageBinding};
use crate::device::DeviceShared;

const BUFFER: &str = "the buffer is from another device";
const SAMPLER: &str = "the sampler is from another device";

/// Refuses any resource in `writes` that isn't `device`'s.
pub(crate) fn check_write_devices(
    device: &DeviceShared,
    writes: &[DescriptorWrite<'_>],
) -> Result<(), DescriptorError> {
    writes
        .iter()
        .try_for_each(|write| check_write(device, write))
}

fn check_write(device: &DeviceShared, write: &DescriptorWrite<'_>) -> Result<(), DescriptorError> {
    let require = |resource: &DeviceShared, refusal| {
        device.require_same(resource, DescriptorError::Invalid(refusal))
    };
    match *write {
        DescriptorWrite::Buffers { buffers, .. } => buffers
            .iter()
            .try_for_each(|binding| require(binding.buffer.device(), BUFFER)),
        DescriptorWrite::Images { images, .. } => images
            .iter()
            .try_for_each(|binding| check_image_devices(device, binding)),
        DescriptorWrite::Samplers { samplers, .. } => samplers
            .iter()
            .try_for_each(|sampler| require(sampler.device(), SAMPLER)),
        DescriptorWrite::TexelBuffers { views, .. } => views
            .iter()
            .try_for_each(|view| require(view.buffer().device(), BUFFER)),
        DescriptorWrite::Inline { .. } => Ok(()),
        DescriptorWrite::AccelerationStructures { structures, .. } => {
            let refusal = "the acceleration structure is from another device";
            structures
                .iter()
                .try_for_each(|structure| require(structure.device(), refusal))
        }
    }
}

fn check_image_devices(
    device: &DeviceShared,
    binding: &ImageBinding<'_>,
) -> Result<(), DescriptorError> {
    let refusal = DescriptorError::Invalid("the image is from another device");
    device.require_same(binding.view.image().device(), refusal)?;
    match binding.sampler {
        Some(sampler) => device.require_same(sampler.device(), DescriptorError::Invalid(SAMPLER)),
        None => Ok(()),
    }
}
