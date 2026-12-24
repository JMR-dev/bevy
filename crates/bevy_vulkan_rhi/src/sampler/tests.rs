//! Device tests for the sampler cache and YCbCr conversions.

use alloc::sync::Arc;

use ash::vk;

use super::{
    BorderColor, SamplerCache, SamplerDesc, SamplerError, YcbcrConversion, YcbcrConversionDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::format_features;
use crate::image::{Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, test_device, test_device_offering, test_device_with};

const YCBCR_FORMAT: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
const NO_CUBIC: SamplerError =
    SamplerError::Invalid("cubic filters need VK_EXT_filter_cubic or VK_IMG_filter_cubic");

fn clamped() -> SamplerDesc {
    SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        ..SamplerDesc::linear()
    }
}

fn mirrored() -> SamplerDesc {
    SamplerDesc {
        address_modes: [vk::SamplerAddressMode::MIRROR_CLAMP_TO_EDGE; 3],
        ..SamplerDesc::linear()
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn caches_samplers_by_description() {
    let Some(test) = test_device("caches_samplers_by_description") else {
        return;
    };
    let cache = SamplerCache::new(&test.device);
    let first = cache.get(&SamplerDesc::linear()).unwrap();
    let again = cache.get(&SamplerDesc::linear()).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    let other = cache.get(&clamped()).unwrap();
    assert!(!Arc::ptr_eq(&first, &other));
    assert_eq!(cache.len(), 2);

    let invalid = SamplerDesc {
        min_lod: 2.0,
        max_lod: 1.0,
        ..SamplerDesc::linear()
    };
    assert!(matches!(
        cache.get(&invalid),
        Err(VulkanError::Sampler(SamplerError::Invalid(_)))
    ));
    let minmax = SamplerDesc {
        reduction: Some(vk::SamplerReductionMode::MAX),
        ..SamplerDesc::linear()
    };
    assert_eq!(
        cache.get(&minmax).err().map(|error| error.to_string()),
        Some(SamplerError::FeatureNotEnabled("samplerFilterMinmax").to_string())
    );
    let mirrored = cache.get(&mirrored());
    assert!(
        matches!(
            mirrored,
            Err(VulkanError::Sampler(SamplerError::FeatureNotEnabled(
                "samplerMirrorClampToEdge"
            )))
        ),
        "{mirrored:?}"
    );
    let custom = cache.get(&SamplerDesc {
        border: BorderColor::Standard(vk::BorderColor::FLOAT_CUSTOM_EXT),
        ..SamplerDesc::linear()
    });
    assert!(
        matches!(custom, Err(VulkanError::Sampler(SamplerError::Invalid(_)))),
        "{custom:?}"
    );
    let conversion = YcbcrConversion::new(
        &test.device,
        &YcbcrConversionDesc::new("nv12", YCBCR_FORMAT),
    );
    assert!(matches!(
        conversion,
        Err(VulkanError::Sampler(SamplerError::FeatureNotEnabled(
            "samplerYcbcrConversion"
        )))
    ));
    drop((first, again, other, cache));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn evicts_unused_samplers_at_its_cap() {
    let Some(test) = test_device("evicts_unused_samplers_at_its_cap") else {
        return;
    };
    let cache = SamplerCache::with_capacity(&test.device, 2);
    let kept = cache.get(&SamplerDesc::linear()).unwrap();
    drop(cache.get(&SamplerDesc::default()).unwrap());
    let third = cache.get(&clamped()).unwrap();
    assert_eq!(cache.len(), 2);
    assert!(Arc::ptr_eq(
        &kept,
        &cache.get(&SamplerDesc::linear()).unwrap()
    ));
    let full = cache.get(&SamplerDesc::default());
    assert!(matches!(
        full,
        Err(VulkanError::Sampler(SamplerError::LimitReached(2)))
    ));
    drop((kept, third, cache));
    test.finish();
}

fn cubic() -> SamplerDesc {
    SamplerDesc {
        mag_filter: vk::Filter::CUBIC_EXT,
        ..SamplerDesc::linear()
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn cubic_filters_need_their_extension() {
    let Some(test) = test_device("cubic_filters_need_their_extension") else {
        return;
    };
    assert_refused(SamplerCache::new(&test.device).get(&cubic()), NO_CUBIC);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn makes_cubic_samplers_with_their_extension() {
    let request = DeviceRequest {
        extensions: vec![ash::ext::filter_cubic::NAME],
        ..DeviceRequest::default()
    };
    let test_name = "makes_cubic_samplers_with_their_extension";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    drop(SamplerCache::new(&test.device).get(&cubic()).unwrap());
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn caches_share_the_devices_sampler_limit() {
    const TEST: &str = "caches_share_the_devices_sampler_limit";
    /// More samplers than this take too long to make.
    const MOST: u32 = 8192;
    let Some(test) = test_device(TEST) else {
        return;
    };
    let limit = test.device.limits().max_sampler_allocation_count;
    if limit > MOST {
        skip(TEST, &format_args!("the device allows {limit} samplers"));
        return test.finish();
    }
    let nth = |index: u32| SamplerDesc {
        max_lod: index as f32,
        ..SamplerDesc::linear()
    };
    let first = SamplerCache::new(&test.device);
    let second = SamplerCache::new(&test.device);
    let held: Vec<_> = (0..limit - 1)
        .map(|index| first.get(&nth(index)).unwrap())
        .collect();
    drop(first);
    let last = second.get(&nth(0)).unwrap();
    assert_refused(second.get(&nth(1)), SamplerError::LimitReached(limit));
    drop(held);
    drop(second.get(&nth(1)).unwrap());
    drop((last, second));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn makes_samplers_that_need_features() {
    const TEST: &str = "makes_samplers_that_need_features";
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::custom_border_color::NAME],
        ..DeviceRequest::default()
    };
    request.features.enable_core(|f| f.sampler_anisotropy(true));
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.sampler_filter_minmax(true)
                .sampler_mirror_clamp_to_edge(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceCustomBorderColorFeaturesEXT| {
            f.custom_border_colors(true)
                .custom_border_color_without_format(true)
        });
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let cache = SamplerCache::new(&test.device);
    let border = |border| SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_BORDER; 3],
        border,
        ..SamplerDesc::linear()
    };
    let descs = [
        SamplerDesc {
            max_anisotropy: Some(16.0),
            ..SamplerDesc::linear()
        },
        SamplerDesc {
            reduction: Some(vk::SamplerReductionMode::MIN),
            ..SamplerDesc::linear()
        },
        SamplerDesc {
            compare: Some(vk::CompareOp::LESS_OR_EQUAL),
            ..clamped()
        },
        mirrored(),
        border(BorderColor::CustomFloat {
            color: [0.25, 0.5, 0.75, 1.0],
            format: vk::Format::R8G8B8A8_UNORM,
        }),
        border(BorderColor::CustomInt {
            color: [1, 2, 3, 4],
            format: vk::Format::UNDEFINED,
        }),
    ];
    let samplers: Vec<_> = descs
        .iter()
        .map(|desc| {
            cache
                .get(desc)
                .unwrap_or_else(|error| panic!("{desc:?}: {error}"))
        })
        .collect();
    assert_eq!(cache.len(), descs.len());
    drop((samplers, cache));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn makes_only_conversions_the_format_allows() {
    use vk::FormatFeatureFlags2 as Features;
    const TEST: &str = "makes_only_conversions_the_format_allows";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.sampler_ycbcr_conversion(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let float = YcbcrConversionDesc::new("float", vk::Format::R32G32B32A32_SFLOAT);
    let refused = YcbcrConversion::new(&test.device, &float);
    assert!(
        matches!(refused, Err(VulkanError::Sampler(SamplerError::Invalid(_)))),
        "{refused:?}"
    );

    let cubic = YcbcrConversionDesc {
        chroma_filter: vk::Filter::CUBIC_EXT,
        ..YcbcrConversionDesc::new("cubic", YCBCR_FORMAT)
    };
    assert_refused(YcbcrConversion::new(&test.device, &cubic), NO_CUBIC);

    let offered = format_features(&test.device, YCBCR_FORMAT);
    let features = offered.linear | offered.optimal;
    let locations = [
        (
            vk::ChromaLocation::MIDPOINT,
            Features::MIDPOINT_CHROMA_SAMPLES,
        ),
        (
            vk::ChromaLocation::COSITED_EVEN,
            Features::COSITED_CHROMA_SAMPLES,
        ),
    ];
    let filters = [
        (vk::Filter::NEAREST, Features::empty()),
        (
            vk::Filter::LINEAR,
            Features::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER,
        ),
    ];
    for (location, needs_location) in locations {
        for (chroma_filter, needs_filter) in filters {
            let desc = YcbcrConversionDesc {
                x_chroma_offset: location,
                y_chroma_offset: location,
                chroma_filter,
                ..YcbcrConversionDesc::new("nv12", YCBCR_FORMAT)
            };
            let allowed = features.contains(needs_location | needs_filter);
            let made = YcbcrConversion::new(&test.device, &desc);
            let as_expected = match &made {
                Ok(_) => allowed,
                Err(VulkanError::Sampler(SamplerError::Invalid(_))) => !allowed,
                Err(_) => false,
            };
            assert!(as_expected, "{location:?} {chroma_filter:?}: {made:?}");
        }
    }
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn samples_through_a_ycbcr_conversion() {
    const TEST: &str = "samples_through_a_ycbcr_conversion";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.sampler_ycbcr_conversion(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let needed =
        vk::FormatFeatureFlags2::SAMPLED_IMAGE | vk::FormatFeatureFlags2::MIDPOINT_CHROMA_SAMPLES;
    if !format_features(&test.device, YCBCR_FORMAT)
        .optimal
        .contains(needed)
    {
        skip(
            TEST,
            &format_args!("{YCBCR_FORMAT:?} can't be sampled with midpoint chroma"),
        );
        return test.finish();
    }
    let conversion = YcbcrConversion::new(
        &test.device,
        &YcbcrConversionDesc::new("nv12", YCBCR_FORMAT),
    )
    .unwrap();
    let cache = SamplerCache::new(&test.device);
    let sampler = cache.get_ycbcr(&clamped(), &conversion).unwrap();
    assert!(!Arc::ptr_eq(&sampler, &cache.get(&clamped()).unwrap()));
    let repeating = cache.get_ycbcr(&SamplerDesc::linear(), &conversion);
    assert!(matches!(
        repeating,
        Err(VulkanError::Sampler(SamplerError::Invalid(_)))
    ));

    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let image = Image::new(
        &allocator,
        &ImageDesc::new("nv12", YCBCR_FORMAT, vk::ImageUsageFlags::SAMPLED),
    )
    .unwrap();
    let desc = ImageViewDesc {
        ycbcr: Some(&conversion),
        ..ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D)
    };
    let view = ImageView::new(&image, &desc).unwrap();
    let unconverted = ImageViewDesc {
        ycbcr: None,
        ..desc
    };
    let mut swizzled = desc;
    swizzled.components.r = vk::ComponentSwizzle::B;
    for (desc, reason) in [
        (
            unconverted,
            "sampled views in a YCbCr format need a conversion",
        ),
        (
            swizzled,
            "a view with a YCbCr conversion can't have a swizzle",
        ),
    ] {
        let refused = ImageView::new(&image, &desc);
        assert!(
            matches!(
                &refused,
                Err(VulkanError::Image(ImageError::Invalid(why))) if *why == reason
            ),
            "{reason}: {refused:?}"
        );
    }
    drop((view, image, allocator, sampler, cache, conversion));
    test.finish();
}
