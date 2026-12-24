//! Rules for layouts whose sets live in descriptor buffers
//! (`VK_EXT_descriptor_buffer`) or are samplers embedded in the layout.

use ash::vk;

use super::{BindingDesc, DescriptorFeatures, SetBacking, SetLayoutDesc};
use crate::descriptor::DescriptorError;

/// Checks a layout whose sets are written into descriptor buffers.
pub(super) fn check_buffer_backed(
    desc: &SetLayoutDesc,
    features: &DescriptorFeatures,
) -> Result<(), DescriptorError> {
    if !features.descriptor_buffer {
        return Err(DescriptorError::FeatureNotEnabled("descriptorBuffer"));
    }
    if desc.bindings.iter().any(BindingDesc::is_dynamic) {
        return Err(DescriptorError::Invalid(
            "descriptor buffer layouts can't hold dynamic buffers",
        ));
    }
    if desc.updates_after_bind() {
        return Err(DescriptorError::Invalid(
            "descriptor buffers are always writable, so bindings don't update after bind",
        ));
    }
    if desc
        .bindings
        .iter()
        .any(|binding| !binding.immutable_samplers().is_empty())
    {
        return Err(DescriptorError::Invalid(
            "descriptor buffer layouts take immutable samplers only as embedded samplers",
        ));
    }
    Ok(())
}

/// Checks a layout of samplers embedded in the layout itself: each binding
/// is one immutable sampler.
pub(super) fn check_embedded(
    desc: &SetLayoutDesc,
    features: &DescriptorFeatures,
) -> Result<(), DescriptorError> {
    if !features.descriptor_buffer {
        return Err(DescriptorError::FeatureNotEnabled("descriptorBuffer"));
    }
    let embeddable = |binding: &BindingDesc| {
        binding.kind == vk::DescriptorType::SAMPLER
            && binding.count == 1
            && binding.immutable_samplers().len() == 1
            && binding.flags.is_empty()
    };
    if !desc.bindings.iter().all(embeddable) {
        return Err(DescriptorError::Invalid(
            "embedded sampler layouts hold only single immutable samplers",
        ));
    }
    let count = u32::try_from(desc.bindings.len()).unwrap_or(u32::MAX);
    if count > features.max_embedded_samplers {
        return Err(DescriptorError::Limit {
            what: "maxEmbeddedImmutableSamplers",
            value: count,
            max: features.max_embedded_samplers,
        });
    }
    Ok(())
}

/// Checks the backings of a pipeline layout's sets: at most one push set,
/// and descriptor buffer sets never beside pooled or pushed ones.
pub fn check_pipeline_backings(backings: &[SetBacking]) -> Result<(), DescriptorError> {
    let pushed = backings.iter().filter(|b| **b == SetBacking::Push).count();
    if pushed > 1 {
        return Err(DescriptorError::Invalid(
            "a pipeline layout can have only one push descriptor set",
        ));
    }
    let in_buffers = backings.iter().filter(|b| b.uses_buffers()).count();
    if in_buffers != 0 && in_buffers != backings.len() {
        return Err(DescriptorError::Invalid(
            "a pipeline layout's sets are all in descriptor buffers or none are",
        ));
    }
    Ok(())
}
