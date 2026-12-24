//! Device tests for which samplers and image views a set's bindings take.

use alloc::sync::Arc;

use ash::vk;

use super::layout_tests::{immutable, nv12_conversion};
use super::{
    BindingDesc, DescriptorAllocator, DescriptorError, DescriptorSet, DescriptorWrite,
    ImageBinding, SetBacking, SetCopy, SetLayoutCache, SetLayoutDesc,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::{AllocatorConfig, MemoryAllocator};
use crate::sampler::{Sampler, SamplerCache, SamplerDesc};
use crate::test_support::{skip, test_device, test_device_offering, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
pub(super) const READ_ONLY: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
pub(super) const RGBA8: vk::Format = vk::Format::R8G8B8A8_UNORM;

pub(super) fn set_of(test: &TestDevice, desc: &SetLayoutDesc) -> Arc<DescriptorSet> {
    let layout = SetLayoutCache::new(&test.device).get(desc).unwrap();
    DescriptorAllocator::new(&test.device)
        .allocate(&layout, "set")
        .unwrap()
}

/// A set of one descriptor of `kind`.
pub(super) fn set_of_one(test: &TestDevice, kind: vk::DescriptorType) -> Arc<DescriptorSet> {
    let desc = SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, kind, 1, COMPUTE)],
        backing: SetBacking::Pool,
    };
    set_of(test, &desc)
}

pub(super) fn image(
    test: &TestDevice,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
) -> Arc<Image> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    Image::new(&allocator, &ImageDesc::new("image", format, usage)).unwrap()
}

fn write_image(
    set: &DescriptorSet,
    view: &Arc<ImageView>,
    layout: vk::ImageLayout,
) -> Result<(), VulkanError> {
    let images = [ImageBinding {
        view,
        layout,
        sampler: None,
    }];
    // SAFETY: these tests submit nothing, so no submission uses the set.
    unsafe {
        set.write(&[DescriptorWrite::Images {
            binding: 0,
            first_element: 0,
            images: &images,
        }])
    }
}

fn assert_refused(written: Result<(), VulkanError>, reason: &str) {
    assert!(
        matches!(
            &written,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(why))) if *why == reason
        ),
        "{written:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn writes_leave_immutable_samplers_alone() {
    let Some(test) = test_device("writes_leave_immutable_samplers_alone") else {
        return;
    };
    let sampler = SamplerCache::new(&test.device)
        .get(&SamplerDesc::linear())
        .unwrap();
    let kind = vk::DescriptorType::SAMPLER;
    let fixed = set_of(&test, &immutable(kind, core::slice::from_ref(&sampler)));
    let write = [DescriptorWrite::Samplers {
        binding: 0,
        first_element: 0,
        samplers: &[&sampler],
    }];
    // SAFETY: nothing is submitted, so no submission uses either set.
    let (replaced, written) =
        unsafe { (fixed.write(&write), set_of_one(&test, kind).write(&write)) };
    assert_refused(replaced, "a binding's immutable samplers can't be replaced");
    written.unwrap();
    drop((fixed, sampler));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn image_writes_fit_the_descriptor_type() {
    let Some(test) = test_device("image_writes_fit_the_descriptor_type") else {
        return;
    };
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE;
    let color = image(&test, RGBA8, usage);
    let whole = ImageViewDesc::whole(&color, vk::ImageViewType::TYPE_2D);
    let swizzle = |r| ImageViewDesc {
        components: vk::ComponentMapping {
            r,
            ..Default::default()
        },
        ..whole
    };
    let plain = ImageView::new(&color, &swizzle(vk::ComponentSwizzle::R)).unwrap();
    let swizzled = ImageView::new(&color, &swizzle(vk::ComponentSwizzle::B)).unwrap();
    let sampled = set_of_one(&test, vk::DescriptorType::SAMPLED_IMAGE);
    let storage = set_of_one(&test, vk::DescriptorType::STORAGE_IMAGE);

    write_image(&sampled, &swizzled, READ_ONLY).unwrap();
    write_image(&storage, &plain, vk::ImageLayout::GENERAL).unwrap();
    assert_refused(
        write_image(&sampled, &plain, vk::ImageLayout::UNDEFINED),
        "this descriptor type can't read images in this layout",
    );
    assert_refused(
        write_image(&storage, &swizzled, vk::ImageLayout::GENERAL),
        "only sampled images can have a swizzle",
    );

    let format = vk::Format::D32_SFLOAT_S8_UINT;
    let depth = image(&test, format, vk::ImageUsageFlags::SAMPLED);
    let both = ImageViewDesc::whole(&depth, vk::ImageViewType::TYPE_2D);
    let mut depth_only = both;
    depth_only.range.aspect_mask = vk::ImageAspectFlags::DEPTH;
    let [both, depth_only] = [both, depth_only].map(|d| ImageView::new(&depth, &d).unwrap());
    write_image(&sampled, &depth_only, READ_ONLY).unwrap();
    assert_refused(
        write_image(&sampled, &both, READ_ONLY),
        "descriptors read depth or stencil, not both",
    );
    drop((plain, swizzled, both, depth_only, color, depth));
    drop((sampled, storage));
    test.finish();
}

/// A view of `view_type` of one slice of a new 4x4x4 image made with
/// `flags`, both sampled and storage.
fn slice_view(
    test: &TestDevice,
    flags: vk::ImageCreateFlags,
    view_type: vk::ImageViewType,
) -> Arc<ImageView> {
    let allocator = MemoryAllocator::new(&test.device, AllocatorConfig::default()).unwrap();
    let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE;
    let desc = ImageDesc {
        extent: vk::Extent3D {
            width: 4,
            height: 4,
            depth: 4,
        },
        image_type: vk::ImageType::TYPE_3D,
        flags,
        ..ImageDesc::new("volume", RGBA8, usage)
    };
    let volume = Image::new(&allocator, &desc).unwrap();
    let mut slice = ImageViewDesc::whole(&volume, view_type);
    slice.range.layer_count = 1;
    ImageView::new(&volume, &slice).unwrap()
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn descriptors_refuse_views_for_rendering_to_slices() {
    let Some(test) = test_device("descriptors_refuse_views_for_rendering_to_slices") else {
        return;
    };
    let flags = vk::ImageCreateFlags::TYPE_2D_ARRAY_COMPATIBLE;
    let layers = slice_view(&test, flags, vk::ImageViewType::TYPE_2D_ARRAY);
    let slice = slice_view(&test, flags, vk::ImageViewType::TYPE_2D);
    let volume = slice_view(&test, flags, vk::ImageViewType::TYPE_3D);
    for kind in [
        vk::DescriptorType::SAMPLED_IMAGE,
        vk::DescriptorType::STORAGE_IMAGE,
    ] {
        let set = set_of_one(&test, kind);
        let general = vk::ImageLayout::GENERAL;
        assert_refused(
            write_image(&set, &layers, general),
            "descriptors can't read a 3D image through a 2D array view",
        );
        assert_refused(
            write_image(&set, &slice, general),
            "descriptors read 2D views of 3D images made 2D view compatible",
        );
        write_image(&set, &volume, general).unwrap();
    }
    drop((layers, slice, volume));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn descriptors_read_slices_with_their_features() {
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::image_2d_view_of_3d::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceImage2DViewOf3DFeaturesEXT| {
            f.image2_d_view_of3_d(true).sampler2_d_view_of3_d(true)
        });
    let test_name = "descriptors_read_slices_with_their_features";
    let Some(test) = test_device_offering(test_name, &request) else {
        return;
    };
    let flags = vk::ImageCreateFlags::TYPE_2D_VIEW_COMPATIBLE_EXT;
    let slice = slice_view(&test, flags, vk::ImageViewType::TYPE_2D);
    for kind in [
        vk::DescriptorType::SAMPLED_IMAGE,
        vk::DescriptorType::STORAGE_IMAGE,
    ] {
        let set = set_of_one(&test, kind);
        write_image(&set, &slice, vk::ImageLayout::GENERAL).unwrap();
    }
    drop(slice);
    test.finish();
}

/// Asserts `sampler`, which has a conversion, can't be written into a set:
/// neither into `combined`, with the image of `plain`, nor by itself.
fn assert_converting_samplers_refused(
    test: &TestDevice,
    combined: &DescriptorSet,
    sampler: &Arc<Sampler>,
    plain: &Arc<ImageView>,
) {
    let alone = set_of_one(test, vk::DescriptorType::SAMPLER);
    let images = [ImageBinding {
        view: plain,
        layout: READ_ONLY,
        sampler: Some(sampler),
    }];
    let with_image = DescriptorWrite::Images {
        binding: 0,
        first_element: 0,
        images: &images,
    };
    let by_itself = DescriptorWrite::Samplers {
        binding: 0,
        first_element: 0,
        samplers: &[sampler],
    };
    let reason = "samplers with a YCbCr conversion must be immutable samplers of a layout";
    // SAFETY: nothing is submitted, so no submission uses the sets.
    unsafe {
        assert_refused(combined.write(&[with_image]), reason);
        assert_refused(alone.write(&[by_itself]), reason);
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn views_convert_as_their_immutable_sampler_does() {
    const TEST: &str = "views_convert_as_their_immutable_sampler_does";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.sampler_ycbcr_conversion(true));
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let conversions = [(); 2].map(|()| nv12_conversion(&test.device));
    let [Some(conversion), Some(equal)] = conversions else {
        skip(TEST, &"NV12 can't be sampled");
        return test.finish();
    };
    let desc = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        ..SamplerDesc::default()
    };
    let sampler = SamplerCache::new(&test.device)
        .get_ycbcr(&desc, &conversion)
        .unwrap();
    let combined = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let set = set_of(&test, &immutable(combined, core::slice::from_ref(&sampler)));

    let nv12 = image(&test, conversion.format(), vk::ImageUsageFlags::SAMPLED);
    let converted = ImageViewDesc {
        ycbcr: Some(&equal),
        ..ImageViewDesc::whole(&nv12, vk::ImageViewType::TYPE_2D)
    };
    let converted = ImageView::new(&nv12, &converted).unwrap();
    write_image(&set, &converted, READ_ONLY).unwrap();

    let color = image(&test, RGBA8, vk::ImageUsageFlags::SAMPLED);
    let plain = ImageViewDesc::whole(&color, vk::ImageViewType::TYPE_2D);
    let plain = ImageView::new(&color, &plain).unwrap();
    let mismatch = "a view needs the same YCbCr conversion as its immutable sampler";
    assert_refused(write_image(&set, &plain, READ_ONLY), mismatch);
    let sampled = set_of_one(&test, vk::DescriptorType::SAMPLED_IMAGE);
    assert_refused(write_image(&sampled, &converted, READ_ONLY), mismatch);

    let twin = set_of(&test, &immutable(combined, core::slice::from_ref(&sampler)));
    let unconverted = set_of_one(&test, combined);
    let first = SetCopy {
        src_binding: 0,
        src_element: 0,
        dst_binding: 0,
        dst_element: 0,
        count: 1,
    };
    let mixed = "copies need the same YCbCr conversions in both bindings";
    // SAFETY: nothing is submitted, so no submission uses the sets.
    unsafe {
        twin.copy_from(&set, &first).unwrap();
        assert_refused(unconverted.copy_from(&set, &first), mixed);
        assert_refused(set.copy_from(&unconverted, &first), mixed);
    }
    assert_converting_samplers_refused(&test, &unconverted, &sampler, &plain);
    drop((twin, unconverted));
    drop((set, sampled, converted, plain, nv12, color, sampler));
    drop((conversion, equal));
    test.finish();
}
