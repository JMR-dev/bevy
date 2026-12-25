//! Unit tests for sampler descriptions, keys and checks.

use ash::vk;

use super::*;

fn limits() -> SamplerLimits {
    SamplerLimits {
        max_anisotropy: 16.0,
        max_lod_bias: 15.0,
        anisotropy: true,
        filter_minmax: true,
        custom_border_colors: true,
        border_color_without_format: true,
        mirror_clamp_to_edge: true,
        cubic_range_clamp: true,
    }
}

#[test]
fn equal_descriptions_have_equal_keys() {
    let a = SamplerDesc::linear();
    let b = SamplerDesc::linear();
    assert_eq!(SamplerKey::new(&a), SamplerKey::new(&b));
    let biased = SamplerDesc {
        mip_lod_bias: 0.5,
        ..SamplerDesc::linear()
    };
    assert_ne!(SamplerKey::new(&a), SamplerKey::new(&biased));
    let clamped = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        ..SamplerDesc::linear()
    };
    assert_ne!(SamplerKey::new(&a), SamplerKey::new(&clamped));
}

#[test]
fn border_colors_and_reduction_are_part_of_the_key() {
    let custom = SamplerDesc {
        border: BorderColor::CustomFloat {
            color: [0.25, 0.5, 0.75, 1.0],
            format: vk::Format::R8G8B8A8_UNORM,
        },
        ..SamplerDesc::linear()
    };
    let other = SamplerDesc {
        border: BorderColor::CustomFloat {
            color: [0.25, 0.5, 0.75, 0.5],
            format: vk::Format::R8G8B8A8_UNORM,
        },
        ..SamplerDesc::linear()
    };
    assert_ne!(SamplerKey::new(&custom), SamplerKey::new(&other));
    let min = SamplerDesc {
        reduction: Some(vk::SamplerReductionMode::MIN),
        ..SamplerDesc::linear()
    };
    assert_ne!(
        SamplerKey::new(&min),
        SamplerKey::new(&SamplerDesc::linear())
    );
}

#[test]
fn a_plain_description_passes() {
    assert_eq!(check(&SamplerDesc::linear(), &limits()), Ok(()));
    assert_eq!(check(&SamplerDesc::default(), &limits()), Ok(()));
}

#[test]
fn values_vulkan_doesnt_define_are_refused() {
    let plain = SamplerDesc::linear();
    let repeat = vk::SamplerAddressMode::REPEAT;
    let descs = [
        SamplerDesc {
            mag_filter: vk::Filter::from_raw(99),
            ..plain
        },
        SamplerDesc {
            min_filter: vk::Filter::from_raw(-1),
            ..plain
        },
        SamplerDesc {
            mipmap_mode: vk::SamplerMipmapMode::from_raw(2),
            ..plain
        },
        SamplerDesc {
            address_modes: [repeat, repeat, vk::SamplerAddressMode::from_raw(5)],
            ..plain
        },
        SamplerDesc {
            compare: Some(vk::CompareOp::from_raw(8)),
            ..plain
        },
        SamplerDesc {
            border: BorderColor::Standard(vk::BorderColor::from_raw(6)),
            ..plain
        },
        SamplerDesc {
            reduction: Some(vk::SamplerReductionMode::from_raw(3)),
            ..plain
        },
    ];
    for desc in descs {
        assert_eq!(
            check(&desc, &limits()),
            Err(SamplerError::Invalid(
                "a filter, mode or other value isn't one samplers have"
            )),
            "{desc:?}"
        );
    }
}

#[test]
fn anisotropy_needs_the_feature_and_a_valid_amount() {
    let desc = SamplerDesc {
        max_anisotropy: Some(8.0),
        ..SamplerDesc::linear()
    };
    assert_eq!(check(&desc, &limits()), Ok(()));
    let disabled = SamplerLimits {
        anisotropy: false,
        ..limits()
    };
    assert_eq!(
        check(&desc, &disabled),
        Err(SamplerError::FeatureNotEnabled("samplerAnisotropy"))
    );
    for amount in [0.5, 32.0, f32::NAN] {
        let bad = SamplerDesc {
            max_anisotropy: Some(amount),
            ..SamplerDesc::linear()
        };
        assert!(
            matches!(check(&bad, &limits()), Err(SamplerError::Invalid(_))),
            "{amount}"
        );
    }
}

#[test]
fn cubic_filters_are_not_anisotropic() {
    let cubic = vk::Filter::CUBIC_EXT;
    let magnified = SamplerDesc {
        mag_filter: cubic,
        ..SamplerDesc::linear()
    };
    let minified = SamplerDesc {
        min_filter: cubic,
        ..SamplerDesc::linear()
    };
    for desc in [magnified, minified] {
        assert_eq!(check(&desc, &limits()), Ok(()), "{desc:?}");
        let anisotropic = SamplerDesc {
            max_anisotropy: Some(8.0),
            ..desc
        };
        assert_eq!(
            check(&anisotropic, &limits()),
            Err(SamplerError::Invalid("cubic filters can't be anisotropic")),
            "{anisotropic:?}"
        );
    }
}

#[test]
fn lod_values_must_be_ordered_and_in_range() {
    let backwards = SamplerDesc {
        min_lod: 4.0,
        max_lod: 2.0,
        ..SamplerDesc::linear()
    };
    let biased = SamplerDesc {
        mip_lod_bias: 20.0,
        ..SamplerDesc::linear()
    };
    let nan = SamplerDesc {
        min_lod: f32::NAN,
        ..SamplerDesc::linear()
    };
    for desc in [backwards, biased, nan] {
        assert!(
            matches!(check(&desc, &limits()), Err(SamplerError::Invalid(_))),
            "{desc:?}"
        );
    }
}

#[test]
fn reduction_and_custom_borders_need_their_features() {
    let min = SamplerDesc {
        reduction: Some(vk::SamplerReductionMode::MIN),
        ..SamplerDesc::linear()
    };
    let no_minmax = SamplerLimits {
        filter_minmax: false,
        ..limits()
    };
    assert_eq!(
        check(&min, &no_minmax),
        Err(SamplerError::FeatureNotEnabled("samplerFilterMinmax"))
    );
    let custom = SamplerDesc {
        border: BorderColor::CustomInt {
            color: [1, 2, 3, 4],
            format: vk::Format::R8G8B8A8_UINT,
        },
        ..SamplerDesc::linear()
    };
    let no_custom = SamplerLimits {
        custom_border_colors: false,
        ..limits()
    };
    assert_eq!(
        check(&custom, &no_custom),
        Err(SamplerError::FeatureNotEnabled("customBorderColors"))
    );
}

#[test]
fn custom_borders_come_with_their_color() {
    for color in [
        vk::BorderColor::FLOAT_CUSTOM_EXT,
        vk::BorderColor::INT_CUSTOM_EXT,
    ] {
        let desc = SamplerDesc {
            border: BorderColor::Standard(color),
            ..SamplerDesc::linear()
        };
        assert_eq!(
            check(&desc, &limits()),
            Err(SamplerError::Invalid(
                "a custom border color needs CustomFloat or CustomInt"
            ))
        );
    }
}

#[test]
fn comparison_only_averages() {
    let comparing = |reduction| SamplerDesc {
        compare: Some(vk::CompareOp::LESS),
        reduction,
        ..SamplerDesc::linear()
    };
    let average = vk::SamplerReductionMode::WEIGHTED_AVERAGE;
    assert_eq!(check(&comparing(None), &limits()), Ok(()));
    assert_eq!(check(&comparing(Some(average)), &limits()), Ok(()));
    for mode in [vk::SamplerReductionMode::MIN, vk::SamplerReductionMode::MAX] {
        assert_eq!(
            check(&comparing(Some(mode)), &limits()),
            Err(SamplerError::Invalid(
                "comparing samplers can't use min or max filtering"
            ))
        );
    }
}

#[test]
fn mirrored_clamping_needs_its_feature() {
    for axis in 0..3 {
        let mut desc = SamplerDesc::linear();
        desc.address_modes[axis] = vk::SamplerAddressMode::MIRROR_CLAMP_TO_EDGE;
        assert_eq!(check(&desc, &limits()), Ok(()));
        let without = SamplerLimits {
            mirror_clamp_to_edge: false,
            ..limits()
        };
        assert_eq!(
            check(&desc, &without),
            Err(SamplerError::FeatureNotEnabled("samplerMirrorClampToEdge"))
        );
    }
}

#[test]
fn clamping_to_the_range_of_texels_needs_cubic_filters_and_its_feature() {
    let clamping = |mag_filter, min_filter| SamplerDesc {
        mag_filter,
        min_filter,
        reduction: Some(vk::SamplerReductionMode::WEIGHTED_AVERAGE_RANGECLAMP_QCOM),
        ..SamplerDesc::linear()
    };
    let (linear, cubic) = (vk::Filter::LINEAR, vk::Filter::CUBIC_EXT);
    assert_eq!(check(&clamping(cubic, cubic), &limits()), Ok(()));
    for (mag, min) in [(linear, linear), (cubic, linear), (linear, cubic)] {
        assert_eq!(
            check(&clamping(mag, min), &limits()),
            Err(SamplerError::Invalid(
                "clamping averages to the range of the texels needs cubic filters"
            ))
        );
    }
    let without = SamplerLimits {
        cubic_range_clamp: false,
        ..limits()
    };
    assert_eq!(
        check(&clamping(cubic, cubic), &without),
        Err(SamplerError::FeatureNotEnabled("cubicRangeClamp"))
    );
}

#[test]
fn ycbcr_samplers_only_average() {
    let min = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        reduction: Some(vk::SamplerReductionMode::MIN),
        ..SamplerDesc::linear()
    };
    assert_eq!(
        check_ycbcr(&min, vk::Filter::LINEAR),
        Err(SamplerError::Invalid(
            "YCbCr samplers can't use min or max filtering"
        ))
    );
}

#[test]
fn a_custom_border_without_a_format_needs_its_feature() {
    let desc = SamplerDesc {
        border: BorderColor::CustomFloat {
            color: [0.0; 4],
            format: vk::Format::UNDEFINED,
        },
        ..SamplerDesc::linear()
    };
    assert_eq!(check(&desc, &limits()), Ok(()));
    let without = SamplerLimits {
        border_color_without_format: false,
        ..limits()
    };
    assert_eq!(
        check(&desc, &without),
        Err(SamplerError::FeatureNotEnabled(
            "customBorderColorWithoutFormat"
        ))
    );
}

#[test]
fn custom_borders_are_integers_when_their_format_is() {
    use vk::Format as F;
    let float = |format| BorderColor::CustomFloat {
        color: [0.5; 4],
        format,
    };
    let int = |format| BorderColor::CustomInt {
        color: [1; 4],
        format,
    };
    let mismatch = Err(SamplerError::Invalid(
        "a custom border color is integers when its format is, and floats otherwise",
    ));
    let cases = [
        (float(F::R8G8B8A8_UNORM), Ok(())),
        (float(F::R16G16B16A16_SFLOAT), Ok(())),
        (float(F::R8G8B8A8_UINT), mismatch),
        (float(F::R32_SINT), mismatch),
        (int(F::R8G8B8A8_UINT), Ok(())),
        (int(F::R32_SINT), Ok(())),
        (int(F::R8G8B8A8_SRGB), mismatch),
        (int(F::UNDEFINED), Ok(())),
        (int(F::D32_SFLOAT), Ok(())),
        (float(F::S8_UINT), Ok(())),
    ];
    for (border, expected) in cases {
        let desc = SamplerDesc {
            border,
            ..SamplerDesc::linear()
        };
        assert_eq!(check(&desc, &limits()), expected, "{border:?}");
    }
}

#[test]
fn ycbcr_samplers_clamp_and_match_the_chroma_filter() {
    let ok = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        ..SamplerDesc::linear()
    };
    assert_eq!(check_ycbcr(&ok, vk::Filter::LINEAR), Ok(()));
    let repeat = SamplerDesc::linear();
    let anisotropic = SamplerDesc {
        max_anisotropy: Some(4.0),
        ..ok
    };
    let unnormalized = SamplerDesc {
        unnormalized_coordinates: true,
        ..ok
    };
    for desc in [repeat, anisotropic, unnormalized] {
        assert!(
            matches!(
                check_ycbcr(&desc, vk::Filter::LINEAR),
                Err(SamplerError::Invalid(_))
            ),
            "{desc:?}"
        );
    }
    assert!(matches!(
        check_ycbcr(&ok, vk::Filter::NEAREST),
        Err(SamplerError::Invalid(_))
    ));
}

#[test]
fn unnormalized_coordinates_restrict_the_rest() {
    let ok = SamplerDesc {
        unnormalized_coordinates: true,
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        max_lod: 0.0,
        ..SamplerDesc::default()
    };
    assert_eq!(check(&ok, &limits()), Ok(()));
    let repeat = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::REPEAT; 3],
        ..ok
    };
    let linear_mips = SamplerDesc {
        mipmap_mode: vk::SamplerMipmapMode::LINEAR,
        ..ok
    };
    let compare = SamplerDesc {
        compare: Some(vk::CompareOp::LESS),
        ..ok
    };
    for desc in [repeat, linear_mips, compare] {
        assert!(
            matches!(check(&desc, &limits()), Err(SamplerError::Invalid(_))),
            "{desc:?}"
        );
    }
}
