//! Unit tests for descriptor pool sizing.

use ash::vk;

use super::pool_math::{next_capacity, pool_sizes, FIRST_CAPACITY, MAX_CAPACITY};
use super::PoolSizes;

#[test]
fn capacity_doubles_up_to_the_cap() {
    assert_eq!(next_capacity(None, false), FIRST_CAPACITY);
    assert_eq!(next_capacity(Some(64), false), 128);
    assert_eq!(next_capacity(Some(256), false), MAX_CAPACITY);
    assert_eq!(next_capacity(Some(MAX_CAPACITY), false), MAX_CAPACITY);
}

#[test]
fn variable_count_sets_get_a_pool_each() {
    assert_eq!(next_capacity(None, true), 1);
    assert_eq!(next_capacity(Some(1), true), 1);
}

#[test]
fn pool_sizes_scale_by_capacity_and_skip_empty_types() {
    let per_set = PoolSizes {
        counts: vec![
            (vk::DescriptorType::STORAGE_BUFFER, 3),
            (vk::DescriptorType::SAMPLER, 0),
            (vk::DescriptorType::INLINE_UNIFORM_BLOCK, 32),
        ],
        inline_blocks: 1,
    };
    let (sizes, inline_blocks) = pool_sizes(&per_set, 64);
    assert_eq!(inline_blocks, 64);
    let counts: Vec<_> = sizes
        .iter()
        .map(|size| (size.ty, size.descriptor_count))
        .collect();
    assert_eq!(
        counts,
        vec![
            (vk::DescriptorType::STORAGE_BUFFER, 192),
            (vk::DescriptorType::INLINE_UNIFORM_BLOCK, 2048)
        ]
    );
}

#[test]
fn pool_sizes_saturate_rather_than_wrap() {
    let per_set = PoolSizes {
        counts: vec![(vk::DescriptorType::SAMPLED_IMAGE, u32::MAX / 2)],
        inline_blocks: 0,
    };
    let (sizes, _) = pool_sizes(&per_set, 4);
    assert_eq!(sizes[0].descriptor_count, u32::MAX);
}
