#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Experimental Vulkan rendering hardware interface for Bevy, built on [`ash`].
//!
//! This crate has no ECS or other Bevy dependencies: it owns Vulkan objects and
//! wraps Vulkan calls. `bevy_vulkan` builds the Bevy plugin on top of it.
//!
//! Each file or item that needs `unsafe` code allows it for itself alone, not
//! for its child modules, so the compiler refuses it everywhere else.
//!
//! # Known limits
//!
//! Functions here take `ash`'s enums and flags, which can hold numbers Vulkan
//! doesn't define, made with `from_raw`. Many functions refuse such values, but
//! not all of them do, and what a driver does with one is undefined. Pass only
//! values Vulkan defines, even to safe functions.

extern crate alloc;

pub mod accel;
pub mod barrier;
pub mod buffer;
#[expect(unsafe_code, reason = "creates and destroys buffer views")]
pub mod buffer_view;
mod buffer_view_rules;
#[cfg(test)]
mod buffer_view_tests;
mod call_lock;
pub mod capabilities;
pub mod commands;
pub mod cooperative_matrix;
#[cfg(test)]
mod coverage;
pub mod cuda;
pub mod debug_names;
pub mod deferred;
pub mod descriptor;
pub mod device;
pub mod device_group;
pub mod device_request;
pub mod device_selection;
pub mod diagnostics;
pub mod display;
pub mod error;
pub mod external;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod frame;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits frames through ash")]
mod frame_tests;
pub mod generated_commands;
pub mod image;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod instance;
pub mod instance_extensions;
mod kept;
pub mod memory;
pub mod micromap;
#[cfg(test)]
mod name_check;
mod non_empty;
pub mod optical_flow;
pub mod pipeline;
pub mod query;
pub mod queue_selection;
pub mod ray_tracing;
pub mod render_pass;
pub mod sampler;
pub mod shader_object;
pub mod shading_rate;
pub mod sparse;
pub mod staging;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod surface;
pub mod surface_config;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod surface_modes;
pub mod swapchain;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod test_gdeflate;
#[cfg(test)]
mod test_gdeflate_tests;
#[cfg(test)]
mod test_support;
mod two_call;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "fills the array a two-call enumeration hands out"
)]
mod two_call_tests;
pub mod validation;
pub mod video;
