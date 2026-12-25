//! Tests for the descriptor limits of pipeline layouts.

use ash::vk;
use ash::vk::DescriptorType as T;
use ash::vk::ShaderStageFlags as S;

use super::layout_limits::{
    acceleration_structure_limits, check_limits, check_resources, core_limits, inline_block_limits,
    resource_limit, Limit,
};
use super::{BindingDesc, DescriptorError, SetBacking, SetLayoutDesc};

/// Limits of 4 per stage and 6 per layout for buffers, or 8 and 10 with
/// ones that update after bind, 1 dynamic uniform buffer, and little of
/// anything else.
fn limits() -> Vec<Limit> {
    let core = vk::PhysicalDeviceLimits {
        max_per_stage_descriptor_storage_buffers: 4,
        max_per_stage_descriptor_uniform_buffers: 4,
        max_per_stage_descriptor_samplers: 2,
        max_per_stage_descriptor_sampled_images: 3,
        max_descriptor_set_storage_buffers: 6,
        max_descriptor_set_uniform_buffers: 6,
        max_descriptor_set_uniform_buffers_dynamic: 1,
        max_descriptor_set_samplers: 9,
        max_descriptor_set_sampled_images: 9,
        ..vk::PhysicalDeviceLimits::default()
    };
    let v12 = vk::PhysicalDeviceVulkan12Properties::default()
        .max_per_stage_descriptor_update_after_bind_storage_buffers(8)
        .max_descriptor_set_update_after_bind_storage_buffers(10);
    let v13 = vk::PhysicalDeviceVulkan13Properties::default()
        .max_per_stage_descriptor_inline_uniform_blocks(2)
        .max_descriptor_set_inline_uniform_blocks(2)
        .max_inline_uniform_total_size(100);
    let accel = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default()
        .max_per_stage_descriptor_acceleration_structures(1)
        .max_descriptor_set_acceleration_structures(2);
    let mut limits = core_limits(&core, &v12);
    limits.extend(inline_block_limits(&v13));
    limits.extend(acceleration_structure_limits(&accel));
    limits
}

fn set(bindings: &[(T, u32, S)]) -> SetLayoutDesc {
    let bindings = (0..).zip(bindings);
    SetLayoutDesc {
        bindings: bindings
            .map(|(number, &(kind, count, stages))| BindingDesc::new(number, kind, count, stages))
            .collect(),
        backing: SetBacking::Pool,
    }
}

/// A set of `count` storage buffers for `stages` that update after bind.
fn updated(count: u32, stages: S) -> SetLayoutDesc {
    let binding = BindingDesc::new(0, T::STORAGE_BUFFER, count, stages);
    SetLayoutDesc {
        bindings: vec![binding.with_flags(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND)],
        backing: SetBacking::Pool,
    }
}

fn over(what: &'static str, value: u32, max: u32) -> Result<(), DescriptorError> {
    Err(DescriptorError::Limit { what, value, max })
}

fn check_all(cases: &[(&[SetLayoutDesc], Result<(), DescriptorError>)]) {
    for (sets, expected) in cases {
        let refs: Vec<_> = sets.iter().collect();
        assert_eq!(&check_limits(&refs, &limits()), expected, "{sets:?}");
    }
}

#[test]
fn buffers_are_counted_per_stage_and_per_layout() {
    let storage = |count, stages| set(&[(T::STORAGE_BUFFER, count, stages)]);
    check_all(&[
        (&[], Ok(())),
        (&[storage(4, S::VERTEX)], Ok(())),
        (&[storage(4, S::VERTEX), storage(2, S::FRAGMENT)], Ok(())),
        (
            &[storage(4, S::VERTEX), storage(1, S::ALL)],
            over("maxPerStageDescriptorStorageBuffers", 5, 4),
        ),
        (
            &[storage(4, S::VERTEX), storage(3, S::FRAGMENT)],
            over("maxDescriptorSetStorageBuffers", 7, 6),
        ),
        (
            &[storage(u32::MAX, S::COMPUTE), storage(1, S::COMPUTE)],
            over("maxPerStageDescriptorStorageBuffers", u32::MAX, 4),
        ),
        (&[storage(9, S::empty())], Ok(())),
    ]);
}

#[test]
fn dynamic_buffers_have_their_own_limit() {
    let dynamic = (T::UNIFORM_BUFFER_DYNAMIC, 1, S::VERTEX);
    let plain = (T::UNIFORM_BUFFER, 3, S::VERTEX);
    check_all(&[
        (&[set(&[dynamic, plain])], Ok(())),
        (
            &[set(&[dynamic, plain, (T::UNIFORM_BUFFER, 1, S::VERTEX)])],
            over("maxPerStageDescriptorUniformBuffers", 5, 4),
        ),
        (
            &[set(&[dynamic]), set(&[dynamic])],
            over("maxDescriptorSetUniformBuffersDynamic", 2, 1),
        ),
    ]);
}

#[test]
fn combined_samplers_count_as_samplers_and_images() {
    let combined = (T::COMBINED_IMAGE_SAMPLER, 2, S::FRAGMENT);
    check_all(&[
        (
            &[set(&[combined, (T::SAMPLED_IMAGE, 1, S::FRAGMENT)])],
            Ok(()),
        ),
        (
            &[set(&[combined, (T::SAMPLER, 1, S::FRAGMENT)])],
            over("maxPerStageDescriptorSamplers", 3, 2),
        ),
        (
            &[set(&[combined, (T::UNIFORM_TEXEL_BUFFER, 2, S::FRAGMENT)])],
            over("maxPerStageDescriptorSampledImages", 4, 3),
        ),
    ]);
}

#[test]
fn sets_that_update_after_bind_have_higher_limits() {
    let plain = set(&[(T::STORAGE_BUFFER, 4, S::VERTEX)]);
    check_all(&[
        (&[updated(8, S::VERTEX)], Ok(())),
        (&[updated(4, S::VERTEX), plain.clone()], Ok(())),
        (
            &[updated(5, S::VERTEX), plain.clone()],
            over("maxPerStageDescriptorUpdateAfterBindStorageBuffers", 9, 8),
        ),
        (
            &[updated(7, S::FRAGMENT), plain],
            over("maxDescriptorSetUpdateAfterBindStorageBuffers", 11, 10),
        ),
    ]);
}

/// Every kind counts, except for samplers, inline blocks and acceleration
/// structures.
#[test]
fn the_resources_a_stage_reads_are_counted_together() {
    let core = vk::PhysicalDeviceLimits {
        max_per_stage_resources: 4,
        ..vk::PhysicalDeviceLimits::default()
    };
    let v12 = vk::PhysicalDeviceVulkan12Properties::default()
        .max_per_stage_update_after_bind_resources(8);
    let limit = resource_limit(&core, &v12);
    let mixed = set(&[
        (T::COMBINED_IMAGE_SAMPLER, 1, S::FRAGMENT),
        (T::STORAGE_BUFFER_DYNAMIC, 2, S::VERTEX | S::FRAGMENT),
        (T::INPUT_ATTACHMENT, 1, S::FRAGMENT),
        (T::SAMPLER, 9, S::FRAGMENT),
        (T::INLINE_UNIFORM_BLOCK, 9, S::FRAGMENT),
        (T::ACCELERATION_STRUCTURE_KHR, 9, S::FRAGMENT),
    ]);
    let one_more = set(&[(T::UNIFORM_BUFFER, 1, S::FRAGMENT)]);
    let later = updated(4, S::FRAGMENT);
    let both = S::VERTEX | S::FRAGMENT;
    let ordinary = |value| over("maxPerStageResources", value, 4);
    let after_bind = |value| over("maxPerStageUpdateAfterBindResources", value, 8);
    let cases: [(&[&SetLayoutDesc], S, u32, Result<(), DescriptorError>); 8] = [
        (&[], both, 4, Ok(())),
        (&[&mixed], both, 0, Ok(())),
        (&[&mixed, &one_more], both, 0, ordinary(5)),
        // Only the stages the pipeline has count.
        (&[&mixed, &one_more], S::VERTEX, 0, Ok(())),
        // The fragment shader's color attachments are resources, too.
        (&[&mixed], both, 1, ordinary(5)),
        (&[&mixed, &one_more], S::VERTEX, 9, Ok(())),
        // Sets that update after bind have a limit together with the others.
        (&[&mixed, &later], both, 0, Ok(())),
        (&[&later, &later], both, 1, after_bind(9)),
    ];
    for (sets, stages, colors, expected) in cases {
        let found = check_resources(sets, &limit, stages, colors);
        assert_eq!(
            found, expected,
            "{sets:?} for {stages:?} and {colors} colors"
        );
    }
}

#[test]
fn inline_blocks_and_acceleration_structures_count_bindings() {
    let block = |bytes| (T::INLINE_UNIFORM_BLOCK, bytes, S::VERTEX);
    let scene = |stages| (T::ACCELERATION_STRUCTURE_KHR, 5, stages);
    check_all(&[
        (&[set(&[block(60), block(40), block(0)])], Ok(())),
        (
            &[set(&[block(4), block(4), block(4)])],
            over("maxPerStageDescriptorInlineUniformBlocks", 3, 2),
        ),
        (
            &[set(&[block(60), block(44)])],
            over("maxInlineUniformTotalSize", 104, 100),
        ),
        (&[set(&[scene(S::COMPUTE), scene(S::FRAGMENT)])], Ok(())),
        (
            &[set(&[scene(S::COMPUTE)]), set(&[scene(S::COMPUTE)])],
            over("maxPerStageDescriptorAccelerationStructures", 2, 1),
        ),
    ]);
}
