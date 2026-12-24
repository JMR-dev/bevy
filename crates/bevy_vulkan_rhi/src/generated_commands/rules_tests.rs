//! Unit tests for the indirect commands layout rules.

use ash::vk;
use ash::vk::IndirectCommandsTokenTypeNV as Kind;
use ash::vk::PipelineBindPoint as Bind;

use super::rules::{
    check_index_types, check_layout, check_state_flags, check_usage, input_size, GeneratedLimits,
    TokenShape,
};
use crate::commands::CommandError;

/// NVIDIA's limits, but for the 16-byte stride cap and 4-byte alignment.
const LIMITS: GeneratedLimits = GeneratedLimits {
    max_tokens: 4,
    max_streams: 2,
    max_token_offset: 2047,
    max_stride: 64,
    min_alignment: 4,
};

fn token(kind: Kind, stream: u32, offset: u32) -> TokenShape {
    TokenShape {
        kind,
        stream,
        offset,
        size: input_size(kind, 8),
    }
}

fn check(bind: Bind, tokens: &[TokenShape], strides: &[u32]) -> Result<(), CommandError> {
    check_layout(bind, tokens, strides, &LIMITS)
}

#[test]
fn inputs_are_their_command_structs() {
    use core::mem::size_of;
    let sizes = [
        (
            Kind::SHADER_GROUP,
            size_of::<vk::BindShaderGroupIndirectCommandNV>(),
        ),
        (
            Kind::STATE_FLAGS,
            size_of::<vk::SetStateFlagsIndirectCommandNV>(),
        ),
        (
            Kind::INDEX_BUFFER,
            size_of::<vk::BindIndexBufferIndirectCommandNV>(),
        ),
        (
            Kind::VERTEX_BUFFER,
            size_of::<vk::BindVertexBufferIndirectCommandNV>(),
        ),
        (
            Kind::DRAW_INDEXED,
            size_of::<vk::DrawIndexedIndirectCommand>(),
        ),
        (Kind::DRAW, size_of::<vk::DrawIndirectCommand>()),
        (
            Kind::DRAW_TASKS,
            size_of::<vk::DrawMeshTasksIndirectCommandNV>(),
        ),
        (
            Kind::DRAW_MESH_TASKS,
            size_of::<vk::DrawMeshTasksIndirectCommandEXT>(),
        ),
        (
            Kind::PIPELINE,
            size_of::<vk::BindPipelineIndirectCommandNV>(),
        ),
        (Kind::DISPATCH, size_of::<vk::DispatchIndirectCommand>()),
    ];
    for (kind, size) in sizes {
        assert_eq!(input_size(kind, 0) as usize, size, "{kind:?}");
    }
    assert_eq!(input_size(Kind::PUSH_CONSTANT, 12), 12);
}

#[test]
fn a_layout_ends_in_one_action_for_its_bind_point() {
    let draw = [token(Kind::PUSH_CONSTANT, 0, 0), token(Kind::DRAW, 0, 8)];
    assert!(check(Bind::GRAPHICS, &draw, &[24]).is_ok());
    let dispatch = [token(Kind::PIPELINE, 0, 0), token(Kind::DISPATCH, 0, 8)];
    assert!(check(Bind::COMPUTE, &dispatch, &[20]).is_ok());
    let bad = [
        (Bind::GRAPHICS, vec![token(Kind::PUSH_CONSTANT, 0, 0)]),
        (
            Bind::GRAPHICS,
            vec![token(Kind::DRAW, 0, 0), token(Kind::DRAW, 0, 16)],
        ),
        (
            Bind::GRAPHICS,
            vec![token(Kind::DRAW, 0, 0), token(Kind::PUSH_CONSTANT, 0, 16)],
        ),
        (Bind::GRAPHICS, vec![token(Kind::DISPATCH, 0, 0)]),
        (Bind::COMPUTE, vec![token(Kind::DRAW, 0, 0)]),
        (
            Bind::COMPUTE,
            vec![token(Kind::STATE_FLAGS, 0, 0), token(Kind::DISPATCH, 0, 4)],
        ),
        (
            Bind::GRAPHICS,
            vec![token(Kind::PIPELINE, 0, 0), token(Kind::DRAW, 0, 8)],
        ),
        (Bind::RAY_TRACING_KHR, vec![token(Kind::DISPATCH, 0, 0)]),
        (Bind::GRAPHICS, vec![]),
    ];
    for (bind, tokens) in bad {
        assert!(
            matches!(check(bind, &tokens, &[32]), Err(CommandError::Invalid(_))),
            "{bind:?} {tokens:?}"
        );
    }
}

#[test]
fn binding_tokens_come_first_and_once() {
    let group = [
        token(Kind::SHADER_GROUP, 0, 0),
        token(Kind::STATE_FLAGS, 0, 4),
        token(Kind::DRAW, 0, 8),
    ];
    assert!(check(Bind::GRAPHICS, &group, &[24]).is_ok());
    let bad = [
        (
            Bind::GRAPHICS,
            [Kind::STATE_FLAGS, Kind::SHADER_GROUP, Kind::DRAW],
        ),
        (
            Bind::GRAPHICS,
            [Kind::SHADER_GROUP, Kind::SHADER_GROUP, Kind::DRAW],
        ),
        (
            Bind::GRAPHICS,
            [Kind::STATE_FLAGS, Kind::STATE_FLAGS, Kind::DRAW],
        ),
        (
            Bind::COMPUTE,
            [Kind::PUSH_CONSTANT, Kind::PIPELINE, Kind::DISPATCH],
        ),
        (
            Bind::COMPUTE,
            [Kind::PIPELINE, Kind::PIPELINE, Kind::DISPATCH],
        ),
    ];
    for (bind, kinds) in bad {
        let tokens: Vec<_> = kinds.iter().map(|&kind| token(kind, 0, 0)).collect();
        assert!(
            matches!(check(bind, &tokens, &[64]), Err(CommandError::Invalid(_))),
            "{kinds:?}"
        );
    }
}

#[test]
fn tokens_fit_their_streams() {
    let two_streams = [token(Kind::VERTEX_BUFFER, 1, 0), token(Kind::DRAW, 0, 0)];
    assert!(check(Bind::GRAPHICS, &two_streams, &[16, 16]).is_ok());
    let past_stride = [token(Kind::DRAW, 0, 4)];
    let no_stream = [token(Kind::DRAW, 2, 0)];
    for (tokens, strides) in [
        (&past_stride[..], &[16_u32][..]),
        (&no_stream[..], &[16, 16][..]),
        (&two_streams[..], &[16, 0][..]),
        (&past_stride[..], &[][..]),
    ] {
        assert!(
            matches!(
                check(Bind::GRAPHICS, tokens, strides),
                Err(CommandError::Invalid(_))
            ),
            "{tokens:?} {strides:?}"
        );
    }
}

#[test]
fn counts_strides_and_offsets_stay_in_limits() {
    let draw = [token(Kind::DRAW, 0, 0)];
    let five: Vec<_> = (0..4)
        .map(|index| token(Kind::PUSH_CONSTANT, 0, index * 8))
        .chain([token(Kind::DRAW, 0, 32)])
        .collect();
    let far = [token(Kind::DRAW, 0, 2048)];
    for (tokens, strides) in [
        (&draw[..], &[68_u32][..]),
        (&draw[..], &[16, 16, 16][..]),
        (&five[..], &[64][..]),
        (&far[..], &[64][..]),
    ] {
        assert!(
            matches!(
                check(Bind::GRAPHICS, tokens, strides),
                Err(CommandError::OverLimit { .. })
            ),
            "{tokens:?} {strides:?}"
        );
    }
}

#[test]
fn strides_keep_every_input_aligned() {
    let draw = [token(Kind::DRAW, 0, 0)];
    let vertices = [token(Kind::VERTEX_BUFFER, 0, 0), token(Kind::DRAW, 0, 16)];
    let strict = GeneratedLimits {
        min_alignment: 8,
        ..LIMITS
    };
    assert!(check_layout(Bind::GRAPHICS, &draw, &[20], &strict).is_ok());
    assert!(check_layout(Bind::GRAPHICS, &vertices, &[40], &strict).is_ok());
    for (tokens, stride) in [(&draw[..], 17), (&vertices[..], 36)] {
        let result = check_layout(Bind::GRAPHICS, tokens, &[stride], &strict);
        assert!(
            matches!(
                result,
                Err(CommandError::Misaligned(
                    "stream strides meet their inputs' alignment"
                ))
            ),
            "{stride}: {result:?}"
        );
    }
}

#[test]
fn offsets_meet_the_lesser_alignment() {
    let loose = GeneratedLimits {
        min_alignment: 16,
        ..LIMITS
    };
    let at_four = [token(Kind::PUSH_CONSTANT, 0, 4), token(Kind::DRAW, 0, 12)];
    assert!(check_layout(Bind::GRAPHICS, &at_four, &[32], &loose).is_ok());
    let vertex_at_four = [token(Kind::VERTEX_BUFFER, 0, 4), token(Kind::DRAW, 0, 20)];
    let strict = GeneratedLimits {
        min_alignment: 8,
        ..LIMITS
    };
    assert!(matches!(
        check_layout(Bind::GRAPHICS, &vertex_at_four, &[40], &strict),
        Err(CommandError::Misaligned(_))
    ));
    assert!(check_layout(Bind::GRAPHICS, &vertex_at_four, &[40], &LIMITS).is_ok());
    let odd = [token(Kind::DRAW, 0, 2)];
    assert!(matches!(
        check(Bind::GRAPHICS, &odd, &[20]),
        Err(CommandError::Misaligned(_))
    ));
}

#[test]
fn each_limit_is_refused_by_name_one_past_it() {
    let draw = [token(Kind::DRAW, 0, 0)];
    let pushes = |count: u32| -> Vec<TokenShape> {
        (0..count)
            .map(|index| token(Kind::PUSH_CONSTANT, 0, index * 8))
            .chain([token(Kind::DRAW, 0, count * 8)])
            .collect()
    };
    let near = GeneratedLimits {
        max_token_offset: 16,
        ..LIMITS
    };
    let at = |offset| [token(Kind::DRAW, 0, offset)];
    let limit = |tokens: &[TokenShape], strides: &[u32]| match check_layout(
        Bind::GRAPHICS,
        tokens,
        strides,
        &near,
    ) {
        Ok(()) => None,
        Err(CommandError::OverLimit { what, value, max }) => Some((what, value, max)),
        Err(other) => panic!("{other:?}"),
    };
    assert_eq!(limit(&pushes(2), &[64]), None);
    assert_eq!(limit(&draw, &[64, 64]), None);
    assert_eq!(limit(&at(16), &[64]), None);
    assert_eq!(
        limit(&pushes(4), &[64]),
        Some(("maxIndirectCommandsTokenCount", 5, 4))
    );
    assert_eq!(
        limit(&draw, &[64; 3]),
        Some(("maxIndirectCommandsStreamCount", 3, 2))
    );
    assert_eq!(
        limit(&draw, &[64, 65]),
        Some(("maxIndirectCommandsStreamStride", 65, 64))
    );
    assert_eq!(
        limit(&at(17), &[64]),
        Some(("maxIndirectCommandsTokenOffset", 17, 16))
    );
}

#[test]
fn empty_layouts_and_strides_are_refused_by_name() {
    let draw = [token(Kind::DRAW, 0, 0)];
    let why = |tokens: &[TokenShape], strides: &[u32]| match check(Bind::GRAPHICS, tokens, strides)
    {
        Err(CommandError::Invalid(why)) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(why(&[], &[16]), "a layout has tokens and streams");
    assert_eq!(why(&draw, &[]), "a layout has tokens and streams");
    // No token reads the second stream.
    assert_eq!(why(&draw, &[16, 0]), "stream strides aren't 0");
}

#[test]
fn layout_usages_are_defined_ones() {
    use vk::IndirectCommandsLayoutUsageFlagsNV as Usage;
    let all = Usage::EXPLICIT_PREPROCESS | Usage::INDEXED_SEQUENCES | Usage::UNORDERED_SEQUENCES;
    assert!(check_usage(Usage::empty()).is_ok());
    assert!(check_usage(all).is_ok());
    let undefined = check_usage(all | Usage::from_raw(1 << 7));
    assert!(
        matches!(
            undefined,
            Err(CommandError::Invalid("layout usages are ones known here"))
        ),
        "{undefined:?}"
    );
}

#[test]
fn state_flags_tokens_set_the_front_face() {
    use vk::IndirectStateFlagsNV as Flags;
    assert!(check_state_flags(Flags::FLAG_FRONTFACE).is_ok());
    let nothing = check_state_flags(Flags::empty());
    assert!(
        matches!(
            nothing,
            Err(CommandError::Invalid("a state flags token sets some state"))
        ),
        "{nothing:?}"
    );
    let undefined = check_state_flags(Flags::FLAG_FRONTFACE | Flags::from_raw(1 << 6));
    assert!(
        matches!(
            undefined,
            Err(CommandError::Invalid("state flags are ones known here"))
        ),
        "{undefined:?}"
    );
}

#[test]
fn mapped_index_types_hold_indices() {
    use vk::IndexType as Type;
    let both = [Type::UINT16, Type::UINT32];
    assert!(check_index_types(&[], false).is_ok());
    assert!(check_index_types(&both, false).is_ok());
    assert!(check_index_types(&[Type::UINT8_KHR], true).is_ok());
    let bytes = check_index_types(&[Type::UINT16, Type::UINT8_KHR], false);
    assert!(
        matches!(
            bytes,
            Err(CommandError::FeatureNotEnabled("indexTypeUint8"))
        ),
        "{bytes:?}"
    );
    for wrong in [Type::NONE_KHR, Type::from_raw(7)] {
        let refused = check_index_types(&[Type::UINT32, wrong], true);
        assert!(
            matches!(
                refused,
                Err(CommandError::Invalid("mapped index types hold indices"))
            ),
            "{wrong:?} gave {refused:?}"
        );
    }
}
