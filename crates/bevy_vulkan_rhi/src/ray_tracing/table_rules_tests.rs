//! Unit tests for the groups each region of a table takes.

use ash::vk;

use super::table_rules::{check_table_groups, MadeGroup};
use super::{RayTracingError, SbtGroups, ShaderGroup};

type S = vk::ShaderStageFlags;

const RAYGEN: u32 = 0;
const MISS: u32 = 1;
const CALLABLE: u32 = 2;
const TRIANGLES: u32 = 3;
const BOXES: u32 = 4;

/// One group of each kind, in the order of the constants above.
fn made() -> Vec<MadeGroup> {
    let stages = [
        S::MISS_KHR,
        S::RAYGEN_KHR,
        S::INTERSECTION_KHR,
        S::CALLABLE_KHR,
    ];
    let groups = [
        ShaderGroup::General(1),
        ShaderGroup::General(0),
        ShaderGroup::General(3),
        ShaderGroup::Triangles {
            closest_hit: None,
            any_hit: None,
        },
        ShaderGroup::Procedural {
            intersection: 2,
            closest_hit: None,
            any_hit: None,
        },
    ];
    MadeGroup::all(&groups, &stages)
}

const FITTING: SbtGroups<'static> = SbtGroups {
    raygen: RAYGEN,
    miss: &[MISS, MISS],
    hit: &[TRIANGLES, BOXES],
    callable: &[CALLABLE],
};

#[test]
fn regions_take_groups_of_their_kind() {
    assert_eq!(check_table_groups(&FITTING, &made()), Ok(()));
    let only_raygen = SbtGroups {
        raygen: RAYGEN,
        miss: &[],
        hit: &[],
        callable: &[],
    };
    assert_eq!(check_table_groups(&only_raygen, &made()), Ok(()));
}

#[test]
fn regions_refuse_groups_of_another_kind() {
    let raygen = "a table's ray generation record names a ray generation group";
    let miss = "a table's miss records name miss groups";
    let hit = "a table's hit records name hit groups";
    let callable = "a table's callable records name callable groups";
    for group in [RAYGEN, MISS, CALLABLE, TRIANGLES, BOXES] {
        let named = [group];
        let is_hit = [TRIANGLES, BOXES].contains(&group);
        let cases = [
            (
                SbtGroups {
                    raygen: group,
                    ..FITTING
                },
                group == RAYGEN,
                raygen,
            ),
            (
                SbtGroups {
                    miss: &named,
                    ..FITTING
                },
                group == MISS,
                miss,
            ),
            (
                SbtGroups {
                    hit: &named,
                    ..FITTING
                },
                is_hit,
                hit,
            ),
            (
                SbtGroups {
                    callable: &named,
                    ..FITTING
                },
                group == CALLABLE,
                callable,
            ),
        ];
        for (table, fits, reason) in cases {
            let expected = if fits {
                Ok(())
            } else {
                Err(RayTracingError::Invalid(reason))
            };
            assert_eq!(check_table_groups(&table, &made()), expected, "{table:?}");
        }
    }
}

#[test]
fn a_group_the_pipeline_lacks_is_refused() {
    let past = SbtGroups {
        hit: &[TRIANGLES, 5],
        ..FITTING
    };
    assert_eq!(
        check_table_groups(&past, &made()),
        Err(RayTracingError::Invalid(
            "a table names a group past the pipeline's"
        ))
    );
}
