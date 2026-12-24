//! Rules for NVIDIA's indirect commands layouts: which tokens a layout
//! may hold, in what order, and where their inputs sit in the streams. No
//! Vulkan calls.

use ash::vk;
use ash::vk::IndirectCommandsTokenTypeNV as Kind;

use crate::commands::CommandError;

/// The `VkPhysicalDeviceDeviceGeneratedCommandsPropertiesNV` limits a
/// layout must meet.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GeneratedLimits {
    pub max_tokens: u32,
    pub max_streams: u32,
    pub max_token_offset: u32,
    pub max_stride: u32,
    /// `minIndirectCommandsBufferOffsetAlignment`.
    pub min_alignment: u32,
}

impl GeneratedLimits {
    pub fn of(properties: &vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV<'_>) -> Self {
        Self {
            max_tokens: properties.max_indirect_commands_token_count,
            max_streams: properties.max_indirect_commands_stream_count,
            max_token_offset: properties.max_indirect_commands_token_offset,
            max_stride: properties.max_indirect_commands_stream_stride,
            min_alignment: properties.min_indirect_commands_buffer_offset_alignment,
        }
    }
}

/// A token's place in the streams, and how many bytes its input takes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TokenShape {
    pub kind: Kind,
    pub stream: u32,
    pub offset: u32,
    pub size: u32,
}

/// The bytes a token of `kind` reads per sequence; `push_size` for push
/// constants.
pub(crate) fn input_size(kind: Kind, push_size: u32) -> u32 {
    match kind {
        Kind::SHADER_GROUP | Kind::STATE_FLAGS => 4,
        Kind::INDEX_BUFFER | Kind::VERTEX_BUFFER | Kind::DRAW => 16,
        Kind::DRAW_INDEXED => 20,
        Kind::DRAW_TASKS | Kind::PIPELINE => 8,
        Kind::DRAW_MESH_TASKS | Kind::DISPATCH => 12,
        _ => push_size,
    }
}

/// The alignment a token's input needs: 8 for inputs holding addresses.
fn scalar_alignment(kind: Kind) -> u32 {
    match kind {
        Kind::INDEX_BUFFER | Kind::VERTEX_BUFFER | Kind::PIPELINE => 8,
        _ => 4,
    }
}

fn is_action(kind: Kind) -> bool {
    [
        Kind::DRAW,
        Kind::DRAW_INDEXED,
        Kind::DRAW_TASKS,
        Kind::DRAW_MESH_TASKS,
        Kind::DISPATCH,
    ]
    .contains(&kind)
}

/// Whether `kind` may appear in a layout for `bind_point`.
fn allowed(bind_point: vk::PipelineBindPoint, kind: Kind) -> bool {
    let compute = [Kind::PIPELINE, Kind::PUSH_CONSTANT, Kind::DISPATCH].contains(&kind);
    match bind_point {
        vk::PipelineBindPoint::COMPUTE => compute,
        vk::PipelineBindPoint::GRAPHICS => kind == Kind::PUSH_CONSTANT || !compute,
        _ => false,
    }
}

/// Checks a layout's tokens and stream strides against the extension's
/// rules and `limits`.
pub(crate) fn check_layout(
    bind_point: vk::PipelineBindPoint,
    tokens: &[TokenShape],
    strides: &[u32],
    limits: &GeneratedLimits,
) -> Result<(), CommandError> {
    check_counts(tokens, strides, limits)?;
    check_order(bind_point, tokens)?;
    tokens
        .iter()
        .try_for_each(|token| check_token(token, strides, limits))
}

fn check_counts(
    tokens: &[TokenShape],
    strides: &[u32],
    limits: &GeneratedLimits,
) -> Result<(), CommandError> {
    if tokens.is_empty() || strides.is_empty() {
        return Err(CommandError::Invalid("a layout has tokens and streams"));
    }
    over_limit(
        "maxIndirectCommandsTokenCount",
        tokens.len(),
        limits.max_tokens,
    )?;
    over_limit(
        "maxIndirectCommandsStreamCount",
        strides.len(),
        limits.max_streams,
    )?;
    for &stride in strides {
        if stride == 0 {
            return Err(CommandError::Invalid("stream strides aren't 0"));
        }
        over_limit(
            "maxIndirectCommandsStreamStride",
            stride as usize,
            limits.max_stride,
        )?;
    }
    Ok(())
}

fn over_limit(what: &'static str, value: usize, max: u32) -> Result<(), CommandError> {
    let value = u32::try_from(value).unwrap_or(u32::MAX);
    if value > max {
        return Err(CommandError::OverLimit { what, value, max });
    }
    Ok(())
}

/// One action, last; shader group and pipeline tokens first and once;
/// state flags once; each token allowed at the bind point.
fn check_order(
    bind_point: vk::PipelineBindPoint,
    tokens: &[TokenShape],
) -> Result<(), CommandError> {
    if tokens.iter().any(|token| !allowed(bind_point, token.kind)) {
        return Err(CommandError::Invalid(
            "each token suits the layout's bind point",
        ));
    }
    let actions = tokens.iter().filter(|token| is_action(token.kind)).count();
    let last_is_action = tokens.last().is_some_and(|token| is_action(token.kind));
    if actions != 1 || !last_is_action {
        return Err(CommandError::Invalid(
            "a layout ends in its one action token",
        ));
    }
    for kind in [Kind::SHADER_GROUP, Kind::PIPELINE] {
        let found = tokens.iter().filter(|token| token.kind == kind).count();
        if found > 1 || (found == 1 && tokens[0].kind != kind) {
            return Err(CommandError::Invalid(
                "shader group and pipeline tokens come first, once",
            ));
        }
    }
    let flags = tokens
        .iter()
        .filter(|token| token.kind == Kind::STATE_FLAGS)
        .count();
    if flags > 1 {
        return Err(CommandError::Invalid("a layout has one state flags token"));
    }
    Ok(())
}

fn check_token(
    token: &TokenShape,
    strides: &[u32],
    limits: &GeneratedLimits,
) -> Result<(), CommandError> {
    let Some(&stride) = strides.get(token.stream as usize) else {
        return Err(CommandError::Invalid(
            "a token's stream is one of the layout's",
        ));
    };
    over_limit(
        "maxIndirectCommandsTokenOffset",
        token.offset as usize,
        limits.max_token_offset,
    )?;
    let alignment = scalar_alignment(token.kind).min(limits.min_alignment.max(1));
    if !token.offset.is_multiple_of(alignment) {
        return Err(CommandError::Misaligned(
            "token offsets meet their input's alignment",
        ));
    }
    if u64::from(token.offset) + u64::from(token.size) > u64::from(stride) {
        return Err(CommandError::Invalid(
            "a token's input fits its stream's stride",
        ));
    }
    if !stride.is_multiple_of(alignment) {
        return Err(CommandError::Misaligned(
            "stream strides meet their inputs' alignment",
        ));
    }
    Ok(())
}

/// Checks a layout's `usage` has only defined bits.
pub(crate) fn check_usage(
    usage: vk::IndirectCommandsLayoutUsageFlagsNV,
) -> Result<(), CommandError> {
    use vk::IndirectCommandsLayoutUsageFlagsNV as F;
    let known = F::EXPLICIT_PREPROCESS | F::INDEXED_SEQUENCES | F::UNORDERED_SEQUENCES;
    if !known.contains(usage) {
        return Err(CommandError::Invalid("layout usages are ones known here"));
    }
    Ok(())
}

/// Checks a state flags token sets some state, and only defined ones.
pub(crate) fn check_state_flags(flags: vk::IndirectStateFlagsNV) -> Result<(), CommandError> {
    if flags.is_empty() {
        return Err(CommandError::Invalid("a state flags token sets some state"));
    }
    if !vk::IndirectStateFlagsNV::FLAG_FRONTFACE.contains(flags) {
        return Err(CommandError::Invalid("state flags are ones known here"));
    }
    Ok(())
}

/// Checks the index types an index buffer token maps values to; `bytes` is
/// whether `indexTypeUint8` is on.
pub(crate) fn check_index_types(types: &[vk::IndexType], bytes: bool) -> Result<(), CommandError> {
    types.iter().try_for_each(|&ty| match ty {
        vk::IndexType::UINT16 | vk::IndexType::UINT32 => Ok(()),
        vk::IndexType::UINT8_KHR if bytes => Ok(()),
        vk::IndexType::UINT8_KHR => Err(CommandError::FeatureNotEnabled("indexTypeUint8")),
        _ => Err(CommandError::Invalid("mapped index types hold indices")),
    })
}
