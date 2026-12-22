//! Device tests that pipelines, caches and layouts refuse parts made on
//! another device.

use alloc::sync::Arc;

use super::compute_tests::{scale_layout, COMPUTE, SCALE};
use super::test_modules::test_module;
use super::triangle_scene::TriangleScene;
use super::{ComputePipelineDesc, Pipeline, PipelineCache, PipelineError, ShaderStage};
use crate::descriptor::{DescriptorError, PipelineLayout};
use crate::error::VulkanError;
use crate::test_support::test_device_pair;

fn refused<T: core::fmt::Debug>(result: Result<T, VulkanError>) {
    assert!(
        matches!(
            result,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "a pipeline's parts share its layout's device"
            )))
        ),
        "{result:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipelines_refuse_modules_and_caches_of_another_device() {
    let name = "pipelines_refuse_modules_and_caches_of_another_device";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let own = test_module(&test.device, "own", SCALE);
    let foreign = test_module(&other.device, "foreign", SCALE);
    let cache = PipelineCache::new(&other.device, "foreign", &[]).unwrap();
    let foreign_stage = ShaderStage::new(COMPUTE, &foreign);
    refused(Pipeline::compute(&ComputePipelineDesc::new(
        "foreign module",
        &layout,
        foreign_stage,
    )));
    let own_stage = ShaderStage::new(COMPUTE, &own);
    let desc = ComputePipelineDesc::new("foreign cache", &layout, own_stage).with_cache(&cache);
    refused(Pipeline::compute(&desc));

    let scene = TriangleScene::new(&test);
    refused(scene.with_desc(&other, |_| {}, Pipeline::graphics));

    drop((scene, own, foreign, cache, layout, layouts));
    test.finish();
    other.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn caches_refuse_to_merge_with_another_device() {
    let name = "caches_refuse_to_merge_with_another_device";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let own = PipelineCache::new(&test.device, "own", &[]).unwrap();
    let foreign = PipelineCache::new(&other.device, "foreign", &[]).unwrap();
    let merged = own.merge(&[&foreign]);
    assert!(
        matches!(
            merged,
            Err(VulkanError::Pipeline(PipelineError::Invalid(
                "caches merge with their own device's"
            )))
        ),
        "{merged:?}"
    );
    drop((own, foreign));
    test.finish();
    other.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pipeline_layouts_refuse_set_layouts_of_another_device() {
    let name = "pipeline_layouts_refuse_set_layouts_of_another_device";
    let Some((test, other)) = test_device_pair(name) else {
        return;
    };
    let (layouts, layout) = scale_layout(&other);
    let sets = [Arc::clone(&layout.set_layouts()[0])];
    let mixed = PipelineLayout::new(&test.device, "mixed", &sets, &[]);
    assert!(
        matches!(
            mixed,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(
                "a pipeline layout's sets share its device"
            )))
        ),
        "{mixed:?}"
    );
    drop((mixed, sets, layout, layouts));
    test.finish();
    other.finish();
}
