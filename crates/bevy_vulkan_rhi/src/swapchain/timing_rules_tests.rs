//! Unit tests for present IDs, present waits and present regions.

use ash::vk;

use super::timing_rules::{check_regions, PresentIds, PresentWait};
use super::SwapchainError;

#[test]
fn a_swapchain_to_rebuild_does_not_fail_a_present_wait() {
    let cases = [
        (Ok(()), Ok(PresentWait::Shown)),
        // The surface changed, but the present was shown.
        (Err(vk::Result::SUBOPTIMAL_KHR), Ok(PresentWait::Shown)),
        (Err(vk::Result::TIMEOUT), Ok(PresentWait::TimedOut)),
        (
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR),
            Ok(PresentWait::OutOfDate),
        ),
        (
            Err(vk::Result::ERROR_SURFACE_LOST_KHR),
            Err(vk::Result::ERROR_SURFACE_LOST_KHR),
        ),
        (
            Err(vk::Result::ERROR_DEVICE_LOST),
            Err(vk::Result::ERROR_DEVICE_LOST),
        ),
    ];
    for (result, expected) in cases {
        assert_eq!(PresentWait::from_result(result), expected, "{result:?}");
    }
}

#[test]
fn present_ids_increase_and_waits_name_presented_ones() {
    let mut ids = PresentIds::default();
    assert!(matches!(ids.check_wait(1), Err(SwapchainError::Invalid(_))));
    assert!(matches!(ids.check_next(0), Err(SwapchainError::Invalid(_))));
    ids.check_next(3).unwrap();
    ids.record(3);
    assert!(matches!(ids.check_next(3), Err(SwapchainError::Invalid(_))));
    assert!(matches!(ids.check_next(2), Err(SwapchainError::Invalid(_))));
    ids.check_next(4).unwrap();
    assert!(ids.check_wait(1).is_ok());
    assert!(ids.check_wait(3).is_ok());
    assert!(matches!(ids.check_wait(4), Err(SwapchainError::Invalid(_))));
    assert!(matches!(ids.check_wait(0), Err(SwapchainError::Invalid(_))));
    assert_eq!(ids.last(), 3);
}

fn rect(x: i32, y: i32, width: u32, height: u32, layer: u32) -> vk::RectLayerKHR {
    vk::RectLayerKHR {
        offset: vk::Offset2D { x, y },
        extent: vk::Extent2D { width, height },
        layer,
    }
}

#[test]
fn regions_lie_inside_the_images() {
    let extent = vk::Extent2D {
        width: 64,
        height: 32,
    };
    let inside = [rect(0, 0, 64, 32, 0), rect(10, 5, 4, 4, 0)];
    assert!(check_regions(&inside, extent).is_ok());
    assert!(check_regions(&[], extent).is_ok());
    let outside = [
        (rect(-1, 0, 4, 4, 0), "negative offset"),
        (rect(61, 0, 4, 4, 0), "past the right edge"),
        (rect(0, 30, 4, 4, 0), "past the bottom edge"),
        (rect(0, 0, 4, 4, 1), "a layer past the first"),
        (rect(1, 0, u32::MAX, 4, 0), "an overflowing edge"),
    ];
    for (region, what) in outside {
        assert!(
            matches!(
                check_regions(&[region], extent),
                Err(SwapchainError::Invalid(_))
            ),
            "{what}"
        );
    }
}
