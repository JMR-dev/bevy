//! Descriptor set layout descriptions, checked against enabled features
//! without Vulkan calls so they can be unit tested.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

pub use self::backing::check_pipeline_backings;
use self::backing::{check_buffer_backed, check_embedded};
use self::samplers::check_immutable_samplers;
use super::known_values::check_stages;
use super::write_check::WriteKind;
use super::DescriptorError;
use crate::device::DeviceShared;
use crate::sampler::Sampler;

mod backing;
#[cfg(test)]
mod backing_tests;
mod samplers;
#[cfg(test)]
mod tests;

/// Why an inline uniform block can't have a size.
pub(super) const BLOCK_SIZE: &str = "inline uniform block sizes are multiples of 4";

/// One binding of a set layout.
#[derive(Clone, Debug)]
pub struct BindingDesc {
    /// The binding number.
    pub binding: u32,
    /// What the binding holds.
    pub kind: vk::DescriptorType,
    /// Array length; bytes for an inline uniform block; the upper bound for
    /// a variable-count binding.
    pub count: u32,
    /// Shader stages that read it.
    pub stages: vk::ShaderStageFlags,
    /// Descriptor indexing flags.
    pub flags: vk::DescriptorBindingFlags,
    immutable_samplers: Vec<vk::Sampler>,
    retained_samplers: Vec<Arc<Sampler>>,
    /// How many descriptors of a pool each one of the binding takes. That can
    /// be several when its samplers have a YCbCr conversion.
    descriptors_each: u32,
}

impl BindingDesc {
    /// A binding with no flags and no immutable samplers.
    pub fn new(
        binding: u32,
        kind: vk::DescriptorType,
        count: u32,
        stages: vk::ShaderStageFlags,
    ) -> Self {
        Self {
            binding,
            kind,
            count,
            stages,
            flags: vk::DescriptorBindingFlags::empty(),
            immutable_samplers: Vec::new(),
            retained_samplers: Vec::new(),
            descriptors_each: 1,
        }
    }

    /// The binding with descriptor indexing `flags`.
    #[must_use]
    pub fn with_flags(self, flags: vk::DescriptorBindingFlags) -> Self {
        Self { flags, ..self }
    }

    /// The binding with immutable `samplers`, one per array element. YCbCr
    /// samplers must be bound this way.
    #[must_use]
    pub fn with_immutable_samplers(self, samplers: &[Arc<Sampler>]) -> Self {
        let conversions = samplers.iter().filter_map(|sampler| sampler.ycbcr());
        Self {
            immutable_samplers: samplers.iter().map(|sampler| sampler.raw()).collect(),
            retained_samplers: samplers.to_vec(),
            descriptors_each: conversions
                .map(|conversion| conversion.descriptor_count())
                .max()
                .unwrap_or(1),
            ..self
        }
    }

    pub(crate) fn immutable_samplers(&self) -> &[vk::Sampler] {
        &self.immutable_samplers
    }

    /// The immutable sampler of array element `element`, if any.
    pub(crate) fn immutable_sampler(&self, element: u32) -> Option<&Arc<Sampler>> {
        self.retained_samplers.get(element as usize)
    }

    /// Refuses immutable samplers from a device other than `device`.
    pub(crate) fn require_samplers_on(&self, device: &DeviceShared) -> Result<(), DescriptorError> {
        self.retained_samplers.iter().try_for_each(|sampler| {
            let refusal = DescriptorError::Invalid("the immutable sampler is from another device");
            device.require_same(sampler.device(), refusal)
        })
    }

    fn has(&self, flag: vk::DescriptorBindingFlags) -> bool {
        self.flags.contains(flag)
    }

    fn is_dynamic(&self) -> bool {
        matches!(
            self.kind,
            vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC | vk::DescriptorType::STORAGE_BUFFER_DYNAMIC
        )
    }
}

/// Where the descriptors of a layout's sets live.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SetBacking {
    /// Sets allocated from descriptor pools.
    #[default]
    Pool,
    /// Sets recorded into command lists with `VK_KHR_push_descriptor`.
    Push,
    /// Sets written into descriptor buffers with `VK_EXT_descriptor_buffer`.
    Buffer,
    /// Immutable samplers embedded in the layout, bound without a buffer.
    EmbeddedSamplers,
}

impl SetBacking {
    /// Whether sets are bound through descriptor buffers.
    pub fn uses_buffers(self) -> bool {
        matches!(self, Self::Buffer | Self::EmbeddedSamplers)
    }
}

/// A descriptor set layout.
#[derive(Clone, Debug, Default)]
pub struct SetLayoutDesc {
    /// The bindings, in any order.
    pub bindings: Vec<BindingDesc>,
    /// Where sets of this layout keep their descriptors.
    pub backing: SetBacking,
}

/// The enabled features and limits set layouts depend on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescriptorFeatures {
    /// `descriptorBindingPartiallyBound`.
    pub partially_bound: bool,
    /// `descriptorBindingVariableDescriptorCount`.
    pub variable_count: bool,
    /// `descriptorBindingUpdateUnusedWhilePending`.
    pub update_unused_while_pending: bool,
    /// Descriptor types whose `descriptorBinding*UpdateAfterBind` is on.
    pub update_after_bind: Vec<vk::DescriptorType>,
    /// `inlineUniformBlock`.
    pub inline_uniform_block: bool,
    /// `maxInlineUniformBlockSize`.
    pub max_inline_uniform_block_size: u32,
    /// `maxPushDescriptors`, or 0 without `VK_KHR_push_descriptor`.
    pub max_push_descriptors: u32,
    /// `descriptorBuffer`, with `VK_EXT_descriptor_buffer` enabled.
    pub descriptor_buffer: bool,
    /// `maxEmbeddedImmutableSamplers`, or 0 without descriptor buffers.
    pub max_embedded_samplers: u32,
}

/// Descriptor counts a pool needs per set of a layout.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PoolSizes {
    /// Descriptors per type, in binding order; bytes for inline blocks.
    pub counts: Vec<(vk::DescriptorType, u32)>,
    /// Inline uniform block bindings.
    pub inline_blocks: u32,
}

/// A set layout description compared by value, with immutable samplers by
/// handle.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SetLayoutKey {
    bindings: Vec<(
        u32,
        vk::DescriptorType,
        u32,
        vk::ShaderStageFlags,
        vk::DescriptorBindingFlags,
        Vec<vk::Sampler>,
    )>,
    backing: SetBacking,
}

impl SetLayoutDesc {
    /// The bindings sorted by binding number.
    pub fn sorted(&self) -> Vec<&BindingDesc> {
        let mut sorted: Vec<_> = self.bindings.iter().collect();
        sorted.sort_by_key(|binding| binding.binding);
        sorted
    }

    /// The layout's create flags, implied by its bindings.
    pub fn create_flags(&self) -> vk::DescriptorSetLayoutCreateFlags {
        use vk::DescriptorSetLayoutCreateFlags as Flags;
        let mut flags = match self.backing {
            SetBacking::Pool => Flags::empty(),
            SetBacking::Push => Flags::PUSH_DESCRIPTOR_KHR,
            SetBacking::Buffer => Flags::DESCRIPTOR_BUFFER_EXT,
            SetBacking::EmbeddedSamplers => {
                Flags::DESCRIPTOR_BUFFER_EXT | Flags::EMBEDDED_IMMUTABLE_SAMPLERS_EXT
            }
        };
        if self.updates_after_bind() {
            flags |= vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL;
        }
        flags
    }

    /// Whether any binding updates after bind, so sets need such a pool.
    pub fn updates_after_bind(&self) -> bool {
        self.bindings
            .iter()
            .any(|b| b.has(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND))
    }

    /// The variable-count binding, if any.
    pub fn variable_binding(&self) -> Option<&BindingDesc> {
        self.bindings
            .iter()
            .find(|b| b.has(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT))
    }

    /// Descriptors one set needs, with `variable_count` in place of the
    /// variable-count binding's upper bound.
    pub fn pool_sizes(&self, variable_count: Option<u32>) -> PoolSizes {
        let mut counts: Vec<(vk::DescriptorType, u32)> = Vec::new();
        let mut inline_blocks = 0;
        for binding in self.sorted() {
            let count = match variable_count {
                Some(count)
                    if binding.has(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT) =>
                {
                    count
                }
                _ => binding.count,
            }
            .saturating_mul(binding.descriptors_each);
            if binding.kind == vk::DescriptorType::INLINE_UNIFORM_BLOCK {
                inline_blocks += 1;
            }
            match counts.iter_mut().find(|(kind, _)| *kind == binding.kind) {
                Some((_, total)) => *total = total.saturating_add(count),
                None => counts.push((binding.kind, count)),
            }
        }
        PoolSizes {
            counts,
            inline_blocks,
        }
    }

    /// The description as a cache key.
    pub fn key(&self) -> SetLayoutKey {
        let bindings = self
            .sorted()
            .into_iter()
            .map(|b| {
                (
                    b.binding,
                    b.kind,
                    b.count,
                    b.stages,
                    b.flags,
                    b.immutable_samplers.clone(),
                )
            })
            .collect();
        SetLayoutKey {
            bindings,
            backing: self.backing,
        }
    }
}

/// Checks `desc` against Vulkan's layout rules and the enabled `features`.
/// [`super::SetLayoutCache`] also refuses acceleration structure bindings
/// when `accelerationStructure` is off.
pub fn check(desc: &SetLayoutDesc, features: &DescriptorFeatures) -> Result<(), DescriptorError> {
    let sorted = desc.sorted();
    if let Some(pair) = sorted
        .windows(2)
        .find(|pair| pair[0].binding == pair[1].binding)
    {
        return Err(DescriptorError::DuplicateBinding(pair[0].binding));
    }
    for binding in &sorted {
        check_binding(binding, features)?;
    }
    let mut below_highest = sorted.iter().rev().skip(1);
    if below_highest.any(|b| b.has(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT)) {
        return Err(DescriptorError::Invalid(
            "only the highest binding can have a variable count",
        ));
    }
    if desc.updates_after_bind() && desc.bindings.iter().any(BindingDesc::is_dynamic) {
        return Err(DescriptorError::Invalid(
            "layouts that update after bind can't hold dynamic buffers",
        ));
    }
    match desc.backing {
        SetBacking::Pool => Ok(()),
        SetBacking::Push => check_push(desc, features),
        SetBacking::Buffer => check_buffer_backed(desc, features),
        SetBacking::EmbeddedSamplers => check_embedded(desc, features),
    }
}

/// Refuses acceleration structure bindings unless the `accelerationStructure`
/// feature is `enabled`.
pub(super) fn check_acceleration_structures(
    desc: &SetLayoutDesc,
    enabled: bool,
) -> Result<(), DescriptorError> {
    let structures = vk::DescriptorType::ACCELERATION_STRUCTURE_KHR;
    if !enabled && desc.bindings.iter().any(|b| b.kind == structures) {
        return Err(DescriptorError::FeatureNotEnabled("accelerationStructure"));
    }
    Ok(())
}

fn check_binding(
    binding: &BindingDesc,
    features: &DescriptorFeatures,
) -> Result<(), DescriptorError> {
    if WriteKind::of(binding.kind).is_none() {
        return Err(DescriptorError::Invalid(
            "layouts of this descriptor type aren't wrapped yet",
        ));
    }
    if binding.count > 0 {
        check_stages(binding.stages)?;
    }
    check_flags(binding, features)?;
    check_immutable_samplers(binding)?;
    let beyond_fragment = !vk::ShaderStageFlags::FRAGMENT.contains(binding.stages);
    if binding.kind == vk::DescriptorType::INPUT_ATTACHMENT && binding.count > 0 && beyond_fragment
    {
        return Err(DescriptorError::Invalid(
            "only fragment shaders read input attachments",
        ));
    }
    if binding.kind == vk::DescriptorType::INLINE_UNIFORM_BLOCK {
        check_inline_block(binding, features)?;
    }
    Ok(())
}

fn check_flags(
    binding: &BindingDesc,
    features: &DescriptorFeatures,
) -> Result<(), DescriptorError> {
    let required = [
        (
            vk::DescriptorBindingFlags::PARTIALLY_BOUND,
            features.partially_bound,
            "descriptorBindingPartiallyBound",
        ),
        (
            vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT,
            features.variable_count,
            "descriptorBindingVariableDescriptorCount",
        ),
        (
            vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING,
            features.update_unused_while_pending,
            "descriptorBindingUpdateUnusedWhilePending",
        ),
    ];
    let known = required.iter().fold(
        vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
        |all, (flag, _, _)| all | *flag,
    );
    if !known.contains(binding.flags) {
        return Err(DescriptorError::Invalid(
            "a binding's flags include one that isn't wrapped yet",
        ));
    }
    if let Some((_, _, name)) = required
        .iter()
        .find(|(flag, enabled, _)| binding.has(*flag) && !enabled)
    {
        return Err(DescriptorError::FeatureNotEnabled(name));
    }
    let variable_or_after_bind = vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT
        | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND;
    if binding.is_dynamic() && binding.flags.intersects(variable_or_after_bind) {
        return Err(DescriptorError::Invalid(
            "dynamic buffers can't update after bind or vary in count",
        ));
    }
    let after_bind = binding.has(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND);
    if after_bind && !features.update_after_bind.contains(&binding.kind) {
        return Err(DescriptorError::FeatureNotEnabled(
            "descriptorBinding*UpdateAfterBind for this descriptor type",
        ));
    }
    Ok(())
}

fn check_inline_block(
    binding: &BindingDesc,
    features: &DescriptorFeatures,
) -> Result<(), DescriptorError> {
    if !features.inline_uniform_block {
        return Err(DescriptorError::FeatureNotEnabled("inlineUniformBlock"));
    }
    if !binding.count.is_multiple_of(4) {
        return Err(DescriptorError::Invalid(BLOCK_SIZE));
    }
    if binding.count > features.max_inline_uniform_block_size {
        return Err(DescriptorError::Limit {
            what: "maxInlineUniformBlockSize",
            value: binding.count,
            max: features.max_inline_uniform_block_size,
        });
    }
    Ok(())
}

fn check_push(desc: &SetLayoutDesc, features: &DescriptorFeatures) -> Result<(), DescriptorError> {
    if features.max_push_descriptors == 0 {
        return Err(DescriptorError::FeatureNotEnabled("VK_KHR_push_descriptor"));
    }
    if desc.bindings.iter().any(BindingDesc::is_dynamic) {
        return Err(DescriptorError::Invalid(
            "push descriptor layouts can't hold dynamic buffers",
        ));
    }
    let inline = vk::DescriptorType::INLINE_UNIFORM_BLOCK;
    if desc.bindings.iter().any(|b| b.kind == inline) {
        return Err(DescriptorError::Invalid(
            "push descriptor layouts can't hold inline uniform blocks",
        ));
    }
    let unpushable = vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
        | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING
        | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
    if desc.bindings.iter().any(|b| b.flags.intersects(unpushable)) {
        return Err(DescriptorError::Invalid(
            "push descriptor layouts can't update after bind or while pending, or vary in count",
        ));
    }
    let total = desc
        .bindings
        .iter()
        .fold(0_u32, |total, b| total.saturating_add(b.count));
    if total > features.max_push_descriptors {
        return Err(DescriptorError::Limit {
            what: "maxPushDescriptors",
            value: total,
            max: features.max_push_descriptors,
        });
    }
    Ok(())
}
