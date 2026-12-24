use super::extent::{check_extent, TraceLimits};
use super::RayTracingError;

const LIMITS: TraceLimits = TraceLimits {
    group_count: [65535, 65535, 65535],
    group_size: [1024, 1024, 64],
    max_invocations: 1 << 30,
};

#[test]
fn a_trace_within_the_limits_is_allowed() {
    assert_eq!(check_extent([1920, 1080, 1], &LIMITS), Ok(()));
}

#[test]
fn each_dimension_stays_within_groups_times_their_size() {
    assert_eq!(check_extent([1, 1, 65535 * 64], &LIMITS), Ok(()));
    assert!(matches!(
        check_extent([1, 1, 65535 * 64 + 1], &LIMITS),
        Err(RayTracingError::Limit { .. })
    ));
}

#[test]
fn the_rays_stay_within_the_dispatch_limit() {
    assert!(matches!(
        check_extent([1 << 16, 1 << 15, 1], &LIMITS),
        Err(RayTracingError::Limit {
            what: "the rays in one trace",
            ..
        })
    ));
}

#[test]
fn rays_past_64_bits_are_over_the_limit() {
    // 2 to the 64th rays, which would wrap to none.
    assert_eq!(
        check_extent([1 << 25, 1 << 25, 1 << 14], &LIMITS),
        Err(RayTracingError::Limit {
            what: "the rays in one trace",
            value: u64::MAX,
            max: 1 << 30,
        })
    );
}

#[test]
fn an_empty_trace_is_allowed() {
    assert_eq!(check_extent([0, 1080, 1], &LIMITS), Ok(()));
}
