//! Unit tests for checking where descriptor writes land.

use ash::vk;

use super::write_check::{check_target, WriteKind};
use super::{BindingDesc, DescriptorError, SetLayoutDesc};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;

fn layout() -> SetLayoutDesc {
    SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 2, COMPUTE),
            BindingDesc::new(1, vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 4, COMPUTE),
            BindingDesc::new(2, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 32, COMPUTE),
            BindingDesc::new(3, vk::DescriptorType::SAMPLED_IMAGE, 100, COMPUTE)
                .with_flags(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT),
        ],
        push: false,
    }
}

#[test]
fn writes_match_their_binding_type() {
    let desc = layout();
    assert_eq!(
        check_target(&desc, 100, 0, 0, 2, WriteKind::Buffers).map(|b| b.binding),
        Ok(0)
    );
    assert_eq!(
        check_target(&desc, 100, 1, 0, 1, WriteKind::Images).map(|b| b.binding),
        Ok(1)
    );
    assert!(matches!(
        check_target(&desc, 100, 0, 0, 1, WriteKind::Images),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_target(&desc, 100, 1, 0, 1, WriteKind::Samplers),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_target(&desc, 100, 9, 0, 1, WriteKind::Buffers),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn writes_stay_inside_their_binding() {
    let desc = layout();
    assert!(matches!(
        check_target(&desc, 100, 0, 1, 2, WriteKind::Buffers),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_target(&desc, 100, 1, 0, 0, WriteKind::Images),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(check_target(&desc, 100, 1, 3, 1, WriteKind::Images).is_ok());
}

#[test]
fn variable_bindings_end_at_the_sets_count() {
    let desc = layout();
    assert!(check_target(&desc, 10, 3, 9, 1, WriteKind::Images).is_ok());
    assert!(matches!(
        check_target(&desc, 10, 3, 9, 2, WriteKind::Images),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn inline_writes_are_aligned_byte_ranges() {
    let desc = layout();
    assert!(check_target(&desc, 100, 2, 8, 16, WriteKind::Inline).is_ok());
    assert!(matches!(
        check_target(&desc, 100, 2, 2, 4, WriteKind::Inline),
        Err(DescriptorError::Invalid(_))
    ));
    assert!(matches!(
        check_target(&desc, 100, 2, 16, 32, WriteKind::Inline),
        Err(DescriptorError::Invalid(_))
    ));
}
