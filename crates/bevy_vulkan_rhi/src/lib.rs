#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Experimental Vulkan rendering hardware interface for Bevy, built on [`ash`].
//!
//! This crate has no ECS or other Bevy dependencies: it owns Vulkan objects and
//! wraps Vulkan calls. `bevy_vulkan` builds the Bevy plugin on top of it.
//!
//! Modules that call Vulkan allow `unsafe` code individually; the pure decision
//! modules don't, so the compiler keeps them free of it.

extern crate alloc;

#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod accel;
pub mod barrier;
pub mod buffer;
#[expect(unsafe_code, reason = "creates and destroys buffer views")]
pub mod buffer_view;
mod buffer_view_rules;
#[cfg(test)]
mod buffer_view_tests;
pub mod capabilities;
pub mod commands;
#[expect(unsafe_code, reason = "lists cooperative matrix shapes")]
pub mod cooperative_matrix;
#[cfg(test)]
mod coverage;
#[expect(unsafe_code, reason = "builds and destroys CUDA modules and functions")]
pub mod cuda;
pub mod debug_names;
pub mod deferred;
pub mod descriptor;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod device;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod device_group;
pub mod device_request;
pub mod device_selection;
pub mod diagnostics;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod display;
pub mod error;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod external;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod frame;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits frames through ash")]
mod frame_tests;
#[expect(unsafe_code, reason = "builds layouts and queries their memory")]
pub mod generated_commands;
pub mod image;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod instance;
pub mod instance_extensions;
pub mod memory;
pub mod micromap;
mod non_empty;
pub mod optical_flow;
pub mod pipeline;
pub mod query;
pub mod queue_selection;
pub mod ray_tracing;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod render_pass;
pub mod sampler;
pub mod shader_object;
pub mod shading_rate;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod sparse;
pub mod staging;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod surface;
pub mod surface_config;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
pub mod surface_modes;
#[expect(unsafe_code, reason = "Vulkan FFI through ash")]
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
