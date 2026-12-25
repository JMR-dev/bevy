//! Bevy's renderer on `wgpu`'s noop backend, for tests that need no GPU.
//!
//! The noop backend draws nothing, but `wgpu` still validates every call. So a
//! test on it checks what the renderer asks of a GPU, not what a GPU answers:
//! that schedules build, that shaders compile, that pipelines and bind groups
//! fit their shaders, that draw calls are valid, and which passes a frame
//! has, each with how many draws and, for the draws that carry their own
//! counts, with how many instances.
//!
//! It can't check a pixel, nor what a driver makes of a shader. And it checks
//! only what a test's scene asks for: a shader is compiled with the defs of
//! the pipelines that the scene uses, and code that those leave out isn't seen.
//!
//! Nor can it check what a draw draws. An indirect draw, which is how Bevy
//! draws most meshes on a desktop GPU, takes its counts from a buffer on the
//! GPU, and the contents of buffers aren't looked at.
//!
//! It also can't check what needs a texture format to be usable as a storage
//! texture, since the noop adapter names no use for any format. The
//! atmosphere is the largest part of that: see [`DeviceProfile`] for the list.
//! For the atmosphere, [`software_render_creation`] lets Bevy make a real
//! device on a Vulkan driver that renders on the processor, and
//! [`RenderTestApp::try_with_renderer`] runs the harness on it. The tests in
//! `tests/software_device.rs` do that, where there is such a driver.
//! And the plugins of meshlets, of Solari and of DLSS aren't part of the app.
//!
//! The passes and draws are heard from `wgpu`'s log, and a failed draw
//! function from Bevy's, since neither is counted anywhere. For that, the
//! harness installs a logger and a log subscriber in the test process, and
//! lets only one app run a frame at a time: see `frame_log.rs`. A test that
//! installs its own can't use the harness.
//!
//! # How to use it
//!
//! ```
//! use bevy_render_noop_tests::RenderTestApp;
//!
//! let mut app = RenderTestApp::new();
//! // Fill `app.main_world_mut()` with a camera and something to draw.
//! app.settle();
//! // List what the last frame should have drawn. Nothing, without a camera.
//! app.assert_passes(&[]);
//! ```
//!
//! Creating the app, [`RenderTestApp::frame`] and [`RenderTestApp::settle`]
//! panic with the reason if anything went wrong. Their `try_` variants return
//! it, for a test that plants a fault.
//!
//! A test of another crate's rendering belongs in this crate's `tests` folder,
//! since this crate depends on all crates that render. A crate that none of them
//! depends on can use it as a dev-dependency.

extern crate alloc;

mod app;
mod assets;
mod device;
mod failure;
mod frame_log;
mod passes;
mod pipelines;
mod plugins;
mod schedule;

pub use app::RenderTestApp;
pub use device::{noop_render_creation, software_render_creation, DeviceProfile};
pub use failure::{Problem, RenderFailure};
pub use passes::{EncodedPass, PassWork};
pub use schedule::{OrderedSystem, ScheduleOrder};
