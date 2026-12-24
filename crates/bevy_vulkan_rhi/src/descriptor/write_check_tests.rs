//! Unit tests for checking where descriptor writes land.

use ash::vk;

use super::write_check::{
    check_entries, check_target, template_data_is_aligned, template_data_size, WriteKind,
};
use super::SetBacking;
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
        backing: SetBacking::Pool,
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

fn entry(
    kind: vk::DescriptorType,
    count: u32,
    offset: usize,
    stride: usize,
) -> vk::DescriptorUpdateTemplateEntry {
    vk::DescriptorUpdateTemplateEntry {
        dst_binding: 0,
        dst_array_element: 0,
        descriptor_count: count,
        descriptor_type: kind,
        offset,
        stride,
    }
}

#[test]
fn template_data_covers_the_last_element_of_each_entry() {
    let buffer_info = size_of::<vk::DescriptorBufferInfo>();
    let image_info = size_of::<vk::DescriptorImageInfo>();
    let entries = [
        entry(vk::DescriptorType::STORAGE_BUFFER, 3, 0, 32),
        entry(vk::DescriptorType::SAMPLED_IMAGE, 1, 200, 0),
    ];
    assert_eq!(template_data_size(&entries), Some(200 + image_info));
    let buffers = [entry(vk::DescriptorType::STORAGE_BUFFER, 3, 0, 32)];
    assert_eq!(template_data_size(&buffers), Some(64 + buffer_info));
    let texels = [entry(vk::DescriptorType::UNIFORM_TEXEL_BUFFER, 2, 8, 8)];
    assert_eq!(template_data_size(&texels), Some(24));
}

#[test]
fn template_descriptors_are_aligned_and_inline_bytes_are_not() {
    let buffer = vk::DescriptorType::STORAGE_BUFFER;
    let inline = vk::DescriptorType::INLINE_UNIFORM_BLOCK;
    let cases = [
        (entry(buffer, 1, 0, 0), 64, true),
        (entry(buffer, 1, 0, 0), 65, false),
        (entry(buffer, 1, 4, 0), 64, false),
        (entry(buffer, 1, 4, 0), 68, true),
        (entry(buffer, 2, 0, 28), 64, false),
        (entry(buffer, 1, 0, 28), 64, true),
        (entry(buffer, 2, 0, 32), 64, true),
        (entry(inline, 8, 3, 0), 65, true),
    ];
    for (entry, address, expected) in cases {
        let aligned = template_data_is_aligned(&[entry], address);
        assert_eq!(aligned, expected, "{entry:?} at {address}");
    }
}

#[test]
fn inline_template_entries_count_bytes() {
    let inline = [entry(vk::DescriptorType::INLINE_UNIFORM_BLOCK, 16, 4, 0)];
    assert_eq!(template_data_size(&inline), Some(20));
}

#[test]
fn template_entries_need_a_count_and_a_known_type() {
    assert_eq!(
        template_data_size(&[entry(vk::DescriptorType::STORAGE_BUFFER, 0, 0, 0)]),
        None
    );
    assert_eq!(
        template_data_size(&[entry(vk::DescriptorType::MUTABLE_EXT, 1, 0, 0)]),
        None
    );
    assert_eq!(
        template_data_size(&[entry(vk::DescriptorType::STORAGE_BUFFER, 2, usize::MAX, 8)]),
        None
    );
}

#[test]
fn template_entries_have_their_bindings_type() {
    let desc = layout();
    let check = |kind| check_entries(&desc, 100, &[entry(kind, 1, 0, 0)]);
    assert_eq!(check(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC), Ok(()));
    assert_eq!(
        check(vk::DescriptorType::UNIFORM_BUFFER),
        Err(DescriptorError::Invalid(
            "a template entry's type must equal its binding's"
        ))
    );
    assert_eq!(
        check(vk::DescriptorType::MUTABLE_EXT),
        Err(DescriptorError::Invalid(
            "templates of this descriptor type aren't wrapped yet"
        ))
    );
}

#[test]
fn write_kinds_follow_descriptor_types() {
    assert_eq!(
        WriteKind::of(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC),
        Some(WriteKind::Buffers)
    );
    assert_eq!(
        WriteKind::of(vk::DescriptorType::INPUT_ATTACHMENT),
        Some(WriteKind::Images)
    );
    assert_eq!(
        WriteKind::of(vk::DescriptorType::SAMPLER),
        Some(WriteKind::Samplers)
    );
    assert_eq!(
        WriteKind::of(vk::DescriptorType::STORAGE_TEXEL_BUFFER),
        Some(WriteKind::TexelBuffers)
    );
    assert_eq!(
        WriteKind::of(vk::DescriptorType::INLINE_UNIFORM_BLOCK),
        Some(WriteKind::Inline)
    );
    assert_eq!(
        WriteKind::of(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR),
        Some(WriteKind::AccelerationStructures)
    );
}
