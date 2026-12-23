use ash::vk;

use super::groups::{
    check_groups, check_promised_hits, check_recursion, check_skipped_geometry, ShaderGroup,
};
use super::RayTracingError;

type S = vk::ShaderStageFlags;

const STAGES: [S; 5] = [
    S::RAYGEN_KHR,
    S::MISS_KHR,
    S::CLOSEST_HIT_KHR,
    S::INTERSECTION_KHR,
    S::ANY_HIT_KHR,
];

fn invalid(result: Result<(), RayTracingError>) -> bool {
    matches!(result, Err(RayTracingError::Invalid(_)))
}

#[test]
fn groups_name_stages_of_their_kind() {
    let groups = [
        ShaderGroup::General(0),
        ShaderGroup::General(1),
        ShaderGroup::Triangles {
            closest_hit: Some(2),
            any_hit: Some(4),
        },
        ShaderGroup::Procedural {
            intersection: 3,
            closest_hit: Some(2),
            any_hit: None,
        },
    ];
    assert_eq!(check_groups(&STAGES, &groups, false), Ok(()));
}

#[test]
fn a_general_group_is_raygen_miss_or_callable() {
    assert!(invalid(check_groups(
        &STAGES,
        &[ShaderGroup::General(0), ShaderGroup::General(2)],
        false
    )));
}

#[test]
fn hit_groups_take_only_hit_stages() {
    let wrong_closest = ShaderGroup::Triangles {
        closest_hit: Some(4),
        any_hit: None,
    };
    let wrong_intersection = ShaderGroup::Procedural {
        intersection: 2,
        closest_hit: None,
        any_hit: None,
    };
    let general = ShaderGroup::General(0);
    assert!(invalid(check_groups(
        &STAGES,
        &[general, wrong_closest],
        false
    )));
    assert!(invalid(check_groups(
        &STAGES,
        &[general, wrong_intersection],
        false
    )));
}

#[test]
fn a_stage_past_the_list_is_refused() {
    assert!(invalid(check_groups(
        &STAGES,
        &[ShaderGroup::General(0), ShaderGroup::General(9)],
        false
    )));
}

#[test]
fn a_pipeline_needs_a_raygen_stage_unless_it_is_a_library() {
    let stages = [S::MISS_KHR];
    let groups = [ShaderGroup::General(0)];
    assert!(invalid(check_groups(&stages, &groups, false)));
    assert_eq!(check_groups(&stages, &groups, true), Ok(()));
}

#[test]
fn only_ray_tracing_stages_are_allowed() {
    let stages = [S::RAYGEN_KHR, S::COMPUTE];
    assert!(invalid(check_groups(
        &stages,
        &[ShaderGroup::General(0)],
        false
    )));
}

#[test]
fn recursion_stays_within_the_limit() {
    assert_eq!(check_recursion(1, 31), Ok(()));
    assert!(matches!(
        check_recursion(32, 31),
        Err(RayTracingError::Limit {
            value: 32,
            max: 31,
            ..
        })
    ));
}

#[test]
fn groups_become_their_raw_infos() {
    let unused = vk::SHADER_UNUSED_KHR;
    let raw = ShaderGroup::Triangles {
        closest_hit: Some(2),
        any_hit: None,
    }
    .raw();
    assert_eq!(
        raw.ty,
        vk::RayTracingShaderGroupTypeKHR::TRIANGLES_HIT_GROUP
    );
    assert_eq!(
        (
            raw.general_shader,
            raw.closest_hit_shader,
            raw.any_hit_shader,
            raw.intersection_shader
        ),
        (unused, 2, unused, unused)
    );
    let general = ShaderGroup::General(1).raw();
    assert_eq!(general.ty, vk::RayTracingShaderGroupTypeKHR::GENERAL);
    assert_eq!(general.general_shader, 1);
}

#[test]
fn hit_groups_have_the_shaders_flags_promise() {
    use vk::PipelineCreateFlags2KHR as F;
    let triangles = |closest_hit, any_hit| ShaderGroup::Triangles {
        closest_hit,
        any_hit,
    };
    let procedural = |closest_hit, any_hit| ShaderGroup::Procedural {
        intersection: 3,
        closest_hit,
        any_hit,
    };
    let general = ShaderGroup::General(0);
    let any = F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS;
    let closest = F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS;
    let no_any = "a flag promises every hit group an any hit shader";
    let no_closest = "a flag promises every hit group a closest hit shader";
    for (group, flags, expected) in [
        (triangles(None, None), F::empty(), None),
        (triangles(Some(2), Some(4)), any | closest, None),
        (procedural(Some(2), Some(4)), any | closest, None),
        (triangles(None, Some(4)), any, None),
        (triangles(Some(2), None), closest, None),
        (triangles(Some(2), None), any, Some(no_any)),
        (procedural(Some(2), None), any, Some(no_any)),
        (triangles(None, Some(4)), closest, Some(no_closest)),
        (procedural(None, Some(4)), closest, Some(no_closest)),
    ] {
        assert_eq!(
            check_promised_hits(&[general, group], flags),
            expected.map_or(Ok(()), |why| Err(RayTracingError::Invalid(why))),
            "{group:?} {flags:?}"
        );
    }
}

#[test]
fn pipelines_skip_triangles_or_boxes_but_not_both() {
    use vk::PipelineCreateFlags2KHR as F;
    for flags in [
        F::empty(),
        F::RAY_TRACING_SKIP_TRIANGLES,
        F::RAY_TRACING_SKIP_AABBS,
    ] {
        assert_eq!(check_skipped_geometry(flags), Ok(()), "{flags:?}");
    }
    assert_eq!(
        check_skipped_geometry(F::RAY_TRACING_SKIP_TRIANGLES | F::RAY_TRACING_SKIP_AABBS),
        Err(RayTracingError::Invalid(
            "a pipeline skips triangles or boxes, not both"
        ))
    );
}
