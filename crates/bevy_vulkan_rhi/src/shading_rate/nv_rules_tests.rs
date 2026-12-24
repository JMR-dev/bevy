//! Unit tests for NVIDIA's shading rate image and enum checks.

use ash::vk;
use ash::vk::CoarseSampleOrderTypeNV as Order;
use ash::vk::FragmentShadingRateCombinerOpKHR as Op;
use ash::vk::FragmentShadingRateNV as Rate;
use ash::vk::ShadingRatePaletteEntryNV as Entry;

use super::nv_image::{check_image_state, ShadingRateImageState};
use super::nv_rules::{
    check_coarse_orders, check_enum_rate, check_palettes, is_rate_view, CustomSampleOrder,
    EnumRateSupport, EnumShadingRate, ImageRateSupport,
};
use super::{ShadingRateError, ShadingRateSupport};

const IMAGE: ImageRateSupport = ImageRateSupport {
    shading_rate_image: true,
    coarse_sample_order: true,
    palette_size: 12,
    max_coarse_samples: 16,
};

const ENUMS: EnumRateSupport = EnumRateSupport {
    enums: true,
    supersample: true,
    no_invocations: true,
    max_invocations: vk::SampleCountFlags::TYPE_8,
};

const KHR: ShadingRateSupport = ShadingRateSupport {
    pipeline: true,
    primitive: true,
    attachment: true,
    non_trivial_combiners: true,
};

#[test]
fn palettes_hold_known_entries_up_to_the_palette_size() {
    let entries = [
        Entry::TYPE_1_INVOCATION_PER_PIXEL,
        Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS,
    ];
    assert_eq!(check_palettes(&[&entries], &IMAGE), Ok(()));
    let small = ImageRateSupport {
        palette_size: 1,
        ..IMAGE
    };
    assert!(matches!(
        check_palettes(&[&entries], &small),
        Err(ShadingRateError::Invalid(_))
    ));
    for refused in [&[][..], &[Entry::from_raw(12)][..]] {
        assert!(matches!(
            check_palettes(&[refused], &IMAGE),
            Err(ShadingRateError::Invalid(_))
        ));
    }
    let off = ImageRateSupport {
        shading_rate_image: false,
        ..IMAGE
    };
    assert_eq!(
        check_palettes(&[&entries], &off),
        Err(ShadingRateError::NotEnabled("shadingRateImage"))
    );
}

#[test]
fn rate_images_are_one_flat_r8_uint_layer() {
    use vk::ImageViewType as View;
    let rates = vk::Format::R8_UINT;
    for (view_type, format, layers, expected) in [
        (View::TYPE_2D, rates, 1, true),
        (View::TYPE_2D_ARRAY, rates, 1, true),
        (View::TYPE_2D_ARRAY, rates, 2, false),
        (View::TYPE_2D, vk::Format::R8_UNORM, 1, false),
        (View::TYPE_1D, rates, 1, false),
        (View::TYPE_1D_ARRAY, rates, 1, false),
        (View::TYPE_3D, rates, 1, false),
    ] {
        let usable = is_rate_view(view_type, format, layers);
        assert_eq!(usable, expected, "{view_type:?} {format:?} {layers}");
    }
}

fn location(pixel_x: u32, pixel_y: u32, sample: u32) -> vk::CoarseSampleLocationNV {
    vk::CoarseSampleLocationNV {
        pixel_x,
        pixel_y,
        sample,
    }
}

/// Every sample of a 2 × 2 fragment at one sample per pixel, row by row.
const TWO_BY_TWO: [vk::CoarseSampleLocationNV; 4] = [
    vk::CoarseSampleLocationNV {
        pixel_x: 0,
        pixel_y: 0,
        sample: 0,
    },
    vk::CoarseSampleLocationNV {
        pixel_x: 1,
        pixel_y: 0,
        sample: 0,
    },
    vk::CoarseSampleLocationNV {
        pixel_x: 0,
        pixel_y: 1,
        sample: 0,
    },
    vk::CoarseSampleLocationNV {
        pixel_x: 1,
        pixel_y: 1,
        sample: 0,
    },
];

fn custom(
    rate: Entry,
    samples: u32,
    locations: &[vk::CoarseSampleLocationNV],
) -> CustomSampleOrder<'_> {
    CustomSampleOrder {
        shading_rate: rate,
        sample_count: samples,
        locations,
    }
}

#[test]
fn coarse_orders_beyond_the_default_need_their_feature() {
    assert_eq!(check_coarse_orders(Order::DEFAULT, &[], &IMAGE), Ok(()));
    assert_eq!(check_coarse_orders(Order::PIXEL_MAJOR, &[], &IMAGE), Ok(()));
    let without = ImageRateSupport {
        coarse_sample_order: false,
        ..IMAGE
    };
    assert_eq!(
        check_coarse_orders(Order::SAMPLE_MAJOR, &[], &without),
        Err(ShadingRateError::NotEnabled("shadingRateCoarseSampleOrder"))
    );
    let order = custom(Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS, 1, &TWO_BY_TWO);
    assert!(matches!(
        check_coarse_orders(Order::PIXEL_MAJOR, &[order], &IMAGE),
        Err(ShadingRateError::Invalid(_))
    ));
}

#[test]
fn custom_orders_name_each_sample_of_a_coarse_fragment_once() {
    let rate = Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS;
    let order = custom(rate, 1, &TWO_BY_TWO);
    assert_eq!(check_coarse_orders(Order::CUSTOM, &[order], &IMAGE), Ok(()));
    let repeated = [TWO_BY_TWO[0], TWO_BY_TWO[0], TWO_BY_TWO[2], TWO_BY_TWO[3]];
    let outside = [
        TWO_BY_TWO[0],
        TWO_BY_TWO[1],
        TWO_BY_TWO[2],
        location(2, 1, 0),
    ];
    let too_few = &TWO_BY_TWO[..3];
    let bad_sample = [
        TWO_BY_TWO[0],
        TWO_BY_TWO[1],
        TWO_BY_TWO[2],
        location(1, 1, 1),
    ];
    for locations in [&repeated[..], &outside[..], too_few, &bad_sample[..]] {
        let order = custom(rate, 1, locations);
        assert!(matches!(
            check_coarse_orders(Order::CUSTOM, &[order], &IMAGE),
            Err(ShadingRateError::Invalid(_))
        ));
    }
    let fine = custom(Entry::TYPE_1_INVOCATION_PER_PIXEL, 1, &TWO_BY_TWO[..1]);
    let odd_samples = custom(rate, 3, &TWO_BY_TWO);
    let twice = [order, order];
    for orders in [&[fine][..], &[odd_samples][..], &twice[..]] {
        assert!(matches!(
            check_coarse_orders(Order::CUSTOM, orders, &IMAGE),
            Err(ShadingRateError::Invalid(_))
        ));
    }
    let few_samples = ImageRateSupport {
        max_coarse_samples: 2,
        ..IMAGE
    };
    assert!(check_coarse_orders(Order::CUSTOM, &[order], &few_samples).is_err());
}

fn enum_rate(rate: Rate) -> EnumShadingRate {
    EnumShadingRate::new(rate)
}

#[test]
fn enum_rates_need_their_features() {
    assert_eq!(
        check_enum_rate(
            &enum_rate(Rate::TYPE_1_INVOCATION_PER_2X2_PIXELS),
            &ENUMS,
            &KHR
        ),
        Ok(())
    );
    let off = EnumRateSupport {
        enums: false,
        ..ENUMS
    };
    assert_eq!(
        check_enum_rate(&enum_rate(Rate::TYPE_1_INVOCATION_PER_PIXEL), &off, &KHR),
        Err(ShadingRateError::NotEnabled("fragmentShadingRateEnums"))
    );
    let plain = EnumRateSupport {
        supersample: false,
        no_invocations: false,
        ..ENUMS
    };
    assert_eq!(
        check_enum_rate(&enum_rate(Rate::TYPE_4_INVOCATIONS_PER_PIXEL), &plain, &KHR),
        Err(ShadingRateError::NotEnabled(
            "supersampleFragmentShadingRates"
        ))
    );
    assert_eq!(
        check_enum_rate(&enum_rate(Rate::NO_INVOCATIONS), &plain, &KHR),
        Err(ShadingRateError::NotEnabled(
            "noInvocationFragmentShadingRates"
        ))
    );
}

#[test]
fn every_enum_rate_but_one_per_pixel_needs_pipeline_rates() {
    let no_pipeline = ShadingRateSupport {
        pipeline: false,
        ..KHR
    };
    let one = enum_rate(Rate::TYPE_1_INVOCATION_PER_PIXEL);
    assert_eq!(check_enum_rate(&one, &ENUMS, &no_pipeline), Ok(()));
    for rate in [
        Rate::TYPE_1_INVOCATION_PER_2X2_PIXELS,
        Rate::TYPE_4_INVOCATIONS_PER_PIXEL,
        Rate::NO_INVOCATIONS,
    ] {
        assert_eq!(
            check_enum_rate(&enum_rate(rate), &ENUMS, &no_pipeline),
            Err(ShadingRateError::NotEnabled("pipelineFragmentShadingRate")),
            "{rate:?}"
        );
    }
}

#[test]
fn enum_rates_stay_within_the_invocation_limit_and_known_values() {
    assert_eq!(
        check_enum_rate(&enum_rate(Rate::TYPE_8_INVOCATIONS_PER_PIXEL), &ENUMS, &KHR),
        Ok(())
    );
    assert!(matches!(
        check_enum_rate(
            &enum_rate(Rate::TYPE_16_INVOCATIONS_PER_PIXEL),
            &ENUMS,
            &KHR
        ),
        Err(ShadingRateError::Unsupported(_))
    ));
    for unknown in [2, 3, 7, 16] {
        assert!(matches!(
            check_enum_rate(&enum_rate(Rate::from_raw(unknown)), &ENUMS, &KHR),
            Err(ShadingRateError::Invalid(_))
        ));
    }
    let replace = EnumShadingRate {
        combiner_ops: [Op::KEEP, Op::REPLACE],
        ..enum_rate(Rate::TYPE_1_INVOCATION_PER_PIXEL)
    };
    let no_attachment = ShadingRateSupport {
        attachment: false,
        ..KHR
    };
    assert_eq!(
        check_enum_rate(&replace, &ENUMS, &no_attachment),
        Err(ShadingRateError::NotEnabled(
            "attachmentFragmentShadingRate"
        ))
    );
}

#[test]
fn an_enabled_image_has_a_palette_per_viewport_unless_they_are_dynamic() {
    let entries = [Entry::TYPE_1_INVOCATION_PER_PIXEL];
    let one = ShadingRateImageState {
        palettes: &[&entries],
        ..ShadingRateImageState::enabled()
    };
    assert_eq!(check_image_state(&one, 1, &[], &IMAGE), Ok(()));
    assert!(matches!(
        check_image_state(&one, 2, &[], &IMAGE),
        Err(ShadingRateError::Invalid(_))
    ));
    let none = ShadingRateImageState::enabled();
    let dynamic = [vk::DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV];
    assert_eq!(check_image_state(&none, 2, &dynamic, &IMAGE), Ok(()));
    let off = ImageRateSupport {
        shading_rate_image: false,
        ..IMAGE
    };
    assert_eq!(
        check_image_state(&none, 1, &dynamic, &off),
        Err(ShadingRateError::NotEnabled("shadingRateImage"))
    );
    let custom_without_type = ShadingRateImageState {
        custom_orders: &[CustomSampleOrder {
            shading_rate: Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS,
            sample_count: 1,
            locations: &TWO_BY_TWO,
        }],
        ..one
    };
    assert!(check_image_state(&custom_without_type, 1, &[], &IMAGE).is_err());
    let order_dynamic = [vk::DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV];
    assert_eq!(
        check_image_state(&custom_without_type, 1, &order_dynamic, &IMAGE),
        Ok(())
    );
}

#[test]
fn a_disabled_image_has_a_palette_per_viewport_or_none() {
    let entries = [Entry::TYPE_1_INVOCATION_PER_PIXEL];
    let disabled = |palettes| ShadingRateImageState {
        enable: false,
        palettes,
        ..ShadingRateImageState::enabled()
    };
    let two: &[&[Entry]] = &[&entries, &entries];
    let mismatch = Err(ShadingRateError::Invalid(
        "a shading rate image has a palette per viewport, or none while disabled",
    ));
    for (palettes, viewports, expected) in [
        (&two[..0], 1, Ok(())),
        (&two[..1], 1, Ok(())),
        (two, 2, Ok(())),
        (two, 1, mismatch),
        (&two[..1], 2, mismatch),
    ] {
        let checked = check_image_state(&disabled(palettes), viewports, &[], &IMAGE);
        assert_eq!(checked, expected, "{palettes:?} for {viewports}");
    }
}
