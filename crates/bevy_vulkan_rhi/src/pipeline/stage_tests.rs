//! Unit tests for SPIR-V checks, specialization constants and create flags.

use ash::vk;

use super::stage::{check_spirv, spirv_words, split_flags, Specialization};
use super::PipelineError;

const MAGIC: u32 = 0x0723_0203;

#[test]
fn spirv_needs_its_magic_number_and_a_header() {
    assert_eq!(check_spirv(&[MAGIC, 0x0001_0600, 0, 8, 0]), Ok(()));
    assert!(matches!(
        check_spirv(&[MAGIC, 0, 0, 0]),
        Err(PipelineError::InvalidSpirv(_))
    ));
    assert!(matches!(
        check_spirv(&[0x0203_0723, 0, 0, 0, 0]),
        Err(PipelineError::InvalidSpirv(_))
    ));
}

#[test]
fn spirv_bytes_become_little_endian_words() {
    let bytes = [0x03, 0x02, 0x23, 0x07, 1, 0, 0, 0];
    assert_eq!(spirv_words(&bytes), Ok(vec![MAGIC, 1]));
    assert!(matches!(
        spirv_words(&bytes[..7]),
        Err(PipelineError::InvalidSpirv(_))
    ));
}

#[test]
fn specialization_packs_constants_in_order() {
    let constants = Specialization::default()
        .u32(0, 7)
        .f32(3, 1.5)
        .bool(5, true);
    assert_eq!(constants.data().len(), 12);
    let entries: Vec<_> = constants
        .entries()
        .iter()
        .map(|e| (e.constant_id, e.offset, e.size))
        .collect();
    assert_eq!(entries, vec![(0, 0, 4), (3, 4, 4), (5, 8, 4)]);
    assert_eq!(&constants.data()[..4], &7_u32.to_ne_bytes());
    assert_eq!(&constants.data()[8..], &vk::TRUE.to_ne_bytes());
}

#[test]
fn a_later_value_for_a_constant_replaces_the_earlier() {
    let constants = Specialization::default().u32(2, 1).u32(2, 9);
    assert_eq!(constants.entries().len(), 1);
    assert_eq!(constants.data(), &9_u32.to_ne_bytes());
}

#[test]
fn legacy_flags_pass_through_without_maintenance5() {
    let flags = vk::PipelineCreateFlags2KHR::DISABLE_OPTIMIZATION
        | vk::PipelineCreateFlags2KHR::FAIL_ON_PIPELINE_COMPILE_REQUIRED;
    let (legacy, extended) = split_flags(flags, false).unwrap();
    assert_eq!(
        legacy,
        vk::PipelineCreateFlags::DISABLE_OPTIMIZATION
            | vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED
    );
    assert_eq!(extended, None);
}

#[test]
fn flags_past_32_bits_need_maintenance5() {
    let wide = vk::PipelineCreateFlags2KHR::from_raw(1 << 33);
    assert_eq!(
        split_flags(wide, false),
        Err(PipelineError::NeedsExtension("VK_KHR_maintenance5"))
    );
    assert_eq!(
        split_flags(wide, true),
        Ok((vk::PipelineCreateFlags::empty(), Some(wide)))
    );
}
