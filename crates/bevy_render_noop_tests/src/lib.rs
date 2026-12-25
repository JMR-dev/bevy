//! Bevy's renderer on `wgpu`'s noop backend, for tests that need no GPU.
//!
//! The noop backend draws nothing, but `wgpu` still validates every call. So a
//! test on it checks what the renderer asks of a GPU, not what a GPU answers:
//! that schedules build, that shaders compile, that pipelines and bind groups
//! fit their shaders, and that draw calls are valid.
//!
//! It can't check a pixel, nor what a driver makes of a shader. And it checks
//! only what a test's scene asks for: a shader is compiled with the defs of
//! the pipelines that the scene uses, and code that those leave out isn't seen.
//!
//! # How to use it
//!
//! ```
//! use bevy_render_noop_tests::RenderTestApp;
//!
//! let mut app = RenderTestApp::new();
//! // Fill `app.main_world_mut()` with a camera and something to draw.
//! app.settle();
//! // Assert on `app.render_world()` or `app.ready_pipelines()`.
//! ```
//!
//! [`RenderTestApp::frame`] and [`RenderTestApp::settle`] panic with the reason
//! if anything went wrong. Their `try_` variants return it, for a test that
//! plants a fault.
//!
//! A test of another crate's rendering belongs in this crate's `tests` folder,
//! since this crate depends on all crates that render. A crate that none of them
//! depends on can use it as a dev-dependency.

extern crate alloc;

mod app;
mod assets;
mod device;
mod failure;
mod pipelines;
mod plugins;
mod schedule;

pub use app::RenderTestApp;
pub use device::{noop_render_creation, DeviceProfile};
pub use failure::{Problem, RenderFailure};
pub use schedule::{OrderedSystem, ScheduleOrder};
