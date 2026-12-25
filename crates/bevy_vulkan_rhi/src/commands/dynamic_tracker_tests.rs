//! Unit tests for tracking a list's dynamic state against the bound
//! graphics pipeline.

use ash::vk::DynamicState as S;
use ash::vk::PrimitiveTopology as Topology;

use super::dynamic_tracker::DynamicTracker;
use super::CommandError;

#[test]
fn a_draw_needs_every_dynamic_state_of_the_pipeline() {
    let mut tracker = DynamicTracker::default();
    tracker.bind(&[S::VIEWPORT, S::SCISSOR]);
    tracker.set(S::VIEWPORT);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::SCISSOR))
    ));
    tracker.set(S::SCISSOR);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn state_set_before_binding_carries_over_when_still_dynamic() {
    let mut tracker = DynamicTracker::default();
    tracker.set(S::CULL_MODE);
    tracker.bind(&[S::CULL_MODE]);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn binding_static_state_forgets_its_dynamic_value() {
    let mut tracker = DynamicTracker::default();
    tracker.bind(&[S::CULL_MODE]);
    tracker.set(S::CULL_MODE);
    tracker.bind(&[]);
    tracker.bind(&[S::CULL_MODE]);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::CULL_MODE))
    ));
}

#[test]
fn state_set_after_binding_must_be_dynamic() {
    let mut tracker = DynamicTracker::default();
    tracker.bind(&[S::VIEWPORT]);
    tracker.set(S::VIEWPORT);
    tracker.set(S::FRONT_FACE);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateStatic(S::FRONT_FACE))
    ));
    tracker.bind(&[S::VIEWPORT, S::FRONT_FACE]);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn a_draw_needs_a_graphics_pipeline() {
    let tracker = DynamicTracker::default();
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn counted_viewports_and_scissors_match_at_a_draw() {
    let mut tracker = DynamicTracker::default();
    tracker.bind(&[S::VIEWPORT_WITH_COUNT, S::SCISSOR_WITH_COUNT]);
    tracker.set_viewport_count(2);
    tracker.set_scissor_count(1);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::Invalid(_))
    ));
    tracker.set_scissor_count(2);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn vertex_input_also_sets_the_binding_strides() {
    let mut tracker = DynamicTracker::default();
    tracker.bind(&[S::VERTEX_INPUT_EXT]);
    tracker.set(S::VERTEX_INPUT_EXT);
    assert!(tracker.check_draw().is_ok());
    tracker.bind(&[S::VERTEX_INPUT_BINDING_STRIDE]);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn shader_objects_need_their_state_and_forget_none() {
    let mut tracker = DynamicTracker::default();
    tracker.set(S::CULL_MODE);
    tracker.bind_shaders(&[S::CULL_MODE, S::FRONT_FACE]);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::FRONT_FACE))
    ));
    tracker.set(S::FRONT_FACE);
    // Any state may be set with shader objects bound.
    tracker.set(S::LINE_WIDTH);
    assert!(tracker.check_draw().is_ok());
    // Binding other shaders keeps every value.
    tracker.bind_shaders(&[S::LINE_WIDTH]);
    assert!(tracker.check_draw().is_ok());
}

#[test]
fn a_pipeline_bound_after_shader_objects_forgets_its_static_state() {
    let mut tracker = DynamicTracker::default();
    tracker.bind_shaders(&[S::CULL_MODE]);
    tracker.set(S::CULL_MODE);
    tracker.bind(&[]);
    tracker.bind(&[S::CULL_MODE]);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::CULL_MODE))
    ));
    tracker.bind(&[]);
    tracker.set(S::CULL_MODE);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateStatic(S::CULL_MODE))
    ));
}

#[test]
fn dynamic_topologies_are_of_the_pipelines_class() {
    let dynamic = [S::PRIMITIVE_TOPOLOGY];
    let mut tracker = DynamicTracker::default();
    tracker.bind(&dynamic);
    tracker.limit_topology(Some(Topology::TRIANGLE_LIST));
    for (topology, fits) in [
        (Topology::TRIANGLE_STRIP, true),
        (Topology::TRIANGLE_FAN, true),
        (Topology::TRIANGLE_LIST_WITH_ADJACENCY, true),
        (Topology::LINE_LIST, false),
        (Topology::POINT_LIST, false),
        (Topology::PATCH_LIST, false),
    ] {
        tracker.set_topology(topology);
        let drawn = tracker.check_draw();
        assert_eq!(drawn.is_ok(), fits, "{topology:?}: {drawn:?}");
    }
    // The value lasts until a pipeline of its class is bound.
    tracker.set_topology(Topology::LINE_STRIP);
    tracker.bind(&dynamic);
    tracker.limit_topology(Some(Topology::LINE_LIST_WITH_ADJACENCY));
    tracker.check_draw().unwrap();
    // Some devices take any class, and shader objects have none.
    tracker.bind(&dynamic);
    tracker.limit_topology(None);
    tracker.set_topology(Topology::PATCH_LIST);
    tracker.check_draw().unwrap();
    tracker.limit_topology(Some(Topology::POINT_LIST));
    tracker.bind_shaders(&dynamic);
    tracker.check_draw().unwrap();
    // A pipeline's own topology isn't replaced.
    let mut fixed = DynamicTracker::default();
    fixed.set_topology(Topology::LINE_LIST);
    fixed.bind(&[]);
    fixed.limit_topology(Some(Topology::TRIANGLE_LIST));
    fixed.check_draw().unwrap();
}

#[test]
fn a_draw_that_discards_needs_no_state_for_fragments() {
    let needed = [
        S::RASTERIZER_DISCARD_ENABLE,
        S::CULL_MODE,
        S::PRIMITIVE_TOPOLOGY,
    ];
    let mut tracker = DynamicTracker::default();
    tracker.bind_shaders(&needed);
    tracker.set_rasterizer_discard(true);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::PRIMITIVE_TOPOLOGY))
    ));
    tracker.set_topology(Topology::TRIANGLE_LIST);
    tracker.check_draw().unwrap();
    tracker.set_rasterizer_discard(false);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::CULL_MODE))
    ));

    // The same holds for a pipeline, if the state is dynamic in it.
    tracker.bind(&needed);
    tracker.set_rasterizer_discard(true);
    tracker.check_draw().unwrap();
    tracker.bind(&[S::CULL_MODE]);
    assert!(matches!(
        tracker.check_draw(),
        Err(CommandError::DynamicStateUnset(S::CULL_MODE))
    ));
}
