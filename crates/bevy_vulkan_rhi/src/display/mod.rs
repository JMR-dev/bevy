//! Direct display access: displays, their modes and planes, surfaces that
//! show images on a plane, taking displays over from DRM or X11, and
//! display power and events.

mod control;
mod fns;
mod known;
mod plane_surface;
mod query;
mod rules;
mod takeover;

#[cfg(test)]
mod device_tests;
#[cfg(all(test, target_os = "linux"))]
mod drm_test_support;
#[cfg(all(test, target_os = "linux"))]
mod randr_test_support;
#[cfg(test)]
mod rules_tests;

pub use self::control::EventFence;
pub use self::fns::DISPLAY_EXTENSIONS;
pub use self::query::{DisplayInfo, Displays, PlaneInfo};
pub use self::rules::{DisplayError, PlaneSurfaceDesc};
