//! Device tests for the indirect commands layouts that are refused for
//! what their tokens hold, each with the exact error.

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::generated_device;
use super::{IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind};
use crate::commands::CommandError;
use crate::error::VulkanError;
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
