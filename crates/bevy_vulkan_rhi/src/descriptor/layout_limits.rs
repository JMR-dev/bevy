//! How many descriptors a pipeline layout's sets may hold together. No
//! Vulkan calls.

use alloc::vec::Vec;

use ash::vk;
use ash::vk::DescriptorType as T;

use super::{BindingDesc, DescriptorError, SetLayoutDesc};

/// What a limit counts in a binding.
#[derive(Clone, Copy, Debug)]
enum Unit {
    /// Its descriptors; bytes, for an inline uniform block.
    Descriptors,
    /// The binding itself.
    Bindings,
}

/// The stages a limit counts over.
#[derive(Clone, Copy, Debug)]
enum Scope {
    /// Each stage by itself.
    Stage,
    /// Every stage together.
    Sets,
}

/// A limit's name and value.
type Named = (&'static str, u32);

/// One limit on the descriptors of some types.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limit {
    kinds: &'static [T],
    unit: Unit,
    scope: Scope,
    /// The most in layouts that don't update after bind.
    ordinary: Named,
    /// The most in all layouts, unless `ordinary` is higher.
    after_bind: Named,
}

impl Limit {
    /// The most in all layouts together.
    fn highest(&self) -> Named {
        if self.after_bind.1 > self.ordinary.1 {
            self.after_bind
        } else {
            self.ordinary
        }
    }
}

const SAMPLERS: &[T] = &[T::SAMPLER, T::COMBINED_IMAGE_SAMPLER];
const SAMPLED_IMAGES: &[T] = &[
    T::COMBINED_IMAGE_SAMPLER,
    T::SAMPLED_IMAGE,
    T::UNIFORM_TEXEL_BUFFER,
];
const STORAGE_IMAGES: &[T] = &[T::STORAGE_IMAGE, T::STORAGE_TEXEL_BUFFER];
const INPUTS: &[T] = &[T::INPUT_ATTACHMENT];
const UNIFORMS: &[T] = &[T::UNIFORM_BUFFER];
const DYNAMIC_UNIFORMS: &[T] = &[T::UNIFORM_BUFFER_DYNAMIC];
const ALL_UNIFORMS: &[T] = &[T::UNIFORM_BUFFER, T::UNIFORM_BUFFER_DYNAMIC];
const STORAGES: &[T] = &[T::STORAGE_BUFFER];
const DYNAMIC_STORAGES: &[T] = &[T::STORAGE_BUFFER_DYNAMIC];
const ALL_STORAGES: &[T] = &[T::STORAGE_BUFFER, T::STORAGE_BUFFER_DYNAMIC];
const INLINE_BLOCKS: &[T] = &[T::INLINE_UNIFORM_BLOCK];
const ACCELERATION_STRUCTURES: &[T] = &[T::ACCELERATION_STRUCTURE_KHR];

/// What counts as a resource that a stage reads.
const RESOURCES: &[T] = &[
    T::COMBINED_IMAGE_SAMPLER,
    T::SAMPLED_IMAGE,
    T::STORAGE_IMAGE,
    T::UNIFORM_TEXEL_BUFFER,
    T::STORAGE_TEXEL_BUFFER,
    T::UNIFORM_BUFFER,
    T::STORAGE_BUFFER,
    T::UNIFORM_BUFFER_DYNAMIC,
    T::STORAGE_BUFFER_DYNAMIC,
    T::INPUT_ATTACHMENT,
];

/// The limit on the resources one stage of a pipeline reads, for
/// [`check_resources`].
pub(super) fn resource_limit(
    core: &vk::PhysicalDeviceLimits,
    v12: &vk::PhysicalDeviceVulkan12Properties<'_>,
) -> Limit {
    Limit {
        kinds: RESOURCES,
        unit: Unit::Descriptors,
        scope: Scope::Stage,
        ordinary: ("maxPerStageResources", core.max_per_stage_resources),
        after_bind: (
            "maxPerStageUpdateAfterBindResources",
            v12.max_per_stage_update_after_bind_resources,
        ),
    }
}

/// The limits on types every device has.
pub(super) fn core_limits(
    core: &vk::PhysicalDeviceLimits,
    v12: &vk::PhysicalDeviceVulkan12Properties<'_>,
) -> Vec<Limit> {
    let mut limits = stage_limits(core, v12);
    limits.extend(set_limits(core, v12));
    limits
}

fn stage_limits(
    core: &vk::PhysicalDeviceLimits,
    v12: &vk::PhysicalDeviceVulkan12Properties<'_>,
) -> Vec<Limit> {
    [
        (
            SAMPLERS,
            (
                "maxPerStageDescriptorSamplers",
                core.max_per_stage_descriptor_samplers,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindSamplers",
                v12.max_per_stage_descriptor_update_after_bind_samplers,
            ),
        ),
        (
            ALL_UNIFORMS,
            (
                "maxPerStageDescriptorUniformBuffers",
                core.max_per_stage_descriptor_uniform_buffers,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindUniformBuffers",
                v12.max_per_stage_descriptor_update_after_bind_uniform_buffers,
            ),
        ),
        (
            ALL_STORAGES,
            (
                "maxPerStageDescriptorStorageBuffers",
                core.max_per_stage_descriptor_storage_buffers,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindStorageBuffers",
                v12.max_per_stage_descriptor_update_after_bind_storage_buffers,
            ),
        ),
        (
            SAMPLED_IMAGES,
            (
                "maxPerStageDescriptorSampledImages",
                core.max_per_stage_descriptor_sampled_images,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindSampledImages",
                v12.max_per_stage_descriptor_update_after_bind_sampled_images,
            ),
        ),
        (
            STORAGE_IMAGES,
            (
                "maxPerStageDescriptorStorageImages",
                core.max_per_stage_descriptor_storage_images,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindStorageImages",
                v12.max_per_stage_descriptor_update_after_bind_storage_images,
            ),
        ),
        (
            INPUTS,
            (
                "maxPerStageDescriptorInputAttachments",
                core.max_per_stage_descriptor_input_attachments,
            ),
            (
                "maxPerStageDescriptorUpdateAfterBindInputAttachments",
                v12.max_per_stage_descriptor_update_after_bind_input_attachments,
            ),
        ),
    ]
    .map(|(kinds, ordinary, after_bind)| Limit {
        kinds,
        unit: Unit::Descriptors,
        scope: Scope::Stage,
        ordinary,
        after_bind,
    })
    .to_vec()
}

fn set_limits(
    core: &vk::PhysicalDeviceLimits,
    v12: &vk::PhysicalDeviceVulkan12Properties<'_>,
) -> Vec<Limit> {
    [
        (
            SAMPLERS,
            ("maxDescriptorSetSamplers", core.max_descriptor_set_samplers),
            (
                "maxDescriptorSetUpdateAfterBindSamplers",
                v12.max_descriptor_set_update_after_bind_samplers,
            ),
        ),
        (
            UNIFORMS,
            (
                "maxDescriptorSetUniformBuffers",
                core.max_descriptor_set_uniform_buffers,
            ),
            (
                "maxDescriptorSetUpdateAfterBindUniformBuffers",
                v12.max_descriptor_set_update_after_bind_uniform_buffers,
            ),
        ),
        (
            DYNAMIC_UNIFORMS,
            (
                "maxDescriptorSetUniformBuffersDynamic",
                core.max_descriptor_set_uniform_buffers_dynamic,
            ),
            (
                "maxDescriptorSetUpdateAfterBindUniformBuffersDynamic",
                v12.max_descriptor_set_update_after_bind_uniform_buffers_dynamic,
            ),
        ),
        (
            STORAGES,
            (
                "maxDescriptorSetStorageBuffers",
                core.max_descriptor_set_storage_buffers,
            ),
            (
                "maxDescriptorSetUpdateAfterBindStorageBuffers",
                v12.max_descriptor_set_update_after_bind_storage_buffers,
            ),
        ),
        (
            DYNAMIC_STORAGES,
            (
                "maxDescriptorSetStorageBuffersDynamic",
                core.max_descriptor_set_storage_buffers_dynamic,
            ),
            (
                "maxDescriptorSetUpdateAfterBindStorageBuffersDynamic",
                v12.max_descriptor_set_update_after_bind_storage_buffers_dynamic,
            ),
        ),
        (
            SAMPLED_IMAGES,
            (
                "maxDescriptorSetSampledImages",
                core.max_descriptor_set_sampled_images,
            ),
            (
                "maxDescriptorSetUpdateAfterBindSampledImages",
                v12.max_descriptor_set_update_after_bind_sampled_images,
            ),
        ),
        (
            STORAGE_IMAGES,
            (
                "maxDescriptorSetStorageImages",
                core.max_descriptor_set_storage_images,
            ),
            (
                "maxDescriptorSetUpdateAfterBindStorageImages",
                v12.max_descriptor_set_update_after_bind_storage_images,
            ),
        ),
        (
            INPUTS,
            (
                "maxDescriptorSetInputAttachments",
                core.max_descriptor_set_input_attachments,
            ),
            (
                "maxDescriptorSetUpdateAfterBindInputAttachments",
                v12.max_descriptor_set_update_after_bind_input_attachments,
            ),
        ),
    ]
    .map(|(kinds, ordinary, after_bind)| Limit {
        kinds,
        unit: Unit::Descriptors,
        scope: Scope::Sets,
        ordinary,
        after_bind,
    })
    .to_vec()
}

/// The limits on inline uniform blocks, and on their bytes.
pub(super) fn inline_block_limits(v13: &vk::PhysicalDeviceVulkan13Properties<'_>) -> [Limit; 3] {
    let total_size = (
        "maxInlineUniformTotalSize",
        v13.max_inline_uniform_total_size,
    );
    [
        Limit {
            kinds: INLINE_BLOCKS,
            unit: Unit::Bindings,
            scope: Scope::Stage,
            ordinary: (
                "maxPerStageDescriptorInlineUniformBlocks",
                v13.max_per_stage_descriptor_inline_uniform_blocks,
            ),
            after_bind: (
                "maxPerStageDescriptorUpdateAfterBindInlineUniformBlocks",
                v13.max_per_stage_descriptor_update_after_bind_inline_uniform_blocks,
            ),
        },
        Limit {
            kinds: INLINE_BLOCKS,
            unit: Unit::Bindings,
            scope: Scope::Sets,
            ordinary: (
                "maxDescriptorSetInlineUniformBlocks",
                v13.max_descriptor_set_inline_uniform_blocks,
            ),
            after_bind: (
                "maxDescriptorSetUpdateAfterBindInlineUniformBlocks",
                v13.max_descriptor_set_update_after_bind_inline_uniform_blocks,
            ),
        },
        Limit {
            kinds: INLINE_BLOCKS,
            unit: Unit::Descriptors,
            scope: Scope::Sets,
            ordinary: total_size,
            after_bind: total_size,
        },
    ]
}

/// The limits on acceleration structures.
pub(super) fn acceleration_structure_limits(
    properties: &vk::PhysicalDeviceAccelerationStructurePropertiesKHR<'_>,
) -> [Limit; 2] {
    [
        Limit {
            kinds: ACCELERATION_STRUCTURES,
            unit: Unit::Bindings,
            scope: Scope::Stage,
            ordinary: (
                "maxPerStageDescriptorAccelerationStructures",
                properties.max_per_stage_descriptor_acceleration_structures,
            ),
            after_bind: (
                "maxPerStageDescriptorUpdateAfterBindAccelerationStructures",
                properties.max_per_stage_descriptor_update_after_bind_acceleration_structures,
            ),
        },
        Limit {
            kinds: ACCELERATION_STRUCTURES,
            unit: Unit::Bindings,
            scope: Scope::Sets,
            ordinary: (
                "maxDescriptorSetAccelerationStructures",
                properties.max_descriptor_set_acceleration_structures,
            ),
            after_bind: (
                "maxDescriptorSetUpdateAfterBindAccelerationStructures",
                properties.max_descriptor_set_update_after_bind_acceleration_structures,
            ),
        },
    ]
}

/// Checks that the `sets` of one pipeline layout are together within
/// `limits`.
pub(super) fn check_limits(
    sets: &[&SetLayoutDesc],
    limits: &[Limit],
) -> Result<(), DescriptorError> {
    let ordinary = ordinary_sets(sets);
    limits.iter().try_for_each(|limit| {
        within(limit, &ordinary, limit.ordinary)?;
        within(limit, sets, limit.highest())
    })
}

/// Checks that each of a pipeline's `stages` reads no more resources from
/// `sets` than `limit` allows. The fragment shader's `colors`, the color
/// attachments it writes, count as well.
pub(super) fn check_resources(
    sets: &[&SetLayoutDesc],
    limit: &Limit,
    stages: vk::ShaderStageFlags,
    colors: u32,
) -> Result<(), DescriptorError> {
    let ordinary = ordinary_sets(sets);
    for bit in 0..u32::BITS {
        let stage = vk::ShaderStageFlags::from_raw(1 << bit);
        if !stages.contains(stage) {
            continue;
        }
        let written = if stage == vk::ShaderStageFlags::FRAGMENT {
            colors
        } else {
            0
        };
        for (sets, (what, max)) in [(&ordinary[..], limit.ordinary), (sets, limit.highest())] {
            let value = count(limit, sets, stage).saturating_add(written);
            if value > max {
                return Err(DescriptorError::Limit { what, value, max });
            }
        }
    }
    Ok(())
}

/// Those of `sets` that don't update after bind.
fn ordinary_sets<'a>(sets: &[&'a SetLayoutDesc]) -> Vec<&'a SetLayoutDesc> {
    sets.iter()
        .copied()
        .filter(|set| !set.updates_after_bind())
        .collect()
}

fn within(
    limit: &Limit,
    sets: &[&SetLayoutDesc],
    (what, max): Named,
) -> Result<(), DescriptorError> {
    let value = match limit.scope {
        Scope::Sets => count(limit, sets, vk::ShaderStageFlags::from_raw(u32::MAX)),
        Scope::Stage => (0..u32::BITS)
            .map(|bit| count(limit, sets, vk::ShaderStageFlags::from_raw(1 << bit)))
            .max()
            .unwrap_or(0),
    };
    if value > max {
        return Err(DescriptorError::Limit { what, value, max });
    }
    Ok(())
}

/// What `limit` counts in the bindings any of `stages` reads.
fn count(limit: &Limit, sets: &[&SetLayoutDesc], stages: vk::ShaderStageFlags) -> u32 {
    let counted = |binding: &&BindingDesc| {
        limit.kinds.contains(&binding.kind) && binding.stages.intersects(stages)
    };
    sets.iter()
        .flat_map(|set| &set.bindings)
        .filter(counted)
        .map(|binding| match limit.unit {
            Unit::Descriptors => binding.count,
            Unit::Bindings => binding.count.min(1),
        })
        .fold(0, u32::saturating_add)
}
