//! Unit tests for descriptor buffer sizes, placements, slots and limits.

use ash::vk;

use super::math::{
    heap_needs, next_slot, DescriptorBufferLimits, DescriptorSizes, HeapKind, Placement,
};
use crate::descriptor::{BindingDesc, DescriptorError, SetBacking, SetLayoutDesc};

fn limits(single_array: bool) -> DescriptorBufferLimits {
    DescriptorBufferLimits {
        sizes: DescriptorSizes {
            sampler: 8,
            combined_image_sampler: 40,
            sampled_image: 32,
            storage_image: 32,
            uniform_texel_buffer: 16,
            storage_texel_buffer: 16,
            uniform_buffer: 16,
            storage_buffer: 16,
            input_attachment: 32,
        },
        combined_single_array: single_array,
        offset_alignment: 64,
        max_bindings: 3,
        max_resource_bindings: 2,
        max_sampler_bindings: 1,
        max_embedded_sampler_bindings: 1,
        max_resource_range: 1 << 20,
        max_sampler_range: 1 << 12,
    }
}

#[test]
fn robust_buffer_access_picks_the_robust_sizes() {
    let properties = vk::PhysicalDeviceDescriptorBufferPropertiesEXT {
        storage_buffer_descriptor_size: 16,
        robust_storage_buffer_descriptor_size: 24,
        uniform_buffer_descriptor_size: 16,
        robust_uniform_buffer_descriptor_size: 20,
        ..Default::default()
    };
    let plain = DescriptorBufferLimits::new(&properties, false);
    let robust = DescriptorBufferLimits::new(&properties, true);
    assert_eq!(
        (plain.sizes.storage_buffer, plain.sizes.uniform_buffer),
        (16, 16)
    );
    assert_eq!(
        (robust.sizes.storage_buffer, robust.sizes.uniform_buffer),
        (24, 20)
    );
}

#[test]
fn elements_are_packed_by_descriptor_size() {
    let limits = limits(true);
    assert_eq!(
        limits.placements(vk::DescriptorType::STORAGE_BUFFER, 2, 4),
        Some(vec![Placement {
            dst: 32,
            src: 0..16
        }])
    );
    assert_eq!(
        limits.placements(vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 1, 4),
        Some(vec![Placement {
            dst: 40,
            src: 0..40
        }])
    );
    assert_eq!(
        limits.placements(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 0, 1),
        None
    );
}

#[test]
fn split_combined_samplers_put_images_before_samplers() {
    let limits = limits(false);
    assert_eq!(
        limits.placements(vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 1, 4),
        Some(vec![
            Placement {
                dst: 32,
                src: 0..32
            },
            Placement {
                dst: 4 * 32 + 8,
                src: 32..40
            },
        ])
    );
}

#[test]
fn slots_are_aligned_and_bounded() {
    assert_eq!(next_slot(0, 100, 64, 1024), Some(0..100));
    assert_eq!(next_slot(100, 100, 64, 1024), Some(128..228));
    assert_eq!(next_slot(1000, 100, 64, 1024), None);
    assert_eq!(next_slot(u64::MAX - 8, 100, 64, u64::MAX), None);
}

#[test]
fn sets_need_the_heaps_their_descriptors_live_in() {
    let set = |kinds: &[vk::DescriptorType]| SetLayoutDesc {
        bindings: (0..)
            .zip(kinds)
            .map(|(binding, kind)| {
                BindingDesc::new(binding, *kind, 1, vk::ShaderStageFlags::COMPUTE)
            })
            .collect(),
        backing: SetBacking::Buffer,
    };
    use vk::DescriptorType as T;
    assert_eq!(heap_needs(&set(&[T::STORAGE_BUFFER])), (true, false));
    assert_eq!(heap_needs(&set(&[T::SAMPLER])), (false, true));
    assert_eq!(heap_needs(&set(&[T::COMBINED_IMAGE_SAMPLER])), (true, true));
    assert!(HeapKind::Mixed.serves(true, true));
    assert!(!HeapKind::Resources.serves(true, true));
    assert!(HeapKind::Samplers.serves(false, true));
}

#[test]
fn binds_respect_the_buffer_counts() {
    let limits = limits(true);
    assert_eq!(
        limits.check_binds(&[HeapKind::Resources, HeapKind::Samplers]),
        Ok(())
    );
    let too_many_samplers = [HeapKind::Samplers, HeapKind::Mixed];
    assert_eq!(
        limits.check_binds(&too_many_samplers),
        Err(DescriptorError::Limit {
            what: "maxSamplerDescriptorBufferBindings",
            value: 2,
            max: 1
        })
    );
    let too_many = [HeapKind::Resources; 4];
    assert!(matches!(
        limits.check_binds(&too_many),
        Err(DescriptorError::Limit {
            what: "maxDescriptorBufferBindings",
            ..
        })
    ));
}

#[test]
fn sets_must_end_within_the_range_shaders_can_reach() {
    let limits = limits(true);
    assert_eq!(limits.check_range(HeapKind::Resources, 0, 1 << 20), Ok(()));
    assert!(limits.check_range(HeapKind::Samplers, 4096, 1).is_err());
    assert!(limits.check_range(HeapKind::Mixed, 0, 1 << 13).is_err());
}
