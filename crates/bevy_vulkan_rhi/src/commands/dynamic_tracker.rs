//! Which dynamic state a list has set, checked against the bound graphics
//! pipeline or shader objects at each draw, following Vulkan's rules:
//! binding a pipeline forgets the values of state it makes static, state
//! set after binding must be dynamic in the pipeline, and a draw needs
//! every dynamic state the pipeline declares. Shader objects make all
//! state dynamic, so binding them forgets nothing.

use alloc::vec::Vec;

use ash::vk::DynamicState;

use super::CommandError;

/// What graphics work a draw would use.
#[derive(Debug)]
enum Bound {
    /// A pipeline with these dynamic states.
    Pipeline(Vec<DynamicState>),
    /// Shader objects that read these states.
    Shaders(Vec<DynamicState>),
}

/// Dynamic state in one list.
#[derive(Debug, Default)]
pub struct DynamicTracker {
    /// What's bound, once anything is.
    bound: Option<Bound>,
    /// States whose values are set.
    valid: Vec<DynamicState>,
    /// States set since the last bind.
    since_bind: Vec<DynamicState>,
    /// Counts set with the viewport and scissor counts.
    viewports: Option<u32>,
    scissors: Option<u32>,
}

impl DynamicTracker {
    /// Graphics shader objects that read `needed` states are bound.
    pub fn bind_shaders(&mut self, needed: &[DynamicState]) {
        self.since_bind.clear();
        self.bound = Some(Bound::Shaders(needed.to_vec()));
    }

    /// A graphics pipeline with `dynamic` states is bound.
    pub fn bind(&mut self, dynamic: &[DynamicState]) {
        self.valid.retain(|state| dynamic.contains(state));
        self.since_bind.clear();
        self.bound = Some(Bound::Pipeline(dynamic.to_vec()));
    }

    /// `state` is set. Setting the vertex input also gives the binding
    /// strides values, for later pipelines, without setting them as state
    /// the bound pipeline, which can't have both, must keep dynamic.
    pub fn set(&mut self, state: DynamicState) {
        self.give_value(state);
        if !self.since_bind.contains(&state) {
            self.since_bind.push(state);
        }
        if state == DynamicState::VERTEX_INPUT_EXT {
            self.give_value(DynamicState::VERTEX_INPUT_BINDING_STRIDE);
        }
    }

    fn give_value(&mut self, state: DynamicState) {
        if !self.valid.contains(&state) {
            self.valid.push(state);
        }
    }

    /// The viewports and their count are set.
    pub fn set_viewport_count(&mut self, count: u32) {
        self.set(DynamicState::VIEWPORT_WITH_COUNT);
        self.viewports = Some(count);
    }

    /// The scissors and their count are set.
    pub fn set_scissor_count(&mut self, count: u32) {
        self.set(DynamicState::SCISSOR_WITH_COUNT);
        self.scissors = Some(count);
    }

    /// Checks a draw may run with the state set.
    pub fn check_draw(&self) -> Result<(), CommandError> {
        let (needed, all_dynamic) = match &self.bound {
            None => {
                return Err(CommandError::Invalid(
                    "draws need a bound graphics pipeline or shader objects",
                ))
            }
            Some(Bound::Pipeline(dynamic)) => (dynamic, false),
            Some(Bound::Shaders(needed)) => (needed, true),
        };
        if let Some(state) = needed.iter().find(|state| !self.valid.contains(state)) {
            return Err(CommandError::DynamicStateUnset(*state));
        }
        if !all_dynamic
            && let Some(state) = self.since_bind.iter().find(|state| !needed.contains(state))
        {
            return Err(CommandError::DynamicStateStatic(*state));
        }
        let counted = needed.contains(&DynamicState::VIEWPORT_WITH_COUNT)
            && needed.contains(&DynamicState::SCISSOR_WITH_COUNT);
        if counted && self.viewports != self.scissors {
            return Err(CommandError::Invalid(
                "as many scissors as viewports are set",
            ));
        }
        Ok(())
    }
}
