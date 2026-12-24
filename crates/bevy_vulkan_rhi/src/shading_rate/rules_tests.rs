//! Unit tests for fragment shading rate checks.

use ash::vk;
use ash::vk::FragmentShadingRateCombinerOpKHR as Op;

use super::rules::{
    attachment_rate, check_fragment_shading_rate, check_rates_enabled, check_texel_size,
    FragmentShadingRate, ShadingRateError, ShadingRateSupport, TexelLimits,
};

const EVERYTHING: ShadingRateSupport = ShadingRateSupport {
    pipeline: true,
    primitive: true,
    attachment: true,
    non_trivial_combiners: true,
};

fn extent(width: u32, height: u32) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

#[test]
fn fragment_sizes_are_one_two_or_four_pixels_a_side() {
    for (width, height) in [(1, 1), (2, 1), (4, 2), (4, 4)] {
        let rate = FragmentShadingRate::new(width, height);
        assert_eq!(check_fragment_shading_rate(&rate, &EVERYTHING), Ok(()));
    }
    for (width, height) in [(0, 1), (3, 1), (1, 8)] {
        let rate = FragmentShadingRate::new(width, height);
        assert!(matches!(
            check_fragment_shading_rate(&rate, &EVERYTHING),
            Err(ShadingRateError::Invalid(_))
        ));
    }
}

#[test]
fn coarse_pipeline_rates_need_pipeline_shading_rates() {
    let without = ShadingRateSupport {
        pipeline: false,
        ..EVERYTHING
    };
    assert_eq!(
        check_fragment_shading_rate(&FragmentShadingRate::default(), &without),
        Ok(())
    );
    assert_eq!(
        check_fragment_shading_rate(&FragmentShadingRate::new(2, 2), &without),
        Err(ShadingRateError::NotEnabled("pipelineFragmentShadingRate"))
    );
}

#[test]
fn any_one_rate_feature_lets_lists_set_rates() {
    let none = ShadingRateSupport::default();
    let pipeline = ShadingRateSupport {
        pipeline: true,
        ..none
    };
    let primitive = ShadingRateSupport {
        primitive: true,
        ..none
    };
    let attachment = ShadingRateSupport {
        attachment: true,
        ..none
    };
    for support in [pipeline, primitive, attachment] {
        assert_eq!(check_rates_enabled(&support), Ok(()), "{support:?}");
    }
    assert!(matches!(
        check_rates_enabled(&none),
        Err(ShadingRateError::NotEnabled(_))
    ));
}

#[test]
fn combiners_need_the_rate_they_combine() {
    let replace_primitive = FragmentShadingRate {
        combiner_ops: [Op::REPLACE, Op::KEEP],
        ..FragmentShadingRate::default()
    };
    let replace_attachment = FragmentShadingRate {
        combiner_ops: [Op::KEEP, Op::REPLACE],
        ..FragmentShadingRate::default()
    };
    let no_primitive = ShadingRateSupport {
        primitive: false,
        ..EVERYTHING
    };
    let no_attachment = ShadingRateSupport {
        attachment: false,
        ..EVERYTHING
    };
    assert_eq!(
        check_fragment_shading_rate(&replace_primitive, &no_primitive),
        Err(ShadingRateError::NotEnabled("primitiveFragmentShadingRate"))
    );
    assert_eq!(
        check_fragment_shading_rate(&replace_attachment, &no_attachment),
        Err(ShadingRateError::NotEnabled(
            "attachmentFragmentShadingRate"
        ))
    );
    assert_eq!(
        check_fragment_shading_rate(&replace_attachment, &no_primitive),
        Ok(())
    );
}

#[test]
fn combining_rates_needs_non_trivial_combiners() {
    let max = FragmentShadingRate {
        combiner_ops: [Op::MAX, Op::KEEP],
        ..FragmentShadingRate::default()
    };
    let trivial_only = ShadingRateSupport {
        non_trivial_combiners: false,
        ..EVERYTHING
    };
    assert!(matches!(
        check_fragment_shading_rate(&max, &trivial_only),
        Err(ShadingRateError::Unsupported(_))
    ));
    assert_eq!(check_fragment_shading_rate(&max, &EVERYTHING), Ok(()));
    let unknown = FragmentShadingRate {
        combiner_ops: [Op::from_raw(9), Op::KEEP],
        ..FragmentShadingRate::default()
    };
    assert!(matches!(
        check_fragment_shading_rate(&unknown, &EVERYTHING),
        Err(ShadingRateError::Invalid(_))
    ));
}

#[test]
fn attachment_texels_are_powers_of_two_within_the_limits() {
    let limits = TexelLimits {
        min: extent(8, 8),
        max: extent(32, 32),
        max_aspect_ratio: 2,
    };
    assert_eq!(check_texel_size(extent(16, 16), &limits), Ok(()));
    assert_eq!(check_texel_size(extent(16, 32), &limits), Ok(()));
    for refused in [
        extent(12, 12),
        extent(4, 8),
        extent(64, 32),
        extent(8, 32),
        extent(32, 8),
    ] {
        assert!(
            matches!(
                check_texel_size(refused, &limits),
                Err(ShadingRateError::Invalid(_))
            ),
            "{refused:?}"
        );
    }
}

#[test]
fn attachment_rates_pack_each_side_as_a_log2() {
    assert_eq!(attachment_rate(1, 1), Ok(0));
    assert_eq!(attachment_rate(1, 2), Ok(1));
    assert_eq!(attachment_rate(2, 1), Ok(4));
    assert_eq!(attachment_rate(2, 2), Ok(5));
    assert_eq!(attachment_rate(4, 4), Ok(10));
    assert!(attachment_rate(3, 1).is_err());
}
