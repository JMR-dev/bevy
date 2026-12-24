//! Direct display access: displays, their modes and planes, surfaces that
//! show images on a plane, taking displays over from DRM or X11, and
//! display power and events.

#[cfg(unix)]
mod cards;
#[expect(
    unsafe_code,
    reason = "registers display events and reads their fences"
)]
mod control;
mod fns;
mod known;
#[expect(unsafe_code, reason = "creates display plane surfaces")]
mod plane_surface;
#[expect(unsafe_code, reason = "queries displays, modes and planes")]
mod query;
mod rules;
#[expect(unsafe_code, reason = "finds displays and takes them over")]
mod takeover;

#[cfg(test)]
mod device_tests;
#[cfg(all(test, target_os = "linux"))]
mod drm_test_support;
#[cfg(all(test, target_os = "linux"))]
#[expect(unsafe_code, reason = "calls Xlib and RandR through loaded functions")]
mod randr_test_support;
#[cfg(test)]
mod rules_tests;

#[cfg(unix)]
pub(crate) use self::cards::HeldCards;
pub use self::control::EventFence;
pub use self::fns::DISPLAY_EXTENSIONS;
pub use self::query::{DisplayInfo, Displays, PlaneInfo};
pub use self::rules::{DisplayError, PlaneSurfaceDesc};
