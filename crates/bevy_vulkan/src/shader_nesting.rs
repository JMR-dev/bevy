//! Limits on a parsed shader, so that neither naga nor a driver overflows a
//! stack on it. [`crate::shader_limits`] has those on its source.
//!
//! Drivers compile on the stack of whichever thread creates a pipeline, and
//! that of a Rust thread is 2 MiB. They inline every call, so functions count
//! once for each call here. Lavapipe (Mesa 26) was seen to use, in bytes:
//!
//! - 200 for each level blocks nest,
//! - 85 for each `if` or loop, even in a row, and
//! - 550 for each `return`, `break` or `continue` inside a block, since it
//!   moves the code after it into an `else`.
//!
//! A shader at all three limits took 840 KiB.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use naga::{Block, Handle, Module, Statement, Type, TypeInner};

/// How deep blocks can nest. Types can nest as deep: SPIR-V allows 255
/// structs.
const MAX_NESTING: usize = 255;

/// How many blocks and calls an entry point can have. An `if` has two blocks.
/// All of Bevy's PBR shaders together have some 2,000 branches.
const MAX_BLOCKS: usize = 16_384;

/// How many ways out of blocks a function can have, with those of any one
/// chain of calls it makes.
const MAX_EXITS: usize = 1024;

/// Refuses a module that nests or branches too much. It doesn't need to be
/// validated yet.
pub(crate) fn check_nesting(module: &Module) -> Result<(), String> {
    let types = deepest_type(module);
    let flow = control_flow(module);
    let limits = [
        (types, MAX_NESTING, "types nested in each other"),
        (flow.depth, MAX_NESTING, "blocks nested in each other"),
        (flow.blocks, MAX_BLOCKS, "blocks and calls"),
        (flow.exits, MAX_EXITS, "early returns and jumps"),
    ];
    match limits.iter().find(|(count, limit, _)| count > limit) {
        Some((_, limit, what)) => Err(format!("the shader has over {limit} {what}")),
        None => Ok(()),
    }
}

/// How many types the most deeply nested one is made of.
fn deepest_type(module: &Module) -> usize {
    let mut depths: Vec<usize> = Vec::with_capacity(module.types.len());
    for (_, ty) in module.types.iter() {
        // Validation refuses types made of later ones.
        let depth = |part: Handle<Type>| depths.get(part.index()).map_or(0, |d| d + 1);
        let deepest = match ty.inner {
            TypeInner::Struct { ref members, .. } => {
                members.iter().map(|member| depth(member.ty)).max()
            }
            TypeInner::Array { base, .. }
            | TypeInner::BindingArray { base, .. }
            | TypeInner::Pointer { base, .. } => Some(depth(base)),
            _ => None,
        };
        depths.push(deepest.unwrap_or(0));
    }
    depths.into_iter().max().unwrap_or(0)
}

/// What a function's control flow comes to with every call inlined.
#[derive(Clone, Copy, Default)]
struct ControlFlow {
    /// How deep its blocks nest.
    depth: usize,
    /// How many blocks and calls it has.
    blocks: usize,
    /// How many ways out of its blocks it has, with those of the called
    /// function that has the most.
    exits: usize,
}

/// The most of each that any function or entry point has.
fn control_flow(module: &Module) -> ControlFlow {
    let mut functions = Vec::with_capacity(module.functions.len());
    for (_, function) in module.functions.iter() {
        functions.push(control_flow_of(&function.body, &functions));
    }
    let entries = module.entry_points.iter();
    let entries: Vec<_> = entries
        .map(|entry| control_flow_of(&entry.function.body, &functions))
        .collect();
    let all = functions.iter().chain(&entries);
    all.fold(ControlFlow::default(), |most, flow| ControlFlow {
        depth: most.depth.max(flow.depth),
        blocks: most.blocks.max(flow.blocks),
        exits: most.exits.max(flow.exits),
    })
}

/// The control flow of `body`, given that of the functions it can call.
fn control_flow_of(body: &Block, functions: &[ControlFlow]) -> ControlFlow {
    let mut flow = ControlFlow::default();
    let mut called_exits = 0;
    let mut unread = vec![(body, 0)];
    while let Some((block, depth)) = unread.pop() {
        flow.depth = flow.depth.max(depth);
        for statement in block.iter() {
            if let Statement::Call { function, .. } = *statement {
                // Validation refuses calls to later functions.
                let called = functions.get(function.index()).copied();
                let called = called.unwrap_or_default();
                flow.depth = flow.depth.max(depth + 1 + called.depth);
                // Each call can double the count.
                flow.blocks = flow.blocks.saturating_add(called.blocks.saturating_add(1));
                called_exits = called_exits.max(called.exits);
            }
            flow.exits += usize::from(depth > 0 && is_exit(statement));
            let inner = blocks_in(statement);
            flow.blocks = flow.blocks.saturating_add(inner.len());
            unread.extend(inner.into_iter().map(|block| (block, depth + 1)));
        }
    }
    flow.exits += called_exits;
    flow
}

fn is_exit(statement: &Statement) -> bool {
    matches!(
        statement,
        Statement::Return { .. } | Statement::Break | Statement::Continue | Statement::Kill
    )
}

fn blocks_in(statement: &Statement) -> Vec<&Block> {
    match statement {
        Statement::Block(block) => vec![block],
        Statement::If { accept, reject, .. } => vec![accept, reject],
        Statement::Switch { cases, .. } => cases.iter().map(|case| &case.body).collect(),
        Statement::Loop {
            body, continuing, ..
        } => vec![body, continuing],
        _ => Vec::new(),
    }
}
