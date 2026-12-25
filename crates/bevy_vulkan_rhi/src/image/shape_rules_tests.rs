//! Tests for the rules an image's description meets by itself.

use ash::vk;

use super::shape_rules::check_shape;
use super::{ImageDesc, ImageError};

const CUBE: vk::ImageCreateFlags = vk::ImageCreateFlags::CUBE_COMPATIBLE;

fn image(width: u32, height: u32) -> ImageDesc<'static> {
    ImageDesc {
        extent: vk::Extent3D {
            width,
            height,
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
fn images_that_agree_with_themselves_pass() {
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 16,
        },
        mip_levels: 5,
        ..image(4, 4)
    };
    let cube = ImageDesc {
        array_layers: 6,
        flags: CUBE,
        ..image(4, 4)
    };
    let multisampled = ImageDesc {
        samples: vk::SampleCountFlags::TYPE_4,
        ..image(4, 4)
    };
    let full_chain = |width, height, mip_levels| ImageDesc {
        mip_levels,
        ..image(width, height)
    };
    let passing = [
        volume,
        cube,
        multisampled,
        full_chain(1, 1, 1),
        full_chain(4, 4, 3),
        full_chain(5, 3, 3),
        full_chain(1, 64, 7),
        full_chain(u32::MAX, 1, 32),
    ];
    for desc in passing {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
}

#[test]
fn images_that_contradict_themselves_are_refused() {
    let empty = "an image is at least one texel each way";
    let none = "an image has at least one mip level and layer";
    let mips = "the image is too small for its mip levels";
    let cube = "a cube image is 2D and square, with at least six layers";
    let samples = "an image has one sample count";
    let (one, four) = (vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_4);
    let base = image(4, 4);
    let flat = vk::Extent3D {
        depth: 0,
        ..base.extent
    };
    #[rustfmt::skip]
    let refusals = [
        (ImageDesc { flags: vk::ImageCreateFlags::DISJOINT, ..base }, "disjoint images aren't supported"),
        (image(0, 4), empty),
        (image(4, 0), empty),
        (ImageDesc { extent: flat, ..base }, empty),
        (ImageDesc { mip_levels: 0, ..base }, none),
        (ImageDesc { array_layers: 0, ..base }, none),
        (ImageDesc { mip_levels: 4, ..base }, mips),
        (ImageDesc { mip_levels: u32::MAX, ..base }, mips),
        (ImageDesc { samples: one | four, ..base }, samples),
        (ImageDesc { samples: vk::SampleCountFlags::empty(), ..base }, samples),
        (ImageDesc { samples: four, mip_levels: 2, ..base }, "a multisampled image has one mip level"),
        (ImageDesc { flags: CUBE, array_layers: 5, ..base }, cube),
        (ImageDesc { flags: CUBE, array_layers: 6, ..image(4, 8) }, cube),
        (ImageDesc { flags: CUBE, array_layers: 6, image_type: vk::ImageType::TYPE_3D, ..base }, cube),
    ];
    assert_refused(&refusals);
}

fn assert_refused(refusals: &[(ImageDesc<'_>, &'static str)]) {
    for (desc, reason) in refusals {
        assert_eq!(
            check_shape(desc),
            Err(ImageError::Invalid(reason)),
            "{desc:?}"
        );
    }
}

#[test]
fn flags_fit_the_type_the_format_and_each_other() {
    use vk::ImageCreateFlags as F;
    let (layered, blocks) = (F::TYPE_2D_ARRAY_COMPATIBLE, F::BLOCK_TEXEL_VIEW_COMPATIBLE);
    let base = image(4, 4);
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        ..base
    };
    let compressed = |format| ImageDesc {
        format,
        flags: blocks | F::MUTABLE_FORMAT,
        ..base
    };
    let bc7 = compressed(vk::Format::BC7_SRGB_BLOCK);
    #[rustfmt::skip]
    let passing = [
        ImageDesc { flags: layered, ..volume },
        ImageDesc { flags: F::SPARSE_BINDING, ..volume },
        ImageDesc { flags: F::PROTECTED, ..base },
        bc7,
        compressed(vk::Format::ASTC_12X12_SFLOAT_BLOCK),
        compressed(vk::Format::PVRTC1_2BPP_UNORM_BLOCK_IMG),
    ];
    for desc in passing {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
    let layers = "a 2D array compatible image is 3D and not sparse";
    let views = "a block texel view compatible image is mutable, of a compressed format";
    #[rustfmt::skip]
    let refusals = [
        (ImageDesc { flags: layered, ..base }, layers),
        (ImageDesc { flags: layered | F::SPARSE_BINDING, ..volume }, layers),
        (ImageDesc { flags: blocks, ..bc7 }, views),
        (compressed(base.format), views),
        (ImageDesc { flags: F::PROTECTED | F::SPARSE_BINDING, ..base }, "a protected image isn't sparse"),
    ];
    assert_refused(&refusals);
}

#[test]
fn only_mutable_images_list_several_view_formats() {
    let formats = [vk::Format::R8G8B8A8_UNORM, vk::Format::R8G8B8A8_SRGB];
    let listing = |view_formats, flags| ImageDesc {
        view_formats,
        flags,
        ..image(4, 4)
    };
    let fixed = vk::ImageCreateFlags::empty();
    let mutable = vk::ImageCreateFlags::MUTABLE_FORMAT;
    for desc in [
        listing(&[], fixed),
        listing(&formats[..1], fixed),
        listing(&formats, mutable),
    ] {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
    assert_refused(&[(
        listing(&formats, fixed),
        "an image that isn't mutable lists at most one view format",
    )]);
}

#[test]
fn view_formats_are_defined() {
    let undefined = "an image's view formats are defined ones";
    for view_formats in [
        &[vk::Format::UNDEFINED][..],
        &[vk::Format::R8G8B8A8_UNORM, vk::Format::UNDEFINED],
    ] {
        let desc = ImageDesc {
            view_formats,
            flags: vk::ImageCreateFlags::MUTABLE_FORMAT,
            ..image(4, 4)
        };
        assert_refused(&[(desc, undefined)]);
    }
}

#[test]
fn sizes_are_even_where_chroma_is_downsampled() {
    let sized = |format, width, height| ImageDesc {
        format,
        ..image(width, height)
    };
    let (nv12, nv16, full) = (
        vk::Format::G8_B8R8_2PLANE_420_UNORM,
        vk::Format::G8_B8R8_2PLANE_422_UNORM,
        vk::Format::G8_B8R8_2PLANE_444_UNORM,
    );
    let packed = vk::Format::G8B8G8R8_422_UNORM;
    for desc in [
        sized(nv12, 6, 2),
        sized(nv16, 6, 3),
        sized(packed, 6, 3),
        sized(full, 5, 3),
    ] {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
    let uneven = "4:2:0 images have an even width and height, and 4:2:2 ones an even width";
    assert_refused(&[
        (sized(nv12, 5, 2), uneven),
        (sized(nv12, 6, 3), uneven),
        (sized(nv16, 5, 2), uneven),
        (sized(packed, 5, 2), uneven),
    ]);
}

#[test]
fn listed_view_formats_are_compatible_with_the_images() {
    use vk::{Format, ImageCreateFlags as F};
    let listing = |format, view_formats, flags| ImageDesc {
        format,
        view_formats,
        flags: flags | F::MUTABLE_FORMAT,
        ..image(4, 4)
    };
    let (none, blocks) = (F::empty(), F::BLOCK_TEXEL_VIEW_COMPATIBLE);
    let (rgba8, bc7) = (Format::R8G8B8A8_UNORM, Format::BC7_UNORM_BLOCK);
    let nv12 = Format::G8_B8R8_2PLANE_420_UNORM;
    let (same_bits, texels) = ([rgba8, Format::R32_UINT], [bc7, Format::R32G32B32A32_UINT]);
    let of_planes = [nv12, Format::R8_UNORM, Format::R8G8_UNORM];
    for desc in [
        listing(rgba8, &same_bits, none),
        listing(bc7, &texels, blocks),
        listing(nv12, &of_planes, none),
    ] {
        assert_eq!(check_shape(&desc), Ok(()), "{desc:?}");
    }
    let refusal = "an image's view formats are compatible with its own";
    assert_refused(&[
        (listing(rgba8, &[Format::R8_UNORM], none), refusal),
        (listing(bc7, &texels, none), refusal),
        (listing(bc7, &[Format::R32_UINT], blocks), refusal),
        (listing(nv12, &same_bits[..1], none), refusal),
        (
            ImageDesc {
                flags: none,
                ..listing(rgba8, &[Format::R8_UNORM], none)
            },
            refusal,
        ),
    ]);
}
