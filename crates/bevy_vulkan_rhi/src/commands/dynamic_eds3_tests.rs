//! Unit tests for the checks the extended dynamic state setters make
//! before recording.

use ash::vk;

use super::dynamic_bias_stipple::{depth_bias_features, DepthBias2};
use super::dynamic_eds3::{line_mode_feature, sample_words};
use super::dynamic_eds3_blend::check_advanced;
use super::CommandError;
use crate::capabilities::capability::Feature;

#[test]
fn a_sample_mask_has_a_word_per_32_samples() {
    assert_eq!(sample_words(vk::SampleCountFlags::TYPE_1).unwrap(), 1);
    assert_eq!(sample_words(vk::SampleCountFlags::TYPE_32).unwrap(), 1);
    assert_eq!(sample_words(vk::SampleCountFlags::TYPE_64).unwrap(), 2);
    let two = vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_4;
    for samples in [vk::SampleCountFlags::empty(), two] {
        assert!(matches!(
            sample_words(samples),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn line_modes_name_their_features() {
    let mode = vk::LineRasterizationModeEXT::BRESENHAM;
    let feature = line_mode_feature(mode).unwrap().map(Feature::name);
    assert_eq!(feature, Some("bresenhamLines"));
    assert_eq!(
        line_mode_feature(vk::LineRasterizationModeEXT::DEFAULT).unwrap(),
        None
    );
    let unknown = vk::LineRasterizationModeEXT::from_raw(99);
    assert!(matches!(
        line_mode_feature(unknown),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn depth_bias_choices_name_their_features() {
    let plain = DepthBias2 {
        constant: 1.0,
        clamp: 0.0,
        slope: 0.0,
        representation: vk::DepthBiasRepresentationEXT::LEAST_REPRESENTABLE_VALUE_FORMAT,
        exact: false,
    };
    assert!(depth_bias_features(&plain).unwrap().is_empty());
    let every = DepthBias2 {
        clamp: 0.5,
        representation: vk::DepthBiasRepresentationEXT::FLOAT,
        exact: true,
        ..plain
    };
    let features = depth_bias_features(&every).unwrap();
    let names: Vec<_> = features.into_iter().map(Feature::name).collect();
    assert_eq!(
        names,
        ["floatRepresentation", "depthBiasClamp", "depthBiasExact"]
    );
    let unknown = DepthBias2 {
        representation: vk::DepthBiasRepresentationEXT::from_raw(99),
        ..plain
    };
    assert!(depth_bias_features(&unknown).is_err());
}

#[test]
fn advanced_blending_stays_within_what_the_device_supports() {
    let properties = vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT {
        advanced_blend_max_color_attachments: 1,
        advanced_blend_non_premultiplied_src_color: vk::FALSE,
        advanced_blend_non_premultiplied_dst_color: vk::TRUE,
        advanced_blend_correlated_overlap: vk::FALSE,
        ..Default::default()
    };
    let premultiplied = vk::ColorBlendAdvancedEXT {
        advanced_blend_op: vk::BlendOp::MULTIPLY_EXT,
        src_premultiplied: vk::TRUE,
        dst_premultiplied: vk::FALSE,
        blend_overlap: vk::BlendOverlapEXT::UNCORRELATED,
        clamp_results: vk::FALSE,
    };
    assert!(check_advanced(0, &[premultiplied], &properties).is_ok());
    assert!(matches!(
        check_advanced(1, &[premultiplied], &properties),
        Err(CommandError::OverLimit { .. })
    ));
    let unsupported = [
        vk::ColorBlendAdvancedEXT {
            src_premultiplied: vk::FALSE,
            ..premultiplied
        },
        vk::ColorBlendAdvancedEXT {
            blend_overlap: vk::BlendOverlapEXT::CONJOINT,
            ..premultiplied
        },
    ];
    for blend in unsupported {
        assert!(matches!(
            check_advanced(0, &[blend], &properties),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn advanced_blending_takes_only_operations_and_overlaps_the_device_has() {
    let some = vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT {
        advanced_blend_max_color_attachments: 1,
        advanced_blend_correlated_overlap: vk::TRUE,
        ..Default::default()
    };
    let all = vk::PhysicalDeviceBlendOperationAdvancedPropertiesEXT {
        advanced_blend_all_operations: vk::TRUE,
        ..some
    };
    let undefined_op = vk::BlendOp::from_raw(99);
    let undefined_overlap = vk::BlendOverlapEXT::from_raw(99);
    let disjoint = vk::BlendOverlapEXT::DISJOINT;
    let cases = [
        (vk::BlendOp::MULTIPLY_EXT, disjoint, &some, true),
        (vk::BlendOp::PLUS_EXT, disjoint, &some, false),
        (vk::BlendOp::PLUS_EXT, disjoint, &all, true),
        (undefined_op, disjoint, &all, false),
        (vk::BlendOp::MULTIPLY_EXT, undefined_overlap, &all, false),
    ];
    for (advanced_blend_op, blend_overlap, properties, allowed) in cases {
        let blend = vk::ColorBlendAdvancedEXT {
            advanced_blend_op,
            src_premultiplied: vk::TRUE,
            dst_premultiplied: vk::TRUE,
            blend_overlap,
            clamp_results: vk::FALSE,
        };
        assert_eq!(
            check_advanced(0, &[blend], properties).is_ok(),
            allowed,
            "{advanced_blend_op:?}, {blend_overlap:?}"
        );
    }
}
