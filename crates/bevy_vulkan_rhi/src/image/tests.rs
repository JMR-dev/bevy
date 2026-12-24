//! Device tests for images, views and format queries.

use alloc::sync::Arc;
use core::time::Duration;

use ash::vk;

use super::{full_range, Image, ImageDesc, ImageError, ImageView, ImageViewDesc};
use crate::barrier::{Access, Contents};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, QueueTimeline};
use crate::device::extension_properties;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::first_supported;
use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_fixture::assert_refused;
use crate::test_support::{
    skip, support_for, test_device, test_device_offering, test_device_with, TestDevice,
};

const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;
const SAMPLED: vk::ImageUsageFlags = vk::ImageUsageFlags::SAMPLED;

fn allocator(test: &TestDevice) -> Arc<MemoryAllocator> {
    let config = AllocatorConfig {
        device_block_size: 4 << 20,
        host_block_size: 4 << 20,
        transient_block_size: 4 << 20,
        dedicated_threshold: 2 << 20,
    };
    MemoryAllocator::new(&test.device, config).expect("allocator")
}

fn view(image: &Arc<Image>, view_type: vk::ImageViewType) -> Result<Arc<ImageView>, VulkanError> {
    ImageView::new(image, &ImageViewDesc::whole(image, view_type))
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn creates_images_and_views_of_every_kind() {
    let Some(test) = test_device("creates_images_and_views_of_every_kind") else {
        return;
    };
    let allocator = allocator(&test);
    let kinds = [
        (
            ImageDesc {
                extent: extent(64, 1, 1),
                image_type: vk::ImageType::TYPE_1D,
                mip_levels: 7,
                ..ImageDesc::new("1d", RGBA8, SAMPLED)
            },
            vk::ImageViewType::TYPE_1D,
        ),
        (
            ImageDesc {
                array_layers: 4,
                mip_levels: 3,
                ..ImageDesc::new("2d array", RGBA8, SAMPLED)
            },
            vk::ImageViewType::TYPE_2D_ARRAY,
        ),
        (
            ImageDesc {
                extent: extent(16, 16, 16),
                image_type: vk::ImageType::TYPE_3D,
                ..ImageDesc::new("3d", RGBA8, SAMPLED)
            },
            vk::ImageViewType::TYPE_3D,
        ),
        (
            ImageDesc {
                array_layers: 6,
                flags: vk::ImageCreateFlags::CUBE_COMPATIBLE,
                ..ImageDesc::new("cube", RGBA8, SAMPLED)
            },
            vk::ImageViewType::CUBE,
        ),
        (
            ImageDesc {
                samples: vk::SampleCountFlags::TYPE_4,
                ..ImageDesc::new("msaa", RGBA8, vk::ImageUsageFlags::COLOR_ATTACHMENT)
            },
            vk::ImageViewType::TYPE_2D,
        ),
    ];
    for (desc, view_type) in kinds {
        let image =
            Image::new(&allocator, &desc).unwrap_or_else(|error| panic!("{}: {error}", desc.name));
        assert!(view(&image, view_type).is_ok(), "{}", desc.name);
    }

    let depth_usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
    let depth = first_supported(
        &test.device,
        &[vk::Format::D32_SFLOAT, vk::Format::D16_UNORM],
        vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT,
    )
    .expect("a depth format");
    let stencil = first_supported(
        &test.device,
        &[
            vk::Format::D24_UNORM_S8_UINT,
            vk::Format::D32_SFLOAT_S8_UINT,
        ],
        vk::FormatFeatureFlags2::DEPTH_STENCIL_ATTACHMENT,
    )
    .expect("a depth/stencil format");
    for format in [depth, stencil] {
        let image = Image::new(&allocator, &ImageDesc::new("depth", format, depth_usage)).unwrap();
        assert!(
            view(&image, vk::ImageViewType::TYPE_2D).is_ok(),
            "{format:?}"
        );
    }

    let storage = Image::new(
        &allocator,
        &ImageDesc::new("storage", RGBA8, SAMPLED | vk::ImageUsageFlags::STORAGE),
    )
    .unwrap();
    let swizzled = ImageViewDesc {
        components: vk::ComponentMapping {
            r: vk::ComponentSwizzle::B,
            b: vk::ComponentSwizzle::R,
            ..Default::default()
        },
        usage: Some(SAMPLED),
        ..ImageViewDesc::whole(&storage, vk::ImageViewType::TYPE_2D)
    };
    assert!(ImageView::new(&storage, &swizzled).is_ok());
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rejects_images_the_device_cannot_make() {
    let Some(test) = test_device("rejects_images_the_device_cannot_make") else {
        return;
    };
    let allocator = allocator(&test);
    let too_many_mips = ImageDesc {
        mip_levels: 40,
        ..ImageDesc::new("mips", RGBA8, SAMPLED)
    };
    let compressed_target = ImageDesc::new(
        "bc1",
        vk::Format::BC1_RGBA_UNORM_BLOCK,
        vk::ImageUsageFlags::COLOR_ATTACHMENT,
    );
    for desc in [too_many_mips, compressed_target] {
        assert!(
            matches!(
                Image::new(&allocator, &desc),
                Err(VulkanError::Image(ImageError::Unsupported { .. }))
            ),
            "{}",
            desc.name
        );
    }
    let small = extent(4, 4, 1);
    let too_small = ImageDesc {
        extent: small,
        mip_levels: 10,
        ..ImageDesc::new("small", RGBA8, SAMPLED)
    };
    let no_layers = ImageDesc {
        array_layers: 0,
        ..ImageDesc::new("no layers", RGBA8, SAMPLED)
    };
    let one_face = ImageDesc {
        flags: vk::ImageCreateFlags::CUBE_COMPATIBLE,
        ..ImageDesc::new("one face", RGBA8, SAMPLED)
    };
    for desc in [too_small, no_layers, one_face] {
        let refused = Image::new(&allocator, &desc);
        assert!(
            matches!(refused, Err(VulkanError::Image(ImageError::Invalid(_)))),
            "{}: {refused:?}",
            desc.name
        );
    }
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rejects_flags_an_image_bound_whole_cant_have() {
    use vk::ImageCreateFlags as F;
    let Some(test) = test_device("rejects_flags_an_image_bound_whole_cant_have") else {
        return;
    };
    let allocator = allocator(&test);
    let flagged = |flags| ImageDesc {
        flags,
        ..ImageDesc::new("flagged", RGBA8, SAMPLED)
    };
    let sparse = "sparse images are made with Image::new_sparse";
    let refusals = [
        (flagged(F::SPARSE_BINDING), sparse),
        (flagged(F::SPARSE_BINDING | F::SPARSE_RESIDENCY), sparse),
        (
            flagged(F::PROTECTED),
            "a protected image needs the protectedMemory feature",
        ),
    ];
    for (desc, reason) in refusals {
        let made = Image::new(&allocator, &desc).map(drop);
        let measured = Image::requirements(&allocator, &desc).map(drop);
        for refused in [made, measured] {
            assert!(
                matches!(
                    &refused,
                    Err(VulkanError::Image(ImageError::Invalid(why))) if *why == reason
                ),
                "{:?}: {refused:?}",
                desc.flags
            );
        }
    }
    let volume = ImageDesc {
        image_type: vk::ImageType::TYPE_3D,
        extent: extent(16, 16, 16),
        ..flagged(F::TYPE_2D_ARRAY_COMPATIBLE)
    };
    drop(Image::new(&allocator, &volume).unwrap());
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rejects_usages_whose_feature_is_off() {
    use vk::ImageUsageFlags as U;
    let Some(test) = test_device("rejects_usages_whose_feature_is_off") else {
        return;
    };
    let allocator = allocator(&test);
    let refusals = [
        (
            U::ATTACHMENT_FEEDBACK_LOOP_EXT | U::COLOR_ATTACHMENT,
            "feedback loop images need the attachmentFeedbackLoopLayout feature",
        ),
        (
            U::HOST_TRANSFER_EXT,
            "host transfer images need the hostImageCopy feature",
        ),
    ];
    for (usage, reason) in refusals {
        let desc = ImageDesc::new("gated", RGBA8, SAMPLED | usage);
        let made = Image::new(&allocator, &desc).map(drop);
        let measured = Image::requirements(&allocator, &desc).map(drop);
        for refused in [made, measured] {
            assert!(
                matches!(
                    &refused,
                    Err(VulkanError::Image(ImageError::Invalid(why))) if *why == reason
                ),
                "{usage:?}: {refused:?}"
            );
        }
    }
    drop(allocator);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn rejects_views_that_dont_fit_their_image() {
    let Some(test) = test_device("rejects_views_that_dont_fit_their_image") else {
        return;
    };
    let allocator = allocator(&test);
    let image = Image::new(&allocator, &ImageDesc::new("image", RGBA8, SAMPLED)).unwrap();
    let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
    let past_the_end = ImageViewDesc {
        range: vk::ImageSubresourceRange {
            base_mip_level: 3,
            base_array_layer: 5,
            ..whole.range
        },
        ..whole
    };
    let wider_format = ImageViewDesc {
        format: vk::Format::R32G32B32A32_SFLOAT,
        ..whole
    };
    let more_usage = ImageViewDesc {
        usage: Some(vk::ImageUsageFlags::STORAGE),
        ..whole
    };
    for desc in [past_the_end, wider_format, more_usage] {
        let refused = ImageView::new(&image, &desc);
        assert!(
            matches!(refused, Err(VulkanError::Image(ImageError::Invalid(_)))),
            "{desc:?}: {refused:?}"
        );
    }
    drop((image, allocator));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn views_mutable_images_only_in_compatible_formats() {
    use vk::{Format, ImageCreateFlags as F};
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.texture_compression_bc(true));
    let name = "views_mutable_images_only_in_compatible_formats";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let allocator = allocator(&test);
    let viewed_as = |desc: &ImageDesc<'_>, format| {
        let image = Image::new(&allocator, desc).unwrap();
        let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
        ImageView::new(&image, &ImageViewDesc { format, ..whole })
    };
    let mutable = ImageDesc {
        flags: F::MUTABLE_FORMAT,
        ..ImageDesc::new("mutable", RGBA8, SAMPLED)
    };
    let listed = ImageDesc {
        view_formats: &[RGBA8, Format::R32_UINT],
        ..mutable
    };
    drop(viewed_as(&mutable, Format::R32_UINT).unwrap());
    drop(viewed_as(&listed, Format::R32_UINT).unwrap());
    let refused = viewed_as(&mutable, Format::R32G32B32A32_SFLOAT);
    let refusal = "the image can't be viewed in this format";
    assert!(
        matches!(refused, Err(VulkanError::Image(ImageError::Invalid(said))) if said == refusal),
        "{refused:?}"
    );
    let blocks = ImageDesc {
        format: Format::BC7_UNORM_BLOCK,
        flags: F::MUTABLE_FORMAT | F::BLOCK_TEXEL_VIEW_COMPATIBLE,
        ..mutable
    };
    drop(viewed_as(&blocks, Format::R32G32B32A32_UINT).unwrap());
    let nv12 = Format::G8_B8R8_2PLANE_420_UNORM;
    let planar = ImageDesc {
        format: nv12,
        view_formats: &[nv12, Format::R8_UNORM, Format::R8G8_UNORM],
        ..mutable
    };
    drop(Image::new(&allocator, &planar).unwrap());
    drop(allocator);
    test.finish();
}

/// A view of `test`'s cube image of 12 layers as a cube array.
fn cube_array(test: &TestDevice) -> Result<Arc<ImageView>, VulkanError> {
    let desc = ImageDesc {
        array_layers: 12,
        flags: vk::ImageCreateFlags::CUBE_COMPATIBLE,
        ..ImageDesc::new("cubes", RGBA8, SAMPLED)
    };
    let image = Image::new(&allocator(test), &desc).unwrap();
    view(&image, vk::ImageViewType::CUBE_ARRAY)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn views_cube_arrays_only_with_the_feature() {
    const TEST: &str = "views_cube_arrays_only_with_the_feature";
    let mut request = DeviceRequest::default();
    let Some(without) = test_device_offering(TEST, &request) else {
        return;
    };
    let refused = cube_array(&without);
    assert!(
        matches!(
            refused,
            Err(VulkanError::Image(ImageError::Invalid(
                "cube array views need the imageCubeArray feature"
            )))
        ),
        "{refused:?}"
    );
    drop(refused);
    without.finish();
    request.features.enable_core(|f| f.image_cube_array(true));
    let Some(with) = test_device_offering(TEST, &request) else {
        return;
    };
    drop(cube_array(&with).unwrap());
    with.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn plain_views_of_rgba10x6_need_its_feature() {
    let name = "plain_views_of_rgba10x6_need_its_feature";
    let Some(test) = test_device(name) else {
        return;
    };
    let format = vk::Format::R10X6G10X6B10X6A10X6_UNORM_4PACK16;
    let sampled = vk::FormatFeatureFlags2::SAMPLED_IMAGE;
    if first_supported(&test.device, &[format], sampled).is_none() {
        skip(name, &"RGBA10X6 can't be sampled");
        return test.finish();
    }
    let desc = ImageDesc::new("packed", format, SAMPLED);
    let image = Image::new(&allocator(&test), &desc).unwrap();
    let refusal = ImageError::Invalid("sampled views in a YCbCr format need a conversion");
    assert_refused(view(&image, vk::ImageViewType::TYPE_2D), refusal);
    drop(image);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn clears_an_image_and_reads_it_back() {
    let Some(test) = test_device("clears_an_image_and_reads_it_back") else {
        return;
    };
    let allocator = allocator(&test);
    let timeline = QueueTimeline::new(&test.device, QueueRole::Graphics).unwrap();
    let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
    let image = Image::new(
        &allocator,
        &ImageDesc {
            extent: extent(4, 4, 1),
            ..ImageDesc::new("target", RGBA8, usage)
        },
    )
    .unwrap();
    let target = view(&image, vk::ImageViewType::TYPE_2D).unwrap();
    let readback = Buffer::new(
        &allocator,
        &BufferDesc {
            name: "readback",
            size: 64,
            usage: vk::BufferUsageFlags::TRANSFER_DST,
            memory: MemoryUsage::Readback,
            lifetime: Lifetime::General,
            priority: None,
        },
    )
    .unwrap();

    let mut pool = CommandPool::new(&timeline, "clear").unwrap();
    let mut recorder = pool.begin().unwrap();
    let attachment = [vk::RenderingAttachmentInfo::default()
        .image_view(target.raw())
        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [1.0, 0.0, 0.0, 1.0],
            },
        })];
    let info = vk::RenderingInfo::default()
        .render_area(vk::Rect2D::default().extent(vk::Extent2D {
            width: 4,
            height: 4,
        }))
        .layer_count(1)
        .color_attachments(&attachment);
    let range = full_range(&image);
    let region = vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(extent(4, 4, 1));
    // SAFETY: the barriers move the image through each layout in order, and
    // the view is retained for the rendering below.
    unsafe {
        recorder
            .image_barrier_on(
                &image,
                range,
                &[],
                &[Access::ColorAttachmentWrite],
                Contents::Discard,
            )
            .unwrap();
        recorder.retain(target.clone());
        recorder.begin_rendering(&info).unwrap();
        recorder.end_rendering();
        recorder
            .image_barrier_on(
                &image,
                range,
                &[Access::ColorAttachmentWrite],
                &[Access::TransferRead],
                Contents::Keep,
            )
            .unwrap();
        recorder
            .copy_image_to_buffer(
                &image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                &readback,
                &[region],
            )
            .unwrap();
        recorder
            .buffer_barrier(&readback, &[Access::TransferWrite], &[Access::HostRead])
            .unwrap();
    }
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores; the list is synchronized above.
    let submission = unsafe { timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(timeline.wait(submission, Duration::from_secs(10)).unwrap());
    let mut pixels = [0_u8; 64];
    readback.map().unwrap().read(0, &mut pixels).unwrap();
    assert!(
        pixels.chunks(4).all(|pixel| pixel == [255, 0, 0, 255]),
        "{pixels:?}"
    );
    drop((readback, target, image, pool, timeline, allocator));
    test.finish();
}

fn extent(width: u32, height: u32, depth: u32) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn views_layers_of_blocks_as_texels_where_the_device_can() {
    const TEST: &str = "views_layers_of_blocks_as_texels_where_the_device_can";
    let extension = ash::khr::maintenance6::NAME;
    if support_for(TEST, &[extension], &["maintenance6"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceMaintenance6FeaturesKHR| f.maintenance6(true));
    let Some(test) = test_device_with(TEST, &request) else {
        return;
    };
    let allocator = allocator(&test);
    let desc = ImageDesc {
        array_layers: 2,
        flags: vk::ImageCreateFlags::MUTABLE_FORMAT
            | vk::ImageCreateFlags::BLOCK_TEXEL_VIEW_COMPATIBLE,
        ..ImageDesc::new("blocks", vk::Format::BC7_UNORM_BLOCK, SAMPLED)
    };
    let image = Image::new(&allocator, &desc).unwrap();
    let layered = ImageViewDesc {
        format: vk::Format::R32G32B32A32_UINT,
        ..ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D_ARRAY)
    };
    let properties: Option<vk::PhysicalDeviceMaintenance6PropertiesKHR<'_>> =
        extension_properties(&test.device, extension);
    let can = properties
        .is_some_and(|found| found.block_texel_view_compatible_multiple_layers == vk::TRUE);
    let viewed = ImageView::new(&image, &layered);
    assert_eq!(viewed.is_ok(), can, "{viewed:?}");
    drop((viewed, image, allocator));
    test.finish();
}
