//! Tests for the image flags that come from extensions.

use ash::vk::{self, ImageCreateFlags as F, ImageType, SampleCountFlags as Samples};

use super::flag_rules::{check_enabled, check_extension_flags};
use super::{ImageDesc, ImageError};

const OFF: Result<(), ImageError> = Err(ImageError::Invalid(
    "the device isn't opened for one of the image's flags",
));

fn image(flags: F) -> ImageDesc<'static> {
    ImageDesc {
        flags,
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 1,
        },
        ..ImageDesc::new(
            "image",
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED,
        )
    }
}

#[test]
fn extension_flags_need_what_adds_them() {
    let cases = [
        (F::CORNER_SAMPLED_NV, "cornerSampledImage"),
        (
            F::SAMPLE_LOCATIONS_COMPATIBLE_DEPTH_EXT,
            "VK_EXT_sample_locations",
        ),
        (F::SUBSAMPLED_EXT, "VK_EXT_fragment_density_map"),
        (
            F::FRAGMENT_DENSITY_MAP_OFFSET_QCOM,
            "fragmentDensityMapOffset",
        ),
        (
            F::DESCRIPTOR_BUFFER_CAPTURE_REPLAY_EXT,
            "descriptorBufferCaptureReplay",
        ),
        (F::TYPE_2D_VIEW_COMPATIBLE_EXT, "VK_EXT_image_2d_view_of_3d"),
        (
            F::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT,
            "multisampledRenderToSingleSampled",
        ),
        (F::VIDEO_PROFILE_INDEPENDENT_KHR, "videoMaintenance1"),
    ];
    for (flag, needed) in cases {
        let flags = flag | F::MUTABLE_FORMAT;
        assert_eq!(check_enabled(flags, |_| false), OFF, "{flag:?}");
        let with_others = check_enabled(flags, |asked| asked.name() != needed);
        assert_eq!(with_others, OFF, "{flag:?}");
        let with_it = check_enabled(flags, |asked| asked.name() == needed);
        assert_eq!(with_it, Ok(()), "{flag:?}");
    }
}

#[test]
fn flags_no_device_here_takes_are_refused() {
    let core = F::MUTABLE_FORMAT | F::CUBE_COMPATIBLE | F::SPARSE_BINDING | F::ALIAS;
    assert_eq!(check_enabled(core, |_| false), Ok(()));
    for flag in [F::SPLIT_INSTANCE_BIND_REGIONS, F::from_raw(1 << 30)] {
        assert_eq!(check_enabled(core | flag, |_| true), OFF, "{flag:?}");
    }
}

#[test]
fn images_independent_of_video_profiles_hold_no_lone_reference_pictures() {
    use vk::ImageUsageFlags as U;
    let independent = |usage| ImageDesc {
        usage,
        ..image(F::VIDEO_PROFILE_INDEPENDENT_KHR)
    };
    let decoded = U::VIDEO_DECODE_DST_KHR;
    for usage in [
        decoded,
        decoded | U::VIDEO_DECODE_DPB_KHR,
        decoded | U::VIDEO_ENCODE_SRC_KHR,
    ] {
        let checked = check_extension_flags(&independent(usage));
        assert_eq!(checked, Ok(()), "{usage:?}");
    }
    let refused = Err(ImageError::Invalid(
        "an image independent of video profiles holds reference pictures only \
         for decoding, which also outputs to it",
    ));
    for usage in [
        U::VIDEO_DECODE_DPB_KHR,
        U::VIDEO_ENCODE_DPB_KHR,
        decoded | U::VIDEO_ENCODE_DPB_KHR,
    ] {
        let checked = check_extension_flags(&independent(usage));
        assert_eq!(checked, refused, "{usage:?}");
    }
}

#[test]
fn extension_flags_fit_the_image() {
    let volume = |flags| ImageDesc {
        image_type: ImageType::TYPE_3D,
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 4,
        },
        ..image(flags)
    };
    let depth = |flags| ImageDesc {
        format: vk::Format::D32_SFLOAT,
        ..image(flags)
    };
    let (slices, corners) = (F::TYPE_2D_VIEW_COMPATIBLE_EXT, F::CORNER_SAMPLED_NV);
    let locations = F::SAMPLE_LOCATIONS_COMPATIBLE_DEPTH_EXT;
    let single = F::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT;
    let subsampled = F::SUBSAMPLED_EXT;
    for desc in [
        image(F::empty()),
        volume(slices),
        volume(corners),
        image(corners),
        depth(locations),
        image(single),
        image(subsampled),
    ] {
        assert_eq!(check_extension_flags(&desc), Ok(()), "{desc:?}");
    }

    let sliced = "a 2D view compatible image is 3D and not sparse";
    let cornered = "a corner sampled image is 2D or 3D and wider than a texel each way, \
                    without cube views or depth";
    let located = "only depth images are compatible with sample locations";
    let resolved = "an image for multisampled rendering to one sample has one sample";
    let mapped = "a subsampled image is 2D with one mip level, without cube views";
    #[rustfmt::skip]
    let refusals = [
        (image(slices), sliced),
        (volume(slices | F::SPARSE_BINDING), sliced),
        (ImageDesc { image_type: ImageType::TYPE_1D, ..image(corners) }, cornered),
        (image(corners | F::CUBE_COMPATIBLE), cornered),
        (depth(corners), cornered),
        (ImageDesc { extent: vk::Extent3D { width: 4, height: 1, depth: 1 }, ..image(corners) }, cornered),
        (ImageDesc { extent: vk::Extent3D { width: 4, height: 4, depth: 1 }, ..volume(corners) }, cornered),
        (image(locations), located),
        (ImageDesc { samples: Samples::TYPE_4, ..image(single) }, resolved),
        (volume(subsampled), mapped),
        (image(subsampled | F::CUBE_COMPATIBLE), mapped),
        (ImageDesc { mip_levels: 2, ..image(subsampled) }, mapped),
    ];
    for (desc, reason) in refusals {
        let refused = Err(ImageError::Invalid(reason));
        assert_eq!(check_extension_flags(&desc), refused, "{desc:?}");
    }
}
