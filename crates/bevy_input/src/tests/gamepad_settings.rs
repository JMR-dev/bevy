//! Thresholds and zones, which have to be in the order that the documentation gives.

use crate::gamepad::{AxisSettings, AxisSettingsError, ButtonSettings, ButtonSettingsError};
use alloc::string::ToString;

#[test]
fn button_thresholds_can_meet_but_not_cross() {
    use ButtonSettingsError::*;

    let mut settings = ButtonSettings::new(0.8, 0.4).unwrap();
    assert_eq!(settings.try_set_press_threshold(0.4), Ok(()));
    assert_eq!(settings.set_press_threshold(0.6), 0.6);
    let error = settings.try_set_press_threshold(0.3);
    let crossed = ReleaseThresholdGreaterThanPressThreshold {
        press_threshold: 0.3,
        release_threshold: 0.4,
    };
    assert_eq!(error, Err(crossed));
    for value in [-0.1, 1.1] {
        let error = settings.try_set_press_threshold(value);
        assert_eq!(error, Err(PressThresholdOutOfRange(value)));
        assert_eq!(settings.set_press_threshold(value), 0.6);
    }
    assert_eq!(settings.press_threshold(), 0.6);

    assert_eq!(settings.try_set_release_threshold(0.6), Ok(()));
    assert_eq!(settings.set_release_threshold(0.5), 0.5);
    let error = settings.try_set_release_threshold(0.7);
    let crossed = ReleaseThresholdGreaterThanPressThreshold {
        press_threshold: 0.6,
        release_threshold: 0.7,
    };
    assert_eq!(error, Err(crossed));
    for value in [-0.1, 1.1] {
        let error = settings.try_set_release_threshold(value);
        assert_eq!(error, Err(ReleaseThresholdOutOfRange(value)));
        assert_eq!(settings.set_release_threshold(value), 0.5);
    }
    assert_eq!(settings.release_threshold(), 0.5);
}

/// 1.0 is a valid threshold, so the error isn't its range.
#[test]
fn highest_release_threshold_is_above_the_one_for_presses() {
    let mut settings = ButtonSettings::new(0.6, 0.5).unwrap();
    let crossed = ButtonSettingsError::ReleaseThresholdGreaterThanPressThreshold {
        press_threshold: 0.6,
        release_threshold: 1.0,
    };
    assert_eq!(settings.try_set_release_threshold(1.0), Err(crossed));
}

/// Each case breaks one restriction, and the message names the value that breaks it.
#[test]
fn axis_settings_name_the_restriction_that_is_broken() {
    use AxisSettingsError::*;

    let lower_bounds_crossed = LiveZoneLowerBoundGreaterThanDeadZoneLowerBound {
        livezone_lowerbound: -0.1,
        deadzone_lowerbound: -0.2,
    };
    let upper_bounds_crossed = DeadZoneUpperBoundGreaterThanLiveZoneUpperBound {
        livezone_upperbound: 0.3,
        deadzone_upperbound: 0.4,
    };
    let cases = [
        (
            [-1.5, -0.2, 0.3, 0.8, 0.1],
            LiveZoneLowerBoundOutOfRange(-1.5),
        ),
        (
            [-0.9, 0.2, 0.3, 0.8, 0.1],
            DeadZoneLowerBoundOutOfRange(0.2),
        ),
        (
            [-0.9, -0.2, -0.3, 0.8, 0.1],
            DeadZoneUpperBoundOutOfRange(-0.3),
        ),
        (
            [-0.9, -0.2, 0.3, 1.8, 0.1],
            LiveZoneUpperBoundOutOfRange(1.8),
        ),
        ([-0.1, -0.2, 0.3, 0.8, 0.1], lower_bounds_crossed),
        ([-0.9, -0.2, 0.4, 0.3, 0.1], upper_bounds_crossed),
        ([-0.9, -0.2, 0.3, 0.8, 2.1], Threshold(2.1)),
    ];
    for ([live_low, dead_low, dead_high, live_high, threshold], error) in cases {
        let settings = AxisSettings::new(live_low, dead_low, dead_high, live_high, threshold);
        assert_eq!(settings, Err(error));
    }
    let message = LiveZoneUpperBoundOutOfRange(1.8).to_string();
    assert!(message.contains("livezone_upperbound 1.8"), "{message}");
}

#[test]
fn axis_settings_keep_their_zones() {
    let mut settings = AxisSettings::new(-0.9, -0.2, 0.3, 0.8, 0.1).unwrap();
    assert_eq!(settings.livezone_lowerbound(), -0.9);
    assert_eq!(settings.deadzone_lowerbound(), -0.2);
    assert_eq!(settings.deadzone_upperbound(), 0.3);
    assert_eq!(settings.livezone_upperbound(), 0.8);
    assert_eq!(settings.threshold(), 0.1);

    assert_eq!(settings.set_threshold(2.0), 2.0);
    assert_eq!(settings.set_threshold(2.1), 2.0);
    let error = AxisSettingsError::Threshold(-0.1);
    assert_eq!(settings.try_set_threshold(-0.1), Err(error));
}
