//! Unit tests for push constant ranges.

use ash::vk;

use super::push_constants::{check_push, check_ranges};
use super::DescriptorError;

const VERTEX: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;

fn range(stages: vk::ShaderStageFlags, offset: u32, size: u32) -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: stages,
        offset,
        size,
    }
}

#[test]
fn ranges_are_aligned_and_inside_the_limit() {
    assert_eq!(
        check_ranges(&[range(VERTEX, 0, 64), range(FRAGMENT, 64, 64)], 128),
        Ok(())
    );
    assert!(matches!(
        check_ranges(&[range(VERTEX, 2, 4)], 128),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_ranges(&[range(VERTEX, 0, 0)], 128),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_ranges(&[range(vk::ShaderStageFlags::empty(), 0, 4)], 128),
        Err(DescriptorError::Invalid(_))
    ));
    assert_eq!(
        check_ranges(&[range(VERTEX, 64, 128)], 128),
        Err(DescriptorError::Limit {
            what: "maxPushConstantsSize",
            value: 192,
            max: 128
        })
    );
}

#[test]
fn ranges_name_stages_vulkan_defines() {
    let undefined = vk::ShaderStageFlags::from_raw(1 << 30);
    assert_eq!(
        check_ranges(&[range(VERTEX | undefined, 0, 4)], 128),
        Err(DescriptorError::Invalid(
            "the shader stages include one Vulkan doesn't define"
        ))
    );
    let all = range(vk::ShaderStageFlags::ALL, 0, 4);
    assert_eq!(check_ranges(&[all], 128), Ok(()));
}

#[test]
fn a_stage_appears_in_one_range() {
    let both = VERTEX | FRAGMENT;
    assert!(matches!(
        check_ranges(&[range(both, 0, 16), range(FRAGMENT, 16, 16)], 128),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn pushes_name_every_stage_of_the_ranges_they_touch() {
    let ranges = [range(VERTEX, 0, 16), range(VERTEX | FRAGMENT, 16, 16)];
    let ranges = &ranges[1..];
    assert_eq!(check_push(ranges, VERTEX | FRAGMENT, 16, 16), Ok(()));
    assert!(matches!(
        check_push(ranges, FRAGMENT, 16, 16),
        Err(DescriptorError::Invalid(_))
    ));
    let split = [range(VERTEX, 0, 16), range(FRAGMENT, 8, 16)];
    assert_eq!(check_push(&split, VERTEX | FRAGMENT, 8, 8), Ok(()));
    assert!(matches!(
        check_push(&split, VERTEX, 0, 16),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn pushes_name_a_stage() {
    let none = vk::ShaderStageFlags::empty();
    let refusal = Err(DescriptorError::Invalid("a push names at least one stage"));
    assert_eq!(
        check_push(&[range(VERTEX, 0, 16)], none, 1 << 20, 4),
        refusal
    );
    assert_eq!(check_push(&[], none, 0, 4), refusal);
}

#[test]
fn pushes_stay_inside_a_range_for_each_stage() {
    let ranges = [range(VERTEX, 0, 16)];
    assert_eq!(check_push(&ranges, VERTEX, 4, 8), Ok(()));
    assert!(matches!(
        check_push(&ranges, VERTEX, 8, 16),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_push(&ranges, FRAGMENT, 0, 4),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_push(&ranges, VERTEX, 2, 4),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_push(&ranges, VERTEX, 0, 0),
        Err(DescriptorError::Invalid(_))
    ));
}
