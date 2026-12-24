//! Which dynamic state a list has set, checked against the bound graphics
//! pipeline or shader objects at each draw, following Vulkan's rules:
//! binding a pipeline forgets the values of state it makes static, state
//! set after binding must be dynamic in the pipeline, and a draw needs
//! every dynamic state the pipeline declares. Shader objects make all
//! state dynamic, so binding them forgets nothing.

use alloc::vec::Vec;

use ash::vk::{DynamicState, PrimitiveTopology};

use super::CommandError;

/// State that a draw reads only if it rasterizes.
const READ_WITHOUT_DISCARD: &[DynamicState] = &[
    DynamicState::ALPHA_TO_COVERAGE_ENABLE_EXT,
    DynamicState::ALPHA_TO_ONE_ENABLE_EXT,
    DynamicState::ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT,
    DynamicState::BLEND_CONSTANTS,
    DynamicState::COLOR_BLEND_ADVANCED_EXT,
    DynamicState::COLOR_BLEND_ENABLE_EXT,
    DynamicState::COLOR_BLEND_EQUATION_EXT,
    DynamicState::COLOR_WRITE_ENABLE_EXT,
    DynamicState::COLOR_WRITE_MASK_EXT,
    DynamicState::CONSERVATIVE_RASTERIZATION_MODE_EXT,
    DynamicState::COVERAGE_MODULATION_MODE_NV,
    DynamicState::COVERAGE_MODULATION_TABLE_ENABLE_NV,
    DynamicState::COVERAGE_MODULATION_TABLE_NV,
    DynamicState::COVERAGE_REDUCTION_MODE_NV,
    DynamicState::COVERAGE_TO_COLOR_ENABLE_NV,
    DynamicState::COVERAGE_TO_COLOR_LOCATION_NV,
    DynamicState::CULL_MODE,
    DynamicState::DEPTH_BIAS,
    DynamicState::DEPTH_BIAS_ENABLE,
    DynamicState::DEPTH_BOUNDS,
    DynamicState::DEPTH_BOUNDS_TEST_ENABLE,
    DynamicState::DEPTH_CLAMP_ENABLE_EXT,
    DynamicState::DEPTH_COMPARE_OP,
    DynamicState::DEPTH_TEST_ENABLE,
    DynamicState::DEPTH_WRITE_ENABLE,
    DynamicState::DISCARD_RECTANGLE_ENABLE_EXT,
    DynamicState::DISCARD_RECTANGLE_EXT,
    DynamicState::DISCARD_RECTANGLE_MODE_EXT,
    DynamicState::EXTRA_PRIMITIVE_OVERESTIMATION_SIZE_EXT,
    DynamicState::FRAGMENT_SHADING_RATE_KHR,
    DynamicState::FRONT_FACE,
    DynamicState::LINE_RASTERIZATION_MODE_EXT,
    DynamicState::LINE_STIPPLE_ENABLE_EXT,
    DynamicState::LINE_STIPPLE_KHR,
    DynamicState::LINE_WIDTH,
    DynamicState::LOGIC_OP_ENABLE_EXT,
    DynamicState::LOGIC_OP_EXT,
    DynamicState::POLYGON_MODE_EXT,
    DynamicState::PROVOKING_VERTEX_MODE_EXT,
    DynamicState::RASTERIZATION_SAMPLES_EXT,
    DynamicState::REPRESENTATIVE_FRAGMENT_TEST_ENABLE_NV,
    DynamicState::SAMPLE_LOCATIONS_ENABLE_EXT,
    DynamicState::SAMPLE_LOCATIONS_EXT,
    DynamicState::SAMPLE_MASK_EXT,
    DynamicState::SHADING_RATE_IMAGE_ENABLE_NV,
    DynamicState::STENCIL_COMPARE_MASK,
    DynamicState::STENCIL_OP,
    DynamicState::STENCIL_REFERENCE,
    DynamicState::STENCIL_TEST_ENABLE,
    DynamicState::STENCIL_WRITE_MASK,
    DynamicState::VIEWPORT_COARSE_SAMPLE_ORDER_NV,
    DynamicState::VIEWPORT_SHADING_RATE_PALETTE_NV,
];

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
    /// Whether rasterizer discard was last set on.
    discards: bool,
    /// The topology set last.
    topology: Option<PrimitiveTopology>,
    /// The topology of the bound pipeline, if a dynamic one must be of its class.
    topology_limit: Option<PrimitiveTopology>,
}

impl DynamicTracker {
    /// Graphics shader objects that read `needed` states are bound.
    pub fn bind_shaders(&mut self, needed: &[DynamicState]) {
        self.since_bind.clear();
        self.topology_limit = None;
        self.bound = Some(Bound::Shaders(needed.to_vec()));
    }

    /// A graphics pipeline with `dynamic` states is bound.
    pub fn bind(&mut self, dynamic: &[DynamicState]) {
        self.valid.retain(|state| dynamic.contains(state));
        self.since_bind.clear();
        self.topology_limit = None;
        self.bound = Some(Bound::Pipeline(dynamic.to_vec()));
    }

    /// The pipeline just bound takes only dynamic topologies of the class of
    /// `limit`, or any if there is none.
    pub fn limit_topology(&mut self, limit: Option<PrimitiveTopology>) {
        self.topology_limit = limit;
    }

    /// Rasterizer discard is set on or off.
    pub fn set_rasterizer_discard(&mut self, on: bool) {
        self.set(DynamicState::RASTERIZER_DISCARD_ENABLE);
        self.discards = on;
    }

    /// The primitive topology is set.
    pub fn set_topology(&mut self, topology: PrimitiveTopology) {
        self.set(DynamicState::PRIMITIVE_TOPOLOGY);
        self.topology = Some(topology);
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
        let discards = self.discards && needed.contains(&DynamicState::RASTERIZER_DISCARD_ENABLE);
        let is_read = |state: &DynamicState| !discards || !READ_WITHOUT_DISCARD.contains(state);
        let mut read = needed.iter().filter(|state| is_read(state));
        if let Some(state) = read.find(|state| !self.valid.contains(state)) {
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
        let is_dynamic = needed.contains(&DynamicState::PRIMITIVE_TOPOLOGY);
        match (self.topology, self.topology_limit) {
            (Some(set), Some(limit)) if is_dynamic && class_of(set) != class_of(limit) => {
                Err(CommandError::Invalid(
                    "a dynamic topology draws points, lines, triangles or patches, as the \
                     pipeline's does",
                ))
            }
            _ => Ok(()),
        }
    }
}

/// The first topology of the class of `topology`, which stands for it.
fn class_of(topology: PrimitiveTopology) -> PrimitiveTopology {
    use PrimitiveTopology as T;
    match topology {
        T::LINE_LIST
        | T::LINE_STRIP
        | T::LINE_LIST_WITH_ADJACENCY
        | T::LINE_STRIP_WITH_ADJACENCY => T::LINE_LIST,
        T::TRIANGLE_LIST
        | T::TRIANGLE_STRIP
        | T::TRIANGLE_FAN
        | T::TRIANGLE_LIST_WITH_ADJACENCY
        | T::TRIANGLE_STRIP_WITH_ADJACENCY => T::TRIANGLE_LIST,
        // Points and patches have one each.
        other => other,
    }
}
