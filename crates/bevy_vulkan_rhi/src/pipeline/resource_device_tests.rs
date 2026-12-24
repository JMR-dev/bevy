//! Device tests for how many resources the stages of a pipeline may read.

use alloc::sync::Arc;

use ash::vk;

use super::test_modules::empty_stage;
use super::{
    ColorTarget, ComputePipelineDesc, GraphicsPipelineDesc, GraphicsState, Pipeline, Targets,
};
use crate::descriptor::{
    BindingDesc, DescriptorError, PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc,
};
use crate::error::VulkanError;
use crate::test_support::{skip, test_device, TestDevice};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const VERTEX: vk::ShaderStageFlags = vk::ShaderStageFlags::VERTEX;
const FRAGMENT: vk::ShaderStageFlags = vk::ShaderStageFlags::FRAGMENT;

/// A layout with `count` sampled and as many storage images for `stage`.
fn images(test: &TestDevice, count: u32, stage: vk::ShaderStageFlags) -> Arc<PipelineLayout> {
    let layouts = SetLayoutCache::new(&test.device);
    let kinds = [
        vk::DescriptorType::SAMPLED_IMAGE,
        vk::DescriptorType::STORAGE_IMAGE,
    ];
    let sets = kinds.map(|kind| {
        let desc = SetLayoutDesc {
            bindings: vec![BindingDesc::new(0, kind, count, stage)],
            backing: SetBacking::Pool,
        };
        layouts.get(&desc).unwrap()
    });
    PipelineLayout::new(&test.device, "images", &sets, &[]).unwrap()
}

/// How far over the limit on resources a pipeline is, if that is why it
/// couldn't be made. The stages here have no code, so none can.
fn excess(made: Result<Arc<Pipeline>, VulkanError>) -> Option<u32> {
    match made.unwrap_err() {
        VulkanError::Descriptor(DescriptorError::Limit { what, value, max }) => {
            assert_eq!(what, "maxPerStageResources");
            Some(value - max)
        }
        _ => None,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn stages_read_no_more_resources_than_the_device_allows() {
    const TEST: &str = "stages_read_no_more_resources_than_the_device_allows";
    let Some(test) = test_device(TEST) else {
        return;
    };
    let limits = test.device.limits();
    let half = limits.max_per_stage_resources / 2;
    let of_one_kind = limits
        .max_per_stage_descriptor_sampled_images
        .min(limits.max_per_stage_descriptor_storage_images);
    if half >= of_one_kind {
        skip(TEST, &"no layout holds more than a stage can read");
        return test.finish();
    }
    let compute = |count| {
        let layout = images(&test, count, COMPUTE);
        let desc = ComputePipelineDesc::new("compute", &layout, empty_stage(COMPUTE));
        // SAFETY: a stage without code is refused before a driver sees it.
        excess(unsafe { Pipeline::compute(&desc) })
    };
    assert_eq!(compute(half), None);
    assert_eq!(compute(half + 1), Some(2));

    // Color attachments count for the fragment shader, but not unused ones.
    let layout = images(&test, half, FRAGMENT);
    let stages = [empty_stage(VERTEX), empty_stage(FRAGMENT)];
    let graphics = |format| {
        let colors = [ColorTarget::new(format)];
        let targets = Targets {
            colors: &colors,
            ..Targets::default()
        };
        let state = GraphicsState::new(&stages, targets);
        let desc = GraphicsPipelineDesc::new("graphics", &layout, state);
        // SAFETY: as above.
        excess(unsafe { Pipeline::graphics(&desc) })
    };
    assert_eq!(graphics(vk::Format::UNDEFINED), None);
    assert_eq!(graphics(vk::Format::R8G8B8A8_UNORM), Some(1));
    drop(layout);
    test.finish();
}
