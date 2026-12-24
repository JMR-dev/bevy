//! Device tests for the pipelines an indirect commands layout refuses,
//! each with the exact error.

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::compute_device_tests::{
    compute_device, dispatch_token, indirect_scale, layout_of, push_token,
};
use super::device_tests::draw_layout;
use super::{IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind};
use crate::commands::CommandError;
use crate::pipeline::compute_tests::{scale_layout, COMPUTE, SCALE};
use crate::pipeline::test_modules::test_module;
use crate::pipeline::test_pipelines;
use crate::pipeline::triangle_scene::TriangleScene;
use crate::pipeline::{ComputePipelineDesc, ShaderStage};
use crate::test_fixture::assert_refused;

#[test]
#[ignore = "needs a Vulkan device"]
fn memory_requirements_need_a_pipeline_the_layout_can_run() {
    let name = "memory_requirements_need_a_pipeline_the_layout_can_run";
    let Some(test) = compute_device(name) else {
        return;
    };
    let scene = TriangleScene::new(&test);
    let graphics = scene.pipeline(&test, |_| {}).unwrap();
    let (_layouts, layout) = scale_layout(&test);
    let module = test_module(&test.device, "scale", SCALE);
    let desc = ComputePipelineDesc::new("plain scale", &layout, ShaderStage::new(COMPUTE, &module));
    let compute = test_pipelines::compute(&desc).unwrap();
    let draws = draw_layout(&test, Usage::empty()).unwrap();
    let dispatches = layout_of(&test, &[dispatch_token(0)], 12);
    let grouped_tokens = [
        Token {
            kind: TokenKind::ShaderGroup,
            stream: 0,
            offset: 0,
        },
        Token {
            kind: TokenKind::Draw,
            stream: 0,
            offset: 4,
        },
    ];
    let grouped = IndirectCommandsLayout::new(
        &test.device,
        &IndirectCommandsLayoutDesc {
            name: "grouped draw",
            bind_point: vk::PipelineBindPoint::GRAPHICS,
            usage: Usage::empty(),
            tokens: &grouped_tokens,
            strides: &[20],
        },
    )
    .unwrap();
    let cases = [
        (
            &draws,
            &compute,
            "the pipeline's bind point is the layout's",
        ),
        (
            &dispatches,
            &graphics,
            "the pipeline's bind point is the layout's",
        ),
        (
            &dispatches,
            &compute,
            "generated dispatches need a pipeline made with metadata",
        ),
        (
            &grouped,
            &graphics,
            "shader group tokens need a pipeline made with shader groups",
        ),
    ];
    for (generated, pipeline, why) in cases {
        assert_refused(
            generated.memory_requirements(Some(pipeline), 1),
            CommandError::Invalid(why),
        );
    }
    drop((grouped, dispatches, draws, compute, module, layout));
    drop((graphics, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn push_tokens_need_a_pipeline_made_with_their_layout() {
    let name = "push_tokens_need_a_pipeline_made_with_their_layout";
    let Some(test) = compute_device(name) else {
        return;
    };
    let (_layouts, layout) = scale_layout(&test);
    let (_other_layouts, other) = scale_layout(&test);
    let (pipeline, metadata) = indirect_scale(&test, &layout);
    let pushing = |layout| layout_of(&test, &[push_token(layout, 0), dispatch_token(4)], 16);
    let (own, foreign) = (pushing(&layout), pushing(&other));
    let allowed = own.memory_requirements(Some(&pipeline), 1);
    assert!(allowed.is_ok(), "{allowed:?}");
    assert_refused(
        foreign.memory_requirements(Some(&pipeline), 1),
        CommandError::Invalid("the pipeline's layout is the one push constant tokens name"),
    );
    drop((own, foreign, pipeline, metadata, layout, other));
    test.finish();
}
