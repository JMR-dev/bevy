//! Unit tests for dynamic offset checks.

use ash::vk;

use super::dynamic_offsets::{check_dynamic_offsets, DynamicSlot};
use super::write_check::BufferLimits;
use super::DescriptorError;

const LIMITS: BufferLimits = BufferLimits {
    uniform_alignment: 256,
    storage_alignment: 64,
    max_uniform_range: 65536,
    max_storage_range: u64::MAX,
};

fn uniform(extent: Option<(u64, u64, u64)>) -> DynamicSlot {
    DynamicSlot {
        kind: vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC,
        extent,
    }
}

fn storage(extent: Option<(u64, u64, u64)>) -> DynamicSlot {
    DynamicSlot {
        kind: vk::DescriptorType::STORAGE_BUFFER_DYNAMIC,
        extent,
    }
}

#[test]
fn one_offset_per_dynamic_descriptor() {
    let slots = [uniform(Some((0, 64, 1024))), storage(Some((0, 64, 1024)))];
    assert_eq!(check_dynamic_offsets(&slots, &[256, 64], &LIMITS), Ok(()));
    assert_eq!(
        check_dynamic_offsets(&slots, &[256], &LIMITS),
        Err(DescriptorError::Invalid(
            "one dynamic offset is needed per dynamic descriptor"
        ))
    );
}

#[test]
fn offsets_meet_their_types_alignment() {
    let slots = [uniform(Some((0, 64, 1024))), storage(Some((0, 64, 1024)))];
    assert!(matches!(
        check_dynamic_offsets(&slots, &[64, 64], &LIMITS),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_dynamic_offsets(&slots, &[256, 32], &LIMITS),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn offsets_keep_the_range_inside_the_buffer() {
    let slots = [storage(Some((64, 128, 512)))];
    assert_eq!(check_dynamic_offsets(&slots, &[320], &LIMITS), Ok(()));
    assert!(matches!(
        check_dynamic_offsets(&slots, &[384], &LIMITS),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn unwritten_descriptors_take_any_aligned_offset() {
    let slots = [storage(None)];
    assert_eq!(check_dynamic_offsets(&slots, &[64 * 1000], &LIMITS), Ok(()));
}
