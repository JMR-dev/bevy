//! Device tests for the limits, alignments, usages and ranges generated
//! commands, their layouts, indirect compute pipelines and shader groups
//! refuse, each with the exact error.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Part;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::compute_device_tests::{compute_device, dispatch_token, indirect_scale, layout_of};
use super::device_tests::{buffer, draw_layout, generated_device, stream, TRIANGLE};
use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::Level;
use crate::buffer::Buffer;
use crate::commands::CommandError;
use crate::device::extension_properties;
use crate::device_request::DeviceRequest;
use crate::memory::MemoryUsage;
use crate::pipeline::compute_tests::{scale_layout, COMPUTE, SCALE};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::{TriangleScene, VERTEX};
use crate::pipeline::{ComputePipelineDesc, Pipeline, PipelineError, ShaderStage};
use crate::ray_tracing::test_pipeline::{bindings, desc, modules, ray_tracing_request, stages};
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{
    support_for, test_device, test_device_offering, test_device_with, TestDevice,
};

type Properties = vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV<'static>;

/// Commands and what refuses them.
type Cases<'a> = Vec<(GeneratedCommands<'a>, CommandError)>;

const INDIRECT: vk::BufferUsageFlags = vk::BufferUsageFlags::INDIRECT_BUFFER;
/// Enough preprocess memory for any layout here.
const PREPROCESS_SIZE: u64 = 1 << 20;

fn properties(test: &TestDevice) -> Properties {
    let name = ash::nv::device_generated_commands::NAME;
    extension_properties::<Properties>(&test.device, name).unwrap()
}

/// `size` bytes from `offset` run past a buffer of `buffer_size`.
fn past(offset: u64, size: u64, buffer_size: u64) -> CommandError {
    CommandError::OutOfRange {
        offset,
        size,
        buffer_size,
    }
}

/// The triangle's pipeline and the buffers its generated draws use.
struct Draws {
    scene: TriangleScene,
    pipeline: Arc<Pipeline>,
    /// One draw's 16 bytes.
    draws: Arc<Buffer>,
    preprocess: Arc<Buffer>,
    /// As large as the draw, but without `INDIRECT_BUFFER` usage.
    unusable: Arc<Buffer>,
}

impl Draws {
    fn new(test: &TestDevice) -> Self {
        let scene = TriangleScene::new(test);
        let pipeline = scene.pipeline(test, |_| {}).unwrap();
        let copied = vk::BufferUsageFlags::TRANSFER_SRC;
        Self {
            scene,
            pipeline,
            draws: stream(test, &TRIANGLE),
            preprocess: buffer(test, PREPROCESS_SIZE, INDIRECT, MemoryUsage::DeviceLocal),
            unusable: buffer(test, 16, copied, MemoryUsage::DeviceLocal),
        }
    }

    /// Asserts executing each case's commands is refused as it says.
    fn assert_refused(&self, test: &TestDevice, cases: Cases<'_>) {
        self.scene.record_with(test, &self.pipeline, |recorder| {
            for (commands, expected) in cases {
                // SAFETY: refused before recording.
                let executed = unsafe { recorder.execute_generated_commands(&commands, false) };
                assert_refused(executed, expected);
            }
        });
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_streams_and_counts_out_of_place() {
    let Some(test) = generated_device("refuses_streams_and_counts_out_of_place") else {
        return;
    };
    let draws = Draws::new(&test);
    let layout = draw_layout(&test, Usage::empty()).unwrap();
    let streams = |buffer, offset| [(buffer, offset)];
    let (whole, unusable) = (streams(&draws.draws, 0), streams(&draws.unusable, 0));
    let (misaligned, late) = (streams(&draws.draws, 2), streams(&draws.draws, 4));
    let good = GeneratedCommands::new(&layout, Some(&draws.pipeline), &whole, 1, &draws.preprocess);
    let with_streams = |streams| GeneratedCommands { streams, ..good };
    let counted = |buffer, offset| GeneratedCommands {
        sequence_count: Some((buffer, offset)),
        ..good
    };
    let max = properties(&test).max_indirect_sequence_count;
    let too_many = GeneratedCommands {
        sequences: max.checked_add(1).unwrap(),
        ..good
    };
    let cases = [
        (
            with_streams(&[]),
            CommandError::Invalid("generated commands give each layout stream"),
        ),
        (
            too_many,
            CommandError::OverLimit {
                what: "maxIndirectSequenceCount",
                value: max + 1,
                max,
            },
        ),
        (
            with_streams(&unusable),
            CommandError::MissingUsage("INDIRECT_BUFFER"),
        ),
        (
            with_streams(&misaligned),
            CommandError::Misaligned(
                "stream offsets meet minIndirectCommandsBufferOffsetAlignment",
            ),
        ),
        (with_streams(&late), past(4, 16, 16)),
        (
            counted(&draws.unusable, 0),
            CommandError::MissingUsage("INDIRECT_BUFFER"),
        ),
        (
            counted(&draws.draws, 2),
            CommandError::Misaligned("count offsets meet minSequencesCountBufferOffsetAlignment"),
        ),
        (counted(&draws.draws, 16), past(16, 4, 16)),
    ];
    draws.assert_refused(&test, cases.into());
    drop((layout, draws));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_sequence_indices_out_of_place() {
    let Some(test) = generated_device("refuses_sequence_indices_out_of_place") else {
        return;
    };
    let draws = Draws::new(&test);
    let plain = draw_layout(&test, Usage::empty()).unwrap();
    let indexed = draw_layout(&test, Usage::INDEXED_SEQUENCES).unwrap();
    let streams = [(&draws.draws, 0)];
    let commands = |layout, sequence_indices| {
        let pipeline = Some(&draws.pipeline);
        GeneratedCommands {
            sequence_indices,
            ..GeneratedCommands::new(layout, pipeline, &streams, 1, &draws.preprocess)
        }
    };
    let needs_indexed = "layouts with indexed sequences, and only they, take sequence indices";
    let cases = [
        (
            commands(&plain, Some((&draws.draws, 0))),
            CommandError::Invalid(needs_indexed),
        ),
        (
            commands(&indexed, None),
            CommandError::Invalid(needs_indexed),
        ),
        (
            commands(&indexed, Some((&draws.unusable, 0))),
            CommandError::MissingUsage("INDIRECT_BUFFER"),
        ),
        (
            commands(&indexed, Some((&draws.draws, 2))),
            CommandError::Misaligned("index offsets meet minSequencesIndexBufferOffsetAlignment"),
        ),
        (
            commands(&indexed, Some((&draws.draws, 16))),
            past(16, 4, 16),
        ),
    ];
    draws.assert_refused(&test, cases.into());
    drop((indexed, plain, draws));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_preprocess_memory_out_of_place() {
    let Some(test) = generated_device("refuses_preprocess_memory_out_of_place") else {
        return;
    };
    let draws = Draws::new(&test);
    let layout = draw_layout(&test, Usage::empty()).unwrap();
    let streams = [(&draws.draws, 0)];
    let pipeline = Some(&draws.pipeline);
    let good = GeneratedCommands::new(&layout, pipeline, &streams, 1, &draws.preprocess);
    let preprocess = |buffer, offset| GeneratedCommands {
        preprocess: (buffer, offset),
        ..good
    };
    let needed = layout
        .memory_requirements(Some(&draws.pipeline), 1)
        .unwrap()
        .size;
    let short = GeneratedCommands {
        preprocess_size: needed - 1,
        ..good
    };
    let cases = [
        (
            preprocess(&draws.unusable, 0),
            CommandError::MissingUsage("INDIRECT_BUFFER"),
        ),
        (
            preprocess(&draws.preprocess, 2),
            CommandError::Misaligned(
                "preprocess offsets meet minIndirectCommandsBufferOffsetAlignment",
            ),
        ),
        (
            preprocess(&draws.preprocess, 4),
            past(4, PREPROCESS_SIZE, PREPROCESS_SIZE),
        ),
        (
            short,
            CommandError::Invalid(
                "the preprocess memory holds what the layout needs for the sequences",
            ),
        ),
        (
            GeneratedCommands {
                pipeline: None,
                ..good
            },
            CommandError::Invalid(
                "generated commands name the bound pipeline unless their layout binds pipelines",
            ),
        ),
    ];
    draws.assert_refused(&test, cases.into());
    draws.scene.record_with(&test, &draws.pipeline, |recorder| {
        // SAFETY: refused before recording.
        let executed = unsafe { recorder.execute_generated_commands(&good, true) };
        assert_refused(
            executed,
            CommandError::Invalid("preprocessing needs a layout made for explicit preprocessing"),
        );
    });
    drop((layout, draws));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn memory_requirements_need_a_pipeline_and_a_count_within_the_limit() {
    let name = "memory_requirements_need_a_pipeline_and_a_count_within_the_limit";
    let Some(test) = generated_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let pipeline = scene.pipeline(&test, |_| {}).unwrap();
    let layout = draw_layout(&test, Usage::empty()).unwrap();
    let max = properties(&test).max_indirect_sequence_count;
    assert_refused(
        layout.memory_requirements(Some(&pipeline), max.checked_add(1).unwrap()),
        CommandError::OverLimit {
            what: "maxIndirectSequenceCount",
            value: max + 1,
            max,
        },
    );
    assert_refused(
        layout.memory_requirements(None, 1),
        CommandError::Invalid("only layouts that bind pipelines take no pipeline"),
    );
    drop((layout, pipeline, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pipelines_their_layout_cant_run() {
    let Some(test) = compute_device("refuses_pipelines_their_layout_cant_run") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let graphics = scene.pipeline(&test, |_| {}).unwrap();
    let (_layouts, layout) = scale_layout(&test);
    let (compute, metadata) = indirect_scale(&test, &layout);
    let dispatches = layout_of(&test, &[dispatch_token(0)], 12);
    let pipeline_token = Token {
        kind: TokenKind::Pipeline,
        stream: 0,
        offset: 0,
    };
    let binding = layout_of(&test, &[pipeline_token, dispatch_token(8)], 24);
    let inputs = stream(&test, &[0; 6]);
    let preprocess = buffer(&test, PREPROCESS_SIZE, INDIRECT, MemoryUsage::DeviceLocal);
    let streams = [(&inputs, 0)];
    let commands =
        |layout, pipeline| GeneratedCommands::new(layout, pipeline, &streams, 1, &preprocess);
    let cases = [
        (
            commands(&binding, Some(&compute)),
            "generated commands name the bound pipeline unless their layout binds pipelines",
        ),
        (
            commands(&dispatches, Some(&graphics)),
            "the pipeline's bind point is the layout's",
        ),
    ];
    Fixture::new(&test).run(|recorder| {
        for (commands, why) in cases {
            // SAFETY: refused before recording.
            let executed = unsafe { recorder.execute_generated_commands(&commands, false) };
            assert_refused(executed, CommandError::Invalid(why));
        }
    });
    assert_refused(
        binding.memory_requirements(Some(&compute), 1),
        CommandError::Invalid("only layouts that bind pipelines take no pipeline"),
    );
    drop((inputs, preprocess, binding, dispatches, compute, metadata));
    drop((layout, graphics, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_pipeline_metadata_out_of_place() {
    let Some(test) = compute_device("refuses_pipeline_metadata_out_of_place") else {
        return;
    };
    let (_layouts, layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let desc = ComputePipelineDesc::new("scale", &layout, ShaderStage::new(COMPUTE, &module));
    let needed = test_pipelines::compute_indirect_requirements(&desc).unwrap();
    assert!(needed.alignment > 1, "{needed:?}");
    let usage =
        INDIRECT | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let size = needed.size + needed.alignment;
    let metadata = buffer(&test, size, usage, MemoryUsage::DeviceLocal);
    assert_refused(
        test_pipelines::compute_indirect(&desc, (&metadata, needed.alignment + 1)),
        past(needed.alignment + 1, needed.size, size),
    );
    assert_refused(
        test_pipelines::compute_indirect(&desc, (&metadata, 1)),
        CommandError::Misaligned("pipeline metadata meets its alignment"),
    );
    for missing in [INDIRECT, vk::BufferUsageFlags::TRANSFER_DST] {
        let lacking = buffer(&test, size, usage & !missing, MemoryUsage::DeviceLocal);
        assert_refused(
            test_pipelines::compute_indirect(&desc, (&lacking, 0)),
            CommandError::MissingUsage("TRANSFER_DST and INDIRECT_BUFFER"),
        );
    }
    drop((metadata, module, layout));
    test.finish();
}

/// What a pipeline with `groups` after its own stages is refused for.
#[track_caller]
fn assert_groups_refused(
    test: &TestDevice,
    scene: &TriangleScene,
    groups: &[&[ShaderStage<'_>]],
    expected: PipelineError,
) {
    let made = scene.with_desc(
        test,
        |_| {},
        |desc| {
            let mut grouped = *desc;
            grouped.state.shader_groups = groups;
            test_pipelines::graphics(&grouped)
        },
    );
    assert_refused(made, expected);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_shader_groups_past_the_limit_or_unlike_the_pipeline() {
    let name = "refuses_shader_groups_past_the_limit_or_unlike_the_pipeline";
    let Some(test) = generated_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let vertex = test_module(&test.device, "vertex", VERTEX);
    let vertex_only = [ShaderStage::new(vk::ShaderStageFlags::VERTEX, &vertex)];
    let max = properties(&test).max_graphics_shader_group_count;
    // The pipeline's own stages are the first group, so `max` more are one
    // too many.
    let too_many: Vec<&[ShaderStage<'_>]> = vec![&vertex_only; max as usize];
    let over = PipelineError::Limit {
        what: "maxGraphicsShaderGroupCount",
        value: max + 1,
        max,
    };
    assert_groups_refused(&test, &scene, &too_many, over);
    assert_groups_refused(
        &test,
        &scene,
        &[&vertex_only],
        PipelineError::Invalid("every shader group has the pipeline's kinds of stage"),
    );
    let plain = scene.pipeline(&test, |_| {}).unwrap();
    scene.draw_with(&test, &plain, |recorder| {
        assert_refused(
            recorder.bind_pipeline_shader_group(&plain, 0),
            CommandError::Invalid("the group is one of the graphics pipeline's shader groups"),
        );
    });
    drop((plain, vertex, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn shader_groups_need_generated_commands() {
    let Some(test) = test_device("shader_groups_need_generated_commands") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let refusal = PipelineError::FeatureNotEnabled("deviceGeneratedCommands");
    assert_groups_refused(&test, &scene, &[&[]], refusal);
    drop(scene);
    test.finish();
}

/// A device with generated commands and graphics pipeline libraries.
fn library_device(name: &'static str) -> Option<TestDevice> {
    let extensions = [
        ash::nv::device_generated_commands::NAME,
        ash::ext::graphics_pipeline_library::NAME,
    ];
    let needed = ["deviceGeneratedCommands", "graphicsPipelineLibrary"];
    support_for(name, &extensions, &needed)?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(|f: vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT| {
        f.graphics_pipeline_library(true)
    });
    test_device_with(name, &request)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn pipeline_libraries_have_no_shader_groups() {
    let Some(test) = library_device("pipeline_libraries_have_no_shader_groups") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let made = scene.with_desc(
        &test,
        |_| {},
        |desc| {
            let mut grouped = *desc;
            let groups = [desc.state.stages];
            grouped.state.shader_groups = &groups;
            test_pipelines::library(&grouped, Part::PRE_RASTERIZATION_SHADERS)
        },
    );
    let expected = PipelineError::Invalid("pipeline libraries have no shader groups");
    assert_refused(made, expected);
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn pipeline_tokens_need_their_own_feature() {
    let name = "pipeline_tokens_need_their_own_feature";
    let extensions = [
        ash::nv::device_generated_commands::NAME,
        ash::nv::device_generated_commands_compute::NAME,
    ];
    let needed = ["deviceGeneratedCommands", "deviceGeneratedCompute"];
    if support_for(name, &extensions, &needed).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.extend(extensions);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(
        |f: vk::PhysicalDeviceDeviceGeneratedCommandsComputeFeaturesNV| {
            f.device_generated_compute(true)
        },
    );
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let tokens = [
        Token {
            kind: TokenKind::Pipeline,
            stream: 0,
            offset: 0,
        },
        dispatch_token(8),
    ];
    let desc = IndirectCommandsLayoutDesc {
        name: "pipelines",
        bind_point: vk::PipelineBindPoint::COMPUTE,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[24],
    };
    assert_refused(
        IndirectCommandsLayout::new(&test.device, &desc),
        CommandError::FeatureNotEnabled("deviceGeneratedComputePipelines"),
    );
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn ray_tracing_groups_arent_shader_groups() {
    let name = "ray_tracing_groups_arent_shader_groups";
    let mut request = ray_tracing_request();
    request
        .extensions
        .push(ash::nv::device_generated_commands::NAME);
    request
        .features
        .enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
            f.device_generated_commands(true)
        });
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let scene = Scene::new(&test);
    let bottom = scene.structure(Level::Bottom, BUILD, scene.triangle());
    let top = scene.structure(Level::Top, BUILD, scene.instance_geometry());
    let set = bindings(&test, &scene, &top);
    let modules = modules(&test);
    let traces = test_pipelines::ray_tracing(&desc(&set.layout, &stages(&modules))).unwrap();
    scene.run(|recorder| {
        assert_refused(
            recorder.bind_pipeline_shader_group(&traces, 0),
            CommandError::Invalid("the group is one of the graphics pipeline's shader groups"),
        );
    });
    drop((traces, modules, set, top, bottom, scene));
    test.finish();
}
