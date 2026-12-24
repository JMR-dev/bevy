//! Device tests for the indirect commands layouts that are refused for
//! what their tokens hold, each with the exact error.

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::generated_device;
use super::{IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind};
use crate::commands::CommandError;
use crate::descriptor::{DescriptorError, PipelineLayout};
use crate::error::VulkanError;
use crate::test_fixture::assert_refused;
use crate::test_support::TestDevice;

/// Why a graphics layout of `kind` in front of a draw is refused.
fn refusal(test: &TestDevice, kind: TokenKind<'_>) -> CommandError {
    let tokens = [
        Token {
            kind,
            stream: 0,
            offset: 0,
        },
        Token {
            kind: TokenKind::Draw,
            stream: 1,
            offset: 0,
        },
    ];
    let desc = IndirectCommandsLayoutDesc {
        name: "refused",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[16, 16],
    };
    match IndirectCommandsLayout::new(&test.device, &desc) {
        Err(VulkanError::Command(error)) => error,
        other => panic!("{kind:?} gave {other:?}"),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_state_flags_tokens_that_set_nothing() {
    let Some(test) = generated_device("refuses_state_flags_tokens_that_set_nothing") else {
        return;
    };
    let nothing = TokenKind::StateFlags(vk::IndirectStateFlagsNV::empty());
    let error = refusal(&test, nothing);
    assert!(
        matches!(
            error,
            CommandError::Invalid("a state flags token sets some state")
        ),
        "{error:?}"
    );
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_tokens_whose_contents_break_a_rule() {
    let Some(test) = generated_device("refuses_tokens_whose_contents_break_a_rule") else {
        return;
    };
    let unmatched = TokenKind::IndexBuffer {
        index_types: &[vk::IndexType::UINT16, vk::IndexType::UINT32],
        values: &[57],
    };
    let error = refusal(&test, unmatched);
    assert!(
        matches!(
            error,
            CommandError::Invalid("each mapped index type has one value")
        ),
        "{error:?}"
    );
    let bindings = test.device.limits().max_vertex_input_bindings;
    let past_bindings = TokenKind::VertexBuffer {
        binding: bindings,
        dynamic_stride: false,
    };
    let error = refusal(&test, past_bindings);
    assert!(
        matches!(
            error,
            CommandError::OverLimit { what: "maxVertexInputBindings", value, max }
                if value == bindings && max == bindings - 1
        ),
        "{error:?}"
    );
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn push_tokens_stay_in_their_layouts_ranges() {
    let Some(test) = generated_device("push_tokens_stay_in_their_layouts_ranges") else {
        return;
    };
    let stages = vk::ShaderStageFlags::VERTEX;
    let range = vk::PushConstantRange {
        stage_flags: stages,
        offset: 0,
        size: 8,
    };
    let layout = PipelineLayout::new(&test.device, "push", &[], &[range]).unwrap();
    let tokens = [
        Token {
            kind: TokenKind::PushConstant {
                layout: &layout,
                stages,
                offset: 4,
                size: 8,
            },
            stream: 0,
            offset: 0,
        },
        Token {
            kind: TokenKind::Draw,
            stream: 0,
            offset: 8,
        },
    ];
    let desc = IndirectCommandsLayoutDesc {
        name: "past the range",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[24],
    };
    let made = IndirectCommandsLayout::new(&test.device, &desc);
    assert!(
        matches!(
            made,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(
                "each pushed stage needs a range holding the whole push"
            )))
        ),
        "{made:?}"
    );
    drop(layout);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_values_and_tokens_the_device_doesnt_know() {
    let Some(test) = generated_device("refuses_values_and_tokens_the_device_doesnt_know") else {
        return;
    };
    let state = TokenKind::StateFlags(vk::IndirectStateFlagsNV::from_raw(1 << 6));
    let error = refusal(&test, state);
    assert!(
        matches!(
            error,
            CommandError::Invalid("state flags are ones known here")
        ),
        "{error:?}"
    );
    let bytes = TokenKind::IndexBuffer {
        index_types: &[vk::IndexType::UINT8_KHR],
        values: &[57],
    };
    let error = refusal(&test, bytes);
    assert!(
        matches!(error, CommandError::FeatureNotEnabled("indexTypeUint8")),
        "{error:?}"
    );
    let layout = |usage, kind| {
        let tokens = [Token {
            kind,
            stream: 0,
            offset: 0,
        }];
        let desc = IndirectCommandsLayoutDesc {
            name: "refused",
            bind_point: vk::PipelineBindPoint::GRAPHICS,
            usage,
            tokens: &tokens,
            strides: &[16],
        };
        IndirectCommandsLayout::new(&test.device, &desc)
    };
    assert_refused(
        layout(Usage::from_raw(1 << 7), TokenKind::Draw),
        CommandError::Invalid("layout usages are ones known here"),
    );
    assert_refused(
        layout(Usage::empty(), TokenKind::DrawMeshTasks),
        CommandError::NeedsExtension("VK_EXT_mesh_shader"),
    );
    test.finish();
}
