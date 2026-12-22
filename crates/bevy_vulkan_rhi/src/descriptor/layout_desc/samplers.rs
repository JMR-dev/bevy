//! Rules for the immutable samplers of a set layout's bindings.

use ash::vk;

use super::BindingDesc;
use crate::descriptor::DescriptorError;

/// Checks a binding's immutable samplers fit its type and count, and are
/// ones a layout can hold.
pub(super) fn check_immutable_samplers(binding: &BindingDesc) -> Result<(), DescriptorError> {
    if binding.immutable_samplers.is_empty() {
        return Ok(());
    }
    let combined = binding.kind == vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let samplers = &binding.retained_samplers;
    let converting = samplers.iter().filter(|s| s.ycbcr().is_some()).count();
    let rules = [
        (
            combined || binding.kind == vk::DescriptorType::SAMPLER,
            "only sampler bindings take immutable samplers",
        ),
        (
            binding.immutable_samplers.len() == binding.count as usize,
            "immutable samplers need one per array element",
        ),
        (
            !samplers.iter().any(|sampler| sampler.has_custom_border()),
            "immutable samplers can't have custom border colors",
        ),
        (
            converting == 0 || combined,
            "samplers with a YCbCr conversion need combined image samplers",
        ),
        (
            converting == 0 || converting == samplers.len(),
            "a binding's samplers all have a YCbCr conversion or none do",
        ),
    ];
    match rules.iter().find(|(holds, _)| !holds) {
        Some((_, reason)) => Err(DescriptorError::Invalid(reason)),
        None => Ok(()),
    }
}
