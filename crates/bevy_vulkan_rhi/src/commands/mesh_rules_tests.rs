//! Unit tests for mesh draw checks.

use ash::vk;

use super::mesh_rules::{
    check_mesh_groups, check_vertex_draw_stages, mesh_draw_stages, MeshGroupLimits,
};
use super::CommandError;

type Stage = vk::ShaderStageFlags;

fn properties() -> vk::PhysicalDeviceMeshShaderPropertiesEXT<'static> {
    vk::PhysicalDeviceMeshShaderPropertiesEXT {
        max_task_work_group_count: [64, 32, 16],
        max_task_work_group_total_count: 1024,
        max_mesh_work_group_count: [8, 4, 2],
        max_mesh_work_group_total_count: 32,
        ..Default::default()
    }
}

/// Whether `result` is the over-limit error for `what`, `value` and `max`.
fn over(result: Result<(), CommandError>, what: &str, value: u32, max: u32) -> bool {
    matches!(
        result,
        Err(CommandError::OverLimit { what: w, value: v, max: m })
            if w == what && v == value && m == max
    )
}

#[test]
fn a_task_shader_sets_the_group_limits_when_bound() {
    let task = MeshGroupLimits::new(&properties(), true);
    assert!(check_mesh_groups([64, 16, 1], &task).is_ok());
    let mesh = MeshGroupLimits::new(&properties(), false);
    assert!(over(
        check_mesh_groups([64, 1, 1], &mesh),
        "maxMeshWorkGroupCount",
        64,
        8
    ));
}

#[test]
fn groups_stay_within_each_count_and_the_total() {
    let task = MeshGroupLimits::new(&properties(), true);
    assert!(check_mesh_groups([0, 0, 0], &task).is_ok());
    assert!(over(
        check_mesh_groups([1, 1, 17], &task),
        "maxTaskWorkGroupCount",
        17,
        16
    ));
    assert!(over(
        check_mesh_groups([64, 32, 1], &task),
        "maxTaskWorkGroupTotalCount",
        2048,
        1024
    ));
    let mesh = MeshGroupLimits::new(&properties(), false);
    assert!(over(
        check_mesh_groups([8, 4, 2], &mesh),
        "maxMeshWorkGroupTotalCount",
        64,
        32
    ));
}

#[test]
fn groups_past_64_bits_are_over_the_total() {
    let wide = vk::PhysicalDeviceMeshShaderPropertiesEXT {
        max_mesh_work_group_count: [u32::MAX; 3],
        ..properties()
    };
    // 2 to the 64th groups, which would wrap to none.
    assert!(over(
        check_mesh_groups(
            [1 << 22, 1 << 21, 1 << 21],
            &MeshGroupLimits::new(&wide, false)
        ),
        "maxMeshWorkGroupTotalCount",
        u32::MAX,
        32
    ));
}

#[test]
fn mesh_draws_need_a_mesh_shader_and_report_a_task_shader() {
    let fragment = Stage::FRAGMENT;
    assert!(matches!(
        mesh_draw_stages(Stage::MESH_EXT | fragment),
        Ok(false)
    ));
    assert!(matches!(
        mesh_draw_stages(Stage::TASK_EXT | Stage::MESH_EXT | fragment),
        Ok(true)
    ));
    for without_mesh in [Stage::empty(), Stage::VERTEX | fragment] {
        assert!(matches!(
            mesh_draw_stages(without_mesh),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn vertex_draws_refuse_mesh_shaders() {
    assert!(check_vertex_draw_stages(Stage::empty()).is_ok());
    assert!(check_vertex_draw_stages(Stage::VERTEX | Stage::FRAGMENT).is_ok());
    assert!(matches!(
        check_vertex_draw_stages(Stage::MESH_EXT | Stage::FRAGMENT),
        Err(CommandError::Invalid(_))
    ));
}
