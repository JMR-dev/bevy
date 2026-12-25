//! Device tests for graphics pipeline libraries: parts made ahead, linked
//! into pipelines that draw, and the refusals.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as P;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::test_modules::test_module;
use super::triangle_scene::{pixel, TriangleScene, INSIDE, SIZE, VERTEX};
use super::{
    GraphicsPipelineDesc, GraphicsState, LinkDesc, Pipeline, PipelineError, PipelineLibrary,
    ShaderStage, Subpass, Tessellation, ALL_PARTS,
};
use crate::descriptor::{BindingDesc, PipelineLayout, SetBacking, SetLayoutCache, SetLayoutDesc};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::pipeline::test_pipelines;
use crate::render_pass::{RenderPass, RenderPassDesc, SubpassDesc};
use crate::shading_rate::FragmentShadingRate;
use crate::test_fixture::empty_framebuffer;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const CONTROL: &[u8] = include_bytes!("../test_shaders/passthrough.tesc.spv");
const EVALUATION: &[u8] = include_bytes!("../test_shaders/passthrough.tese.spv");
const ONE_EACH: [P; 4] = [
    P::VERTEX_INPUT_INTERFACE,
    P::PRE_RASTERIZATION_SHADERS,
    P::FRAGMENT_SHADER,
    P::FRAGMENT_OUTPUT_INTERFACE,
];
const TWO_HALVES: [P; 2] = [
    P::from_raw(P::VERTEX_INPUT_INTERFACE.as_raw() | P::FRAGMENT_OUTPUT_INTERFACE.as_raw()),
    P::from_raw(P::PRE_RASTERIZATION_SHADERS.as_raw() | P::FRAGMENT_SHADER.as_raw()),
];

fn library_device(test_name: &'static str) -> Option<TestDevice> {
    library_device_with(test_name, DeviceRequest::default())
}

/// A device with pipeline libraries and what `request` asks for.
fn library_device_with(test_name: &'static str, mut request: DeviceRequest) -> Option<TestDevice> {
    let extension = ash::ext::graphics_pipeline_library::NAME;
    support_for(test_name, &[extension], &["graphicsPipelineLibrary"])?;
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT| {
            f.graphics_pipeline_library(true)
        });
    test_device_with(test_name, &request)
}

/// One library per entry of `parts`, from `desc` with `flags` added.
fn libraries(
    desc: &GraphicsPipelineDesc<'_>,
    parts: &[P],
    flags: F,
) -> Result<Vec<Arc<PipelineLibrary>>, VulkanError> {
    let desc = GraphicsPipelineDesc {
        flags: desc.flags | flags,
        ..*desc
    };
    parts
        .iter()
        .map(|&part| test_pipelines::library(&desc, part))
        .collect()
}

fn link(
    scene: &TriangleScene,
    libraries: &[Arc<PipelineLibrary>],
    flags: F,
) -> Result<Arc<Pipeline>, VulkanError> {
    let libraries: Vec<&Arc<PipelineLibrary>> = libraries.iter().collect();
    test_pipelines::link(&LinkDesc {
        name: "linked",
        layout: &scene.layout,
        libraries: &libraries,
        cache: None,
        flags,
    })
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn links_libraries_into_pipelines_that_draw() {
    let Some(test) = library_device("links_libraries_into_pipelines_that_draw") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let dynamic = |state: &mut GraphicsState<'_>| state.dynamic_states = &[S::CULL_MODE];
    let retain = F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT;
    let quarters = scene
        .with_desc(&test, dynamic, |desc| libraries(desc, &ONE_EACH, retain))
        .unwrap();
    let output = &quarters[3];
    assert_eq!(output.parts(), P::FRAGMENT_OUTPUT_INTERFACE);
    assert!(
        output.dynamic_states().is_empty(),
        "no output state is dynamic"
    );
    let optimized = link(&scene, &quarters, F::LINK_TIME_OPTIMIZATION_EXT).unwrap();
    assert_eq!(optimized.libraries().len(), 4);
    let mut states = optimized.dynamic_states().to_vec();
    states.sort_by_key(|state| state.as_raw());
    assert_eq!(states, [S::VIEWPORT, S::SCISSOR, S::CULL_MODE]);
    let halves = scene
        .with_desc(&test, dynamic, |desc| {
            libraries(desc, &TWO_HALVES, F::empty())
        })
        .unwrap();
    let fast = link(&scene, &halves, F::empty()).unwrap();
    for pipeline in [&optimized, &fast] {
        let scene = TriangleScene::new(&test);
        scene.draw_with(&test, pipeline, |recorder| {
            recorder.set_cull_mode(vk::CullModeFlags::NONE).unwrap();
        });
        assert_eq!(pixel(&scene.pixels(), SIZE / 2, SIZE / 2), INSIDE);
    }
    drop((optimized, fast, quarters, halves, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_links_that_break_the_rules() {
    let Some(test) = library_device("refuses_links_that_break_the_rules") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let quarters = scene
        .with_desc(&test, |_| {}, |desc| libraries(desc, &ONE_EACH, F::empty()))
        .unwrap();
    let invalid = |result: Result<Arc<Pipeline>, VulkanError>| {
        matches!(
            result,
            Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
        )
    };
    assert!(invalid(link(&scene, &quarters[..3], F::empty())));
    let twice = [quarters.clone(), vec![quarters[0].clone()]].concat();
    assert!(invalid(link(&scene, &twice, F::empty())));
    assert!(invalid(link(
        &scene,
        &quarters,
        F::LINK_TIME_OPTIMIZATION_EXT
    )));
    let other = TriangleScene::new(&test);
    assert!(invalid(link(&other, &quarters, F::empty())));
    let nothing = scene.with_desc(
        &test,
        |_| {},
        |desc| test_pipelines::library(desc, P::empty()),
    );
    assert!(matches!(
        nothing,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop((quarters, other, scene));
    test.finish();
}

/// What linking the scene's four parts says, each made with the state
/// `adjust` gives it.
fn link_with(
    scene: &TriangleScene,
    test: &TestDevice,
    extra: &[ShaderStage<'_>],
    adjust: impl Fn(P, &mut GraphicsState<'_>),
) -> Result<Arc<Pipeline>, VulkanError> {
    let mut quarters = Vec::new();
    for part in ONE_EACH {
        let stages = if part == P::PRE_RASTERIZATION_SHADERS {
            extra
        } else {
            &[]
        };
        quarters.push(scene.with_stages_desc(
            test,
            VERTEX,
            stages,
            |state| adjust(part, state),
            |desc| test_pipelines::library(desc, part),
        )?);
    }
    link(scene, &quarters, F::empty())
}

fn refused_for(result: &Result<Arc<Pipeline>, VulkanError>, reason: &str) -> bool {
    matches!(
        result,
        Err(VulkanError::Pipeline(PipelineError::Invalid(why))) if *why == reason
    )
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_link_libraries_that_disagree() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    let Some(test) = library_device_with("refuses_to_link_libraries_that_disagree", request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let views = link_with(&scene, &test, &[], |part, state| {
        if part == P::PRE_RASTERIZATION_SHADERS {
            state.targets.view_mask = 0b11;
        }
    });
    let reason = "linked shader libraries render the same view mask";
    assert!(refused_for(&views, reason), "{views:?}");
    let samples = link_with(&scene, &test, &[], |part, state| {
        if part == P::FRAGMENT_OUTPUT_INTERFACE {
            state.multisample.samples = vk::SampleCountFlags::TYPE_4;
        }
    });
    let reason = "linked fragment libraries have the same multisample state";
    assert!(refused_for(&samples, reason), "{samples:?}");
    let agreeing = link_with(&scene, &test, &[], |_, state| {
        state.targets.view_mask = 0b11;
        state.multisample.samples = vk::SampleCountFlags::TYPE_4;
    });
    agreeing.unwrap();
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_link_different_shading_rates() {
    const TEST: &str = "refuses_to_link_different_shading_rates";
    let extension = ash::khr::fragment_shading_rate::NAME;
    let feature = "pipelineFragmentShadingRate";
    if support_for(TEST, &[extension], &[feature]).is_none() {
        return;
    }
    let mut request = DeviceRequest {
        extensions: vec![extension],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceFragmentShadingRateFeaturesKHR| {
            f.pipeline_fragment_shading_rate(true)
        });
    let Some(mut test) = library_device_with(TEST, request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let link_rates = |vertices, fragments| {
        link_with(&scene, &test, &[], |part, state| {
            state.shading_rate = match part {
                P::PRE_RASTERIZATION_SHADERS => vertices,
                P::FRAGMENT_SHADER => fragments,
                _ => None,
            };
        })
    };
    let coarse = Some(FragmentShadingRate::new(2, 2));
    let mixed = link_rates(coarse, None);
    let reason = "linked shader libraries have the same shading rate";
    assert!(refused_for(&mixed, reason), "{mixed:?}");
    link_rates(coarse, coarse).unwrap();
    // Vulkan takes a missing rate as this one; the validation layer only
    // sees that one library names it and the other doesn't.
    link_rates(Some(FragmentShadingRate::new(1, 1)), None).unwrap();
    if test.validation_enabled() {
        test.expect_validation_error("VUID-VkGraphicsPipelineCreateInfo-pLibraries-06639");
    }
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_link_libraries_that_capture_differently() {
    const TEST: &str = "refuses_to_link_libraries_that_capture_differently";
    let extension = ash::khr::pipeline_executable_properties::NAME;
    if support_for(TEST, &[extension], &["pipelineExecutableInfo"]).is_none() {
        return;
    }
    let mut request = DeviceRequest {
        extensions: vec![extension],
        ..DeviceRequest::default()
    };
    request.features.enable(
        |f: vk::PhysicalDevicePipelineExecutablePropertiesFeaturesKHR| {
            f.pipeline_executable_info(true)
        },
    );
    let Some(test) = library_device_with(TEST, request) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let quarters = |flags| {
        scene
            .with_desc(&test, |_| {}, |desc| libraries(desc, &ONE_EACH, flags))
            .unwrap()
    };
    let capturing = quarters(F::CAPTURE_INTERNAL_REPRESENTATIONS);
    let mut mixed = quarters(F::empty());
    mixed[0] = capturing[0].clone();
    let refused = link(&scene, &mixed, F::empty());
    let reason = "linked libraries all capture internal representations, or none does";
    assert!(refused_for(&refused, reason), "{refused:?}");
    let all = link(&scene, &capturing, F::CAPTURE_INTERNAL_REPRESENTATIONS);
    drop((all.unwrap(), capturing, mixed, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_link_across_descriptor_buffers() {
    const TEST: &str = "refuses_to_link_across_descriptor_buffers";
    let extension = ash::ext::descriptor_buffer::NAME;
    if support_for(TEST, &[extension], &["descriptorBuffer"]).is_none() {
        return;
    }
    let mut request = DeviceRequest {
        extensions: vec![extension],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceDescriptorBufferFeaturesEXT| f.descriptor_buffer(true));
    let Some(test) = library_device_with(TEST, request) else {
        return;
    };
    // The scene's layout has no sets, so only the flags say anything of
    // descriptor buffers.
    let mut scene = TriangleScene::new(&test);
    let buffers = F::DESCRIPTOR_BUFFER_EXT;
    let reason = "a pipeline and its libraries all use descriptor buffers or none do";
    for (library_flags, flags) in [(F::empty(), buffers), (buffers, F::empty())] {
        let quarters = scene
            .with_desc(
                &test,
                |_| {},
                |desc| libraries(desc, &ONE_EACH, library_flags),
            )
            .unwrap();
        let refused = link(&scene, &quarters, flags);
        assert!(refused_for(&refused, reason), "{refused:?}");
        link(&scene, &quarters, library_flags).unwrap();
    }
    // With such sets, the layout says it, and no flag has to.
    let layouts = SetLayoutCache::new(&test.device);
    let binding = BindingDesc::new(
        0,
        vk::DescriptorType::STORAGE_BUFFER,
        1,
        vk::ShaderStageFlags::FRAGMENT,
    );
    let set_layout = layouts
        .get(&SetLayoutDesc {
            bindings: vec![binding],
            backing: SetBacking::Buffer,
        })
        .unwrap();
    scene.layout = PipelineLayout::new(&test.device, "buffers", &[set_layout], &[]).unwrap();
    let quarters = scene
        .with_desc(&test, |_| {}, |desc| libraries(desc, &ONE_EACH, F::empty()))
        .unwrap();
    link(&scene, &quarters, F::empty()).unwrap();
    drop((quarters, layouts));
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_to_link_across_a_render_pass() {
    let Some(test) = library_device("refuses_to_link_across_a_render_pass") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let framebuffer = empty_framebuffer(&test.device);
    let pass = framebuffer.render_pass();
    let link_in = |pass_of: &dyn Fn(P) -> Option<Arc<RenderPass>>| {
        let mut quarters = Vec::new();
        for part in ONE_EACH {
            let render_pass = pass_of(part);
            let subpass = render_pass.as_ref().map(|render_pass| Subpass {
                render_pass,
                index: 0,
            });
            quarters.push(scene.with_desc(
                &test,
                |state| state.targets.colors = &[],
                |desc| test_pipelines::library(&GraphicsPipelineDesc { subpass, ..*desc }, part),
            )?);
        }
        link(&scene, &quarters, F::empty())
    };
    let shaders = P::PRE_RASTERIZATION_SHADERS | P::FRAGMENT_SHADER;
    let crossing = link_in(&|part| shaders.contains(part).then(|| pass.clone()));
    let reason = "linked libraries draw in the same subpass, or all outside one";
    assert!(refused_for(&crossing, reason), "{crossing:?}");
    link_in(&|_| Some(pass.clone())).unwrap();
    link_in(&|_| None).unwrap();

    // Passes that only differ in names are compatible, and those with another
    // number of subpasses aren't.
    let empty_pass = |subpasses: usize| {
        let desc = RenderPassDesc {
            name: "empty",
            attachments: &[],
            subpasses: &vec![SubpassDesc::default(); subpasses],
            dependencies: &[],
            correlated_view_masks: &[],
        };
        RenderPass::new(&test.device, &desc).unwrap()
    };
    let (one, another, two) = (empty_pass(1), empty_pass(1), empty_pass(2));
    let mixed = |other: &Arc<RenderPass>| {
        let is_fragment = |part| part == P::FRAGMENT_SHADER;
        link_in(&|part| Some(if is_fragment(part) { other } else { &one }.clone()))
    };
    mixed(&another).unwrap();
    let incompatible = mixed(&two);
    let reason = "linked libraries are for compatible render passes";
    assert!(refused_for(&incompatible, reason), "{incompatible:?}");
    drop((one, another, two));
    drop((framebuffer, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn links_patch_lists_only_with_tessellation() {
    let mut request = DeviceRequest::default();
    request
        .features
        .enable_core(|f| f.tessellation_shader(true));
    let Some(test) = library_device_with("links_patch_lists_only_with_tessellation", request)
    else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let control = test_module(&test.device, "passthrough.tesc", CONTROL);
    let evaluation = test_module(&test.device, "passthrough.tese", EVALUATION);
    let stages = [
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_CONTROL, &control),
        ShaderStage::new(vk::ShaderStageFlags::TESSELLATION_EVALUATION, &evaluation),
    ];
    let link_topology = |topology| {
        link_with(&scene, &test, &stages, |part, state| {
            if part == P::VERTEX_INPUT_INTERFACE {
                state.primitive.topology = topology;
            }
            if part == P::PRE_RASTERIZATION_SHADERS {
                state.tessellation = Some(Tessellation::new(3));
            }
        })
    };
    let triangles = link_topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let reason = "linked patch lists and tessellation stages go together";
    assert!(refused_for(&triangles, reason), "{triangles:?}");
    link_topology(vk::PrimitiveTopology::PATCH_LIST).unwrap();
    drop((control, evaluation, scene));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_libraries_the_device_lacks() {
    let Some(test) = test_device("refuses_libraries_the_device_lacks") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let refused = scene.with_desc(
        &test,
        |_| {},
        |desc| test_pipelines::library(desc, ALL_PARTS),
    );
    assert!(matches!(
        refused,
        Err(VulkanError::Pipeline(PipelineError::NeedsExtension(_)))
    ));
    drop(scene);
    test.finish();
}
