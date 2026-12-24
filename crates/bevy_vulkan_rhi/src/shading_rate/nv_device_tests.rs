//! Device tests for NVIDIA's shading rates: a shading rate image picking
//! palette entries, coarse sample orders, and enum rates that set sizes or
//! skip fragments.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::CoarseSampleOrderTypeNV as Order;
use ash::vk::FragmentShadingRateNV as Rate;
use ash::vk::ShadingRatePaletteEntryNV as Entry;

use super::device_tests::{center_rate, fill_rates, rate_attachment, rate_pipeline_with};
use super::{
    shading_rate_texel_size, CustomSampleOrder, EnumShadingRate, FragmentShadingRate,
    ShadingRateError, ShadingRateImageState,
};
use crate::commands::{CommandError, CommandPool, CommandRecorder, QueueTimeline};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::triangle_scene::{
    area, pixel, submit_and_wait, viewport, TriangleScene, SIZE,
};
use crate::pipeline::{GraphicsState, Pipeline, PipelineError};
use crate::queue_selection::QueueRole;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const SIZE_FRAGMENT: &[u8] = include_bytes!("../test_shaders/shading_rate_nv.frag.spv");
const RATE_FRAGMENT: &[u8] = include_bytes!("../test_shaders/shading_rate.frag.spv");
/// What the size-writing shader writes for 2 × 2 and 2 × 1 fragments.
const SIZE_TWO_BY_TWO: u8 = 0x22;
const SIZE_TWO_WIDE: u8 = 0x21;
/// What the rate-writing shader writes for 2 × 2 and 1 × 2 fragments.
const RATE_TWO_BY_TWO: u8 = 5;
const RATE_TWO_TALL: u8 = 1;
const NO_FLAGS: vk::PipelineCreateFlags2KHR = vk::PipelineCreateFlags2KHR::empty();
/// Palette index 1 picks the second entry.
const PALETTE: [Entry; 2] = [
    Entry::TYPE_1_INVOCATION_PER_PIXEL,
    Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS,
];
const DYNAMIC_PALETTE: [vk::DynamicState; 1] = [vk::DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV];
const DYNAMIC_ORDER: [vk::DynamicState; 1] = [vk::DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV];
const DYNAMIC_RATE: [vk::DynamicState; 1] = [vk::DynamicState::FRAGMENT_SHADING_RATE_KHR];

/// A device with shading rate images and coarse sample orders, or `None`
/// when the GPU lacks them.
fn image_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nv::shading_rate_image::NAME;
    let features = ["shadingRateImage", "shadingRateCoarseSampleOrder"];
    support_for(test_name, &[extension], &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceShadingRateImageFeaturesNV| {
            f.shading_rate_image(true)
                .shading_rate_coarse_sample_order(true)
        });
    test_device_with(test_name, &request)
}

/// A device with fragment shading rates and every enum rate, or `None`
/// when the GPU lacks one.
fn enum_device(test_name: &'static str) -> Option<TestDevice> {
    let extensions = [
        ash::khr::fragment_shading_rate::NAME,
        ash::nv::fragment_shading_rate_enums::NAME,
    ];
    let features = [
        "pipelineFragmentShadingRate",
        "primitiveFragmentShadingRate",
        "fragmentShadingRateEnums",
        "supersampleFragmentShadingRates",
        "noInvocationFragmentShadingRates",
    ];
    support_for(test_name, &extensions, &features)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable(|f: vk::PhysicalDeviceFragmentShadingRateFeaturesKHR| {
            f.pipeline_fragment_shading_rate(true)
                .primitive_fragment_shading_rate(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceFragmentShadingRateEnumsFeaturesNV| {
            f.fragment_shading_rate_enums(true)
                .supersample_fragment_shading_rates(true)
                .no_invocation_fragment_shading_rates(true)
        });
    test_device_with(test_name, &request)
}

/// Draws the triangle with `pipeline`, reading rates from a shading rate
/// image whose every texel holds palette index 1, after `body` sets state.
fn draw_with_rate_image(
    test: &TestDevice,
    scene: &TriangleScene,
    pipeline: &Arc<Pipeline>,
    body: impl FnOnce(&mut CommandRecorder<'_>),
) {
    let texel = shading_rate_texel_size(&test.device).unwrap();
    let (image, view) = rate_attachment(test, texel);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "shading rate image").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the images are fresh, `fill_rates` orders the clear before
    // rendering reads the rates, and `body` sets every state left.
    unsafe {
        fill_rates(&mut recorder, &image, 1);
        scene.begin(&mut recorder);
        recorder.bind_pipeline(pipeline).unwrap();
        recorder.bind_shading_rate_image(Some(&view)).unwrap();
        recorder.set_viewports(0, &[viewport()]).unwrap();
        recorder.set_scissors(0, &[area()]).unwrap();
        recorder
            .bind_vertex_buffers(0, &[(&scene.vertices, 0)])
            .unwrap();
        body(&mut recorder);
        recorder.draw(3, 1, 0, 0).unwrap();
        scene.end_and_copy(&mut recorder);
    }
    submit_and_wait(&timeline, recorder.finish().unwrap());
    drop((view, image));
}

/// The size-writing pipeline with the shading rate image on and `image`
/// state, adjusted further.
fn image_pipeline(
    test: &TestDevice,
    scene: &TriangleScene,
    image: ShadingRateImageState<'static>,
    adjust: impl FnOnce(&mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    rate_pipeline_with(test, scene, SIZE_FRAGMENT, NO_FLAGS, |state| {
        state.shading_rate_image = Some(image);
        adjust(state);
    })
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_shading_rate_image_picks_palette_entries() {
    let Some(test) = image_device("a_shading_rate_image_picks_palette_entries") else {
        return;
    };
    let fixed = ShadingRateImageState {
        palettes: &[&PALETTE],
        ..ShadingRateImageState::enabled()
    };
    let scene = TriangleScene::new(&test);
    let pipeline = image_pipeline(&test, &scene, fixed, |_| {}).unwrap();
    draw_with_rate_image(&test, &scene, &pipeline, |_| {});
    assert_eq!(center_rate(&scene), SIZE_TWO_BY_TWO);

    let scene = TriangleScene::new(&test);
    let set = ShadingRateImageState::enabled();
    let dynamic = image_pipeline(&test, &scene, set, |state| {
        state.dynamic_states = &DYNAMIC_PALETTE;
    })
    .unwrap();
    draw_with_rate_image(&test, &scene, &dynamic, |recorder| {
        let wide = [
            Entry::TYPE_1_INVOCATION_PER_PIXEL,
            Entry::TYPE_1_INVOCATION_PER_2X1_PIXELS,
        ];
        assert!(recorder
            .set_viewport_shading_rate_palettes(0, &[&[]])
            .is_err());
        recorder
            .set_viewport_shading_rate_palettes(0, &[&wide])
            .unwrap();
    });
    assert_eq!(center_rate(&scene), SIZE_TWO_WIDE);
    drop((pipeline, dynamic, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn palettes_past_the_first_viewport_need_multi_viewport() {
    let Some(test) = image_device("palettes_past_the_first_viewport_need_multi_viewport") else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "palettes").unwrap();
    let mut recorder = pool.begin().unwrap();
    let palette: &[Entry] = &PALETTE;
    let cases: [(u32, &[&[Entry]]); 2] = [(1, &[palette]), (0, &[palette, palette])];
    for (first, palettes) in cases {
        assert!(matches!(
            recorder.set_viewport_shading_rate_palettes(first, palettes),
            Err(VulkanError::Command(CommandError::FeatureNotEnabled(
                "multiViewport"
            )))
        ));
    }
    recorder
        .set_viewport_shading_rate_palettes(0, &[palette])
        .unwrap();
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn disabled_images_refuse_palettes_past_the_viewports() {
    let name = "disabled_images_refuse_palettes_past_the_viewports";
    let Some(test) = image_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let two = ShadingRateImageState {
        enable: false,
        palettes: &[&PALETTE, &PALETTE],
        ..ShadingRateImageState::enabled()
    };
    let made = image_pipeline(&test, &scene, two, |_| {});
    assert!(
        matches!(
            made,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "a shading rate image has a palette per viewport, or none while disabled"
            )))
        ),
        "{made:?}"
    );
    drop((made, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn binding_a_rate_image_needs_its_feature() {
    let name = "binding_a_rate_image_needs_its_feature";
    let extension = ash::nv::shading_rate_image::NAME;
    if support_for(name, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "rate image feature").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: unbinding reads no image.
    let unbound = unsafe { recorder.bind_shading_rate_image(None) };
    assert!(
        matches!(
            unbound,
            Err(VulkanError::Command(CommandError::FeatureNotEnabled(
                "shadingRateImage"
            )))
        ),
        "{unbound:?}"
    );
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

/// Every pixel of a 2 × 2 fragment at one sample each, column by column.
const COLUMNS: [vk::CoarseSampleLocationNV; 4] = [
    vk::CoarseSampleLocationNV {
        pixel_x: 0,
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
        pixel_y: 0,
        sample: 0,
    },
    vk::CoarseSampleLocationNV {
        pixel_x: 1,
        pixel_y: 1,
        sample: 0,
    },
];

const CUSTOM: [CustomSampleOrder<'static>; 1] = [CustomSampleOrder {
    shading_rate: Entry::TYPE_1_INVOCATION_PER_2X2_PIXELS,
    sample_count: 1,
    locations: &COLUMNS,
}];

#[test]
#[ignore = "needs a Vulkan device"]
fn coarse_sample_orders_are_set_custom_or_by_type() {
    let Some(test) = image_device("coarse_sample_orders_are_set_custom_or_by_type") else {
        return;
    };
    let custom = ShadingRateImageState {
        palettes: &[&PALETTE],
        coarse_order: Order::CUSTOM,
        custom_orders: &CUSTOM,
        ..ShadingRateImageState::enabled()
    };
    let scene = TriangleScene::new(&test);
    let pipeline = image_pipeline(&test, &scene, custom, |_| {}).unwrap();
    draw_with_rate_image(&test, &scene, &pipeline, |_| {});
    assert_eq!(center_rate(&scene), SIZE_TWO_BY_TWO);

    let scene = TriangleScene::new(&test);
    let fixed_palette = ShadingRateImageState {
        palettes: &[&PALETTE],
        ..ShadingRateImageState::enabled()
    };
    let dynamic = image_pipeline(&test, &scene, fixed_palette, |state| {
        state.dynamic_states = &DYNAMIC_ORDER;
    })
    .unwrap();
    draw_with_rate_image(&test, &scene, &dynamic, |recorder| {
        let repeated = [CUSTOM[0], CUSTOM[0]];
        assert!(recorder
            .set_coarse_sample_order(Order::CUSTOM, &repeated)
            .is_err());
        recorder
            .set_coarse_sample_order(Order::PIXEL_MAJOR, &[])
            .unwrap();
    });
    assert_eq!(center_rate(&scene), SIZE_TWO_BY_TWO);
    drop((pipeline, dynamic, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_dynamic_sample_order_ignores_the_pipelines() {
    let Some(test) = image_device("a_dynamic_sample_order_ignores_the_pipelines") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let orders_without_custom = ShadingRateImageState {
        palettes: &[&PALETTE],
        custom_orders: &CUSTOM,
        ..ShadingRateImageState::enabled()
    };
    let pipeline = image_pipeline(&test, &scene, orders_without_custom, |state| {
        state.dynamic_states = &DYNAMIC_ORDER;
    })
    .unwrap();
    draw_with_rate_image(&test, &scene, &pipeline, |recorder| {
        recorder
            .set_coarse_sample_order(Order::PIXEL_MAJOR, &[])
            .unwrap();
    });
    assert_eq!(center_rate(&scene), SIZE_TWO_BY_TWO);
    drop((pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn enum_rates_set_sizes_and_skip_fragments() {
    let Some(test) = enum_device("enum_rates_set_sizes_and_skip_fragments") else {
        return;
    };
    let pipeline = |scene: &TriangleScene, adjust: &dyn Fn(&mut GraphicsState<'_>)| {
        rate_pipeline_with(&test, scene, RATE_FRAGMENT, NO_FLAGS, adjust).unwrap()
    };
    let scene = TriangleScene::new(&test);
    let coarse = pipeline(&scene, &|state| {
        state.shading_rate_enum =
            Some(EnumShadingRate::new(Rate::TYPE_1_INVOCATION_PER_2X2_PIXELS));
    });
    scene.draw_with(&test, &coarse, |_| {});
    assert_eq!(center_rate(&scene), RATE_TWO_BY_TWO);

    let scene = TriangleScene::new(&test);
    let set = pipeline(&scene, &|state| state.dynamic_states = &DYNAMIC_RATE);
    scene.draw_with(&test, &set, |recorder| {
        let unknown = EnumShadingRate::new(Rate::from_raw(7));
        assert!(recorder.set_fragment_shading_rate_enum(unknown).is_err());
        let tall = EnumShadingRate::new(Rate::TYPE_1_INVOCATION_PER_1X2_PIXELS);
        recorder.set_fragment_shading_rate_enum(tall).unwrap();
        // SAFETY: refused before recording.
        let unset = unsafe { recorder.draw(3, 1, 0, 0) };
        assert!(matches!(
            unset,
            Err(VulkanError::Command(CommandError::DynamicStateUnset(_)))
        ));
        recorder
            .set_fragment_shading_rate(FragmentShadingRate::default())
            .unwrap();
        recorder.set_fragment_shading_rate_enum(tall).unwrap();
    });
    assert_eq!(center_rate(&scene), RATE_TWO_TALL);

    let scene = TriangleScene::new(&test);
    let skipped = pipeline(&scene, &|state| {
        state.shading_rate_enum = Some(EnumShadingRate::new(Rate::NO_INVOCATIONS));
    });
    scene.draw_with(&test, &skipped, |_| {});
    assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), [0; 4]);
    drop((coarse, set, skipped, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn setting_a_rate_needs_a_shading_rate_feature() {
    let name = "setting_a_rate_needs_a_shading_rate_feature";
    let extensions = [
        ash::khr::fragment_shading_rate::NAME,
        ash::nv::fragment_shading_rate_enums::NAME,
    ];
    if support_for(name, &extensions, &["fragmentShadingRateEnums"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    request
        .features
        .enable(|f: vk::PhysicalDeviceFragmentShadingRateEnumsFeaturesNV| {
            f.fragment_shading_rate_enums(true)
        });
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let mut pool = CommandPool::new(&timeline, "rate features").unwrap();
    let mut recorder = pool.begin().unwrap();
    let one = EnumShadingRate::new(Rate::TYPE_1_INVOCATION_PER_PIXEL);
    let results = [
        recorder.set_fragment_shading_rate(FragmentShadingRate::default()),
        recorder.set_fragment_shading_rate_enum(one),
    ];
    for refused in results {
        assert!(
            matches!(
                refused,
                Err(VulkanError::ShadingRate(ShadingRateError::NotEnabled(
                    "pipelineFragmentShadingRate, primitiveFragmentShadingRate \
                     or attachmentFragmentShadingRate"
                )))
            ),
            "{refused:?}"
        );
    }
    drop(recorder.finish().unwrap());
    drop((pool, timeline));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn nvidia_shading_rates_need_their_extensions() {
    let Some(test) = test_device("nvidia_shading_rates_need_their_extensions") else {
        return;
    };
    assert!(shading_rate_texel_size(&test.device).is_none());
    let scene = TriangleScene::new(&test);
    let with_enum = scene.pipeline(&test, |state| {
        state.shading_rate_enum = Some(EnumShadingRate::new(Rate::TYPE_1_INVOCATION_PER_PIXEL));
    });
    assert!(matches!(
        with_enum,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "fragmentShadingRateEnums"
        )))
    ));
    let with_image = scene.pipeline(&test, |state| {
        state.shading_rate_image = Some(ShadingRateImageState::enabled());
    });
    assert!(matches!(
        with_image,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(
            "shadingRateImage"
        )))
    ));
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    scene.draw_with(&test, &pipeline, |recorder| {
        let needs_extension = |result| {
            matches!(
                result,
                Err(VulkanError::Command(CommandError::NeedsExtension(_)))
            )
        };
        // SAFETY: refused before recording.
        assert!(needs_extension(unsafe {
            recorder.bind_shading_rate_image(None)
        }));
        let rate = EnumShadingRate::new(Rate::TYPE_1_INVOCATION_PER_PIXEL);
        assert!(needs_extension(
            recorder.set_fragment_shading_rate_enum(rate)
        ));
        assert!(needs_extension(
            recorder.set_coarse_sample_order(Order::DEFAULT, &[])
        ));
    });
    drop((pipeline, scene));
    test.finish();
}
