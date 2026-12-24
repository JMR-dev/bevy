//! Device tests that transfers go by the features of an image's own tiling,
//! which for a DRM format modifier can be fewer than for optimal tiling.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::FormatFeatureFlags2 as Features;

use super::transfer_tests::transfer_image;
use super::{CommandError, CommandPool};
use crate::device_request::DeviceRequest;
use crate::image::format::format_features;
use crate::image::{drm_format_modifiers, Image, ImageDesc};
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{skip, test_device_offering, TestDevice};

/// The format of [`transfer_image`].
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;

fn modifier_device(test_name: &'static str) -> Option<TestDevice> {
    let mut request = DeviceRequest::default();
    request
        .extensions
        .push(ash::ext::image_drm_format_modifier::NAME);
    test_device_offering(test_name, &request)
}

/// An image that transfers read and write, tiled by the first single-plane
/// modifier whose features `fits` takes, or `None` if none does.
fn modifier_image(fixture: &Fixture, fits: impl Fn(Features) -> bool) -> Option<Arc<Image>> {
    let transfers = Features::TRANSFER_SRC | Features::TRANSFER_DST;
    let listed = drm_format_modifiers(fixture.allocator.device(), FORMAT).unwrap();
    let chosen = listed.iter().find(|listed| {
        let features = listed.features;
        listed.plane_count == 1 && features.contains(transfers) && fits(features)
    })?;
    let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
    let desc = ImageDesc::new("modified", FORMAT, usage);
    let unshared = vk::ExternalMemoryHandleTypeFlags::empty();
    let modifiers = [chosen.modifier];
    Some(Image::new_with_modifiers(&fixture.allocator, &desc, &modifiers, unshared).unwrap())
}

fn color() -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn resolves_refuse_a_modifier_that_cannot_be_rendered_to() {
    let name = "resolves_refuse_a_modifier_that_cannot_be_rendered_to";
    let Some(test) = modifier_device(name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let rendered = Features::COLOR_ATTACHMENT;
    let optimal = format_features(&test.device, FORMAT).optimal;
    assert!(optimal.contains(rendered));
    let Some(target) = modifier_image(&fixture, |features| !features.contains(rendered)) else {
        skip(name, &"every modifier can be rendered to");
        drop(fixture);
        return test.finish();
    };
    let many = transfer_image(&fixture, vk::SampleCountFlags::TYPE_4);
    let regions = [vk::ImageResolve2::default()
        .src_subresource(color())
        .dst_subresource(color())
        .extent(target.extent())];
    let mut pool = CommandPool::new(&fixture.timeline, "modified").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted.
    let resolved = unsafe { recorder.resolve_image(&many, LAYOUT, &target, LAYOUT, &regions) };
    let refusal = CommandError::MissingFormatFeature {
        format: FORMAT,
        feature: "COLOR_ATTACHMENT",
    };
    assert_refused(resolved, refusal);
    drop(recorder.finish().unwrap());
    drop((many, target, pool, fixture));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn blits_take_a_modifier_that_has_their_features() {
    let name = "blits_take_a_modifier_that_has_their_features";
    let Some(test) = modifier_device(name) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let blits = Features::BLIT_SRC | Features::BLIT_DST;
    let Some(image) = modifier_image(&fixture, |features| features.contains(blits)) else {
        skip(name, &"no modifier can be blitted");
        drop(fixture);
        return test.finish();
    };
    let plain = transfer_image(&fixture, vk::SampleCountFlags::TYPE_1);
    let corners = [vk::Offset3D::default(), vk::Offset3D { x: 8, y: 8, z: 1 }];
    let regions = [vk::ImageBlit2::default()
        .src_subresource(color())
        .src_offsets(corners)
        .dst_subresource(color())
        .dst_offsets(corners)];
    let nearest = vk::Filter::NEAREST;
    let mut pool = CommandPool::new(&fixture.timeline, "modified").unwrap();
    for (src, dst) in [(&image, &plain), (&plain, &image)] {
        let mut recorder = pool.begin().unwrap();
        // SAFETY: the list is never submitted.
        unsafe { recorder.blit_image(src, LAYOUT, dst, LAYOUT, &regions, nearest) }.unwrap();
        drop(recorder.finish().unwrap());
    }
    drop((image, plain, pool, fixture));
    test.finish();
}
