//! Device tests for the sizes, usages and ranges acceleration structure
//! commands refuse, each with the exact error.

use crate::accel::test_scene::{ray_device, Scene};
use crate::accel::AccelError;
use crate::error::VulkanError;
use crate::query::{QueryKind, QueryPool};

/// Asserts `result` is the refusal `expected`.
#[track_caller]
fn assert_refused(result: Result<(), VulkanError>, expected: AccelError) {
    assert!(
        matches!(&result, Err(VulkanError::Accel(error)) if *error == expected),
        "expected {expected:?}, got {result:?}"
    );
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_property_queries_of_no_structures() {
    let Some(test) = ray_device("refuses_property_queries_of_no_structures") else {
        return;
    };
    let scene = Scene::new(&test);
    let kind = QueryKind::AccelerationStructureCompactedSize;
    let pool = QueryPool::new(&test.device, "compacted", kind, 1).unwrap();
    scene.run(|recorder| {
        // SAFETY: refused before recording.
        let result = unsafe { recorder.write_acceleration_structure_properties(&[], &pool, 0) };
        assert_refused(
            result,
            AccelError::Invalid("a property query names at least one structure"),
        );
    });
    drop((pool, scene));
    test.finish();
}
