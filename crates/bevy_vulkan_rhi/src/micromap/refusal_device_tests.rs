//! Device tests for the levels, sizes, usages and ranges micromap commands
//! and attachments refuse, each with the exact error.

use ash::vk;

use super::device_tests::{
    attached_triangle, build_micromap, micromap_device, Flags, Inputs, OPAQUE,
};
use super::{micromap_limits, AttachedMicromap, MicromapError, OpacityFormat};
use crate::accel::test_scene::{Scene, BUILD};
use crate::accel::{build_sizes, Level};
use crate::error::VulkanError;

/// Asserts `result` is the refusal `expected`.
#[track_caller]
fn assert_refused<T: core::fmt::Debug>(result: Result<T, VulkanError>, expected: MicromapError) {
    assert!(
        matches!(&result, Err(VulkanError::Micromap(error)) if *error == expected),
        "expected {expected:?}, got {result:?}"
    );
}

/// One triangle of `format` split to `level`, as an attachment counts it.
fn usage(format: u32, level: u32) -> [vk::MicromapUsageEXT; 1] {
    [vk::MicromapUsageEXT {
        count: 1,
        subdivision_level: level,
        format,
    }]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_attachments_past_the_devices_levels() {
    let Some(test) = micromap_device("refuses_attachments_past_the_devices_levels") else {
        return;
    };
    let scene = Scene::new(&test);
    let inputs = Inputs::new(&scene, OPAQUE, &[]);
    let micromap = build_micromap(&scene, &inputs, Flags::PREFER_FAST_TRACE);
    let limits = micromap_limits(&test.device).unwrap();
    let raw = |format: OpacityFormat| u32::try_from(format.raw().as_raw()).unwrap();
    let (two, four) = (limits.max_two_state_level, limits.max_four_state_level);
    let past = |what, max: u32| MicromapError::Limit {
        what,
        value: u64::from(max) + 1,
        max: u64::from(max),
    };
    let cases = [
        (
            usage(raw(OpacityFormat::TwoState), two + 1),
            past("a two-state triangle's subdivision level", two),
        ),
        (
            usage(raw(OpacityFormat::FourState), four + 1),
            past("a four-state triangle's subdivision level", four),
        ),
    ];
    for (usage_counts, expected) in cases {
        let attached = AttachedMicromap {
            micromap: &micromap,
            indices: None,
            base_triangle: 0,
            usage_counts: &usage_counts,
        };
        let geometry = [attached_triangle(&scene, attached)];
        let sizes = build_sizes(&test.device, Level::Bottom, BUILD, &geometry);
        assert_refused(sizes, expected);
    }
    drop((micromap, inputs, scene));
    test.finish();
}
