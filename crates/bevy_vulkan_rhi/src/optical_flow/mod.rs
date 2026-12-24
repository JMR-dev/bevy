//! NVIDIA's optical flow (`VK_NV_optical_flow`): sessions that estimate
//! how each block of an image moved from a reference image, run on the
//! optical flow queue.

#[cfg(test)]
#[expect(unsafe_code, reason = "records optical flow in device tests")]
mod device_tests;
pub(crate) mod rules;
#[cfg(test)]
mod rules_tests;
#[expect(unsafe_code, reason = "makes sessions, binds images and lists formats")]
pub(crate) mod session;

use ash::vk;

pub use self::rules::OpticalFlowSupport;
pub use self::session::{optical_flow_formats, OpticalFlowSession};

/// What an optical flow session is made from.
#[derive(Clone, Copy, Debug)]
pub struct OpticalFlowSessionDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The input images' width.
    pub width: u32,
    /// The input images' height.
    pub height: u32,
    /// The input images' format.
    pub image_format: vk::Format,
    /// The flow vectors' format.
    pub flow_vector_format: vk::Format,
    /// The cost image's format, with `ENABLE_COST`; otherwise
    /// `UNDEFINED`.
    pub cost_format: vk::Format,
    /// The block size each flow vector covers: one supported size.
    pub output_grid_size: vk::OpticalFlowGridSizeFlagsNV,
    /// The block size each hint covers, with `ENABLE_HINT`.
    pub hint_grid_size: vk::OpticalFlowGridSizeFlagsNV,
    /// Speed against quality.
    pub performance_level: vk::OpticalFlowPerformanceLevelNV,
    /// Hints, costs, global flow, regions and both directions.
    pub flags: vk::OpticalFlowSessionCreateFlagsNV,
}

impl<'a> OpticalFlowSessionDesc<'a> {
    /// A session for `width` × `height` images in `image_format`, writing
    /// S10.5 flow vectors per `output_grid_size` block, at the default
    /// performance level and with no optional features.
    pub fn new(
        name: &'a str,
        width: u32,
        height: u32,
        image_format: vk::Format,
        output_grid_size: vk::OpticalFlowGridSizeFlagsNV,
    ) -> Self {
        Self {
            name,
            width,
            height,
            image_format,
            flow_vector_format: vk::Format::R16G16_S10_5_NV,
            cost_format: vk::Format::UNDEFINED,
            output_grid_size,
            hint_grid_size: vk::OpticalFlowGridSizeFlagsNV::empty(),
            performance_level: vk::OpticalFlowPerformanceLevelNV::UNKNOWN,
            flags: vk::OpticalFlowSessionCreateFlagsNV::empty(),
        }
    }
}
