//! Function tables for the device extensions this crate wraps.

use core::ffi::CStr;

use crate::commands::LineStippleFns;
use crate::instance::InstanceShared;
use crate::query::CalibrationFns;

/// Loaded device-level functions of enabled extensions; `None` when an
/// extension isn't enabled. Later slices add a field per wrapped extension.
pub struct ExtensionFns {
    /// `VK_KHR_swapchain`, enabled only on presenting devices.
    pub(crate) swapchain: Option<ash::khr::swapchain::Device>,
    /// `VK_EXT_debug_utils`, an instance extension with device-level functions.
    pub(crate) debug_utils: Option<ash::ext::debug_utils::Device>,
    /// `VK_KHR_map_memory2`, used to map raw allocations when enabled.
    pub(crate) map_memory2: Option<ash::khr::map_memory2::Device>,
    /// `VK_EXT_host_image_copy`, for copies between host memory and images.
    pub(crate) host_image_copy: Option<ash::ext::host_image_copy::Device>,
    /// `VK_KHR_maintenance5`, for sized index buffers and area granularity.
    pub(crate) maintenance5: Option<ash::khr::maintenance5::Device>,
    /// `VK_KHR_maintenance6`, for binds that name shader stages.
    pub(crate) maintenance6: Option<ash::khr::maintenance6::Device>,
    /// `VK_KHR_push_descriptor`, for descriptors recorded into command lists.
    pub(crate) push_descriptor: Option<ash::khr::push_descriptor::Device>,
    /// `VK_EXT_descriptor_buffer`, for descriptors written into buffers.
    pub(crate) descriptor_buffer: Option<ash::ext::descriptor_buffer::Device>,
    /// `VK_KHR_calibrated_timestamps` or its EXT original.
    pub(crate) calibration: Option<CalibrationFns>,
    /// `VK_AMD_buffer_marker`, for markers written as commands finish.
    pub(crate) buffer_marker: Option<ash::amd::buffer_marker::Device>,
    /// `VK_NV_device_diagnostic_checkpoints`, for checkpoints read after a loss.
    pub(crate) checkpoints: Option<ash::nv::device_diagnostic_checkpoints::Device>,
    /// `VK_EXT_extended_dynamic_state2`, for logic op and patch control points.
    pub(crate) extended_dynamic_state2: Option<ash::ext::extended_dynamic_state2::Device>,
    /// `VK_EXT_vertex_input_dynamic_state`.
    pub(crate) vertex_input_dynamic_state: Option<ash::ext::vertex_input_dynamic_state::Device>,
    /// `VK_EXT_color_write_enable`.
    pub(crate) color_write_enable: Option<ash::ext::color_write_enable::Device>,
    /// `VK_EXT_extended_dynamic_state3`.
    pub(crate) extended_dynamic_state3: Option<ash::ext::extended_dynamic_state3::Device>,
    /// `VK_KHR_line_rasterization` or its EXT original, for line stipple.
    pub(crate) line_stipple: Option<LineStippleFns>,
    /// `VK_EXT_depth_bias_control`.
    pub(crate) depth_bias_control: Option<ash::ext::depth_bias_control::Device>,
    /// `VK_EXT_device_fault`, for fault reports after a loss.
    pub(crate) device_fault: Option<ash::ext::device_fault::Device>,
}

impl ExtensionFns {
    /// Loads the tables for the extensions in `enabled` and the instance's.
    pub(crate) fn load(
        instance: &InstanceShared,
        device: &ash::Device,
        enabled: &[&'static CStr],
    ) -> Self {
        let is_enabled = |name: &CStr| enabled.contains(&name);
        Self {
            swapchain: is_enabled(ash::khr::swapchain::NAME)
                .then(|| ash::khr::swapchain::Device::new(&instance.instance, device)),
            debug_utils: instance
                .has_debug_utils()
                .then(|| ash::ext::debug_utils::Device::new(&instance.instance, device)),
            map_memory2: is_enabled(ash::khr::map_memory2::NAME)
                .then(|| ash::khr::map_memory2::Device::new(&instance.instance, device)),
            host_image_copy: is_enabled(ash::ext::host_image_copy::NAME)
                .then(|| ash::ext::host_image_copy::Device::new(&instance.instance, device)),
            maintenance5: is_enabled(ash::khr::maintenance5::NAME)
                .then(|| ash::khr::maintenance5::Device::new(&instance.instance, device)),
            maintenance6: is_enabled(ash::khr::maintenance6::NAME)
                .then(|| ash::khr::maintenance6::Device::new(&instance.instance, device)),
            push_descriptor: is_enabled(ash::khr::push_descriptor::NAME)
                .then(|| ash::khr::push_descriptor::Device::new(&instance.instance, device)),
            descriptor_buffer: is_enabled(ash::ext::descriptor_buffer::NAME)
                .then(|| ash::ext::descriptor_buffer::Device::new(&instance.instance, device)),
            calibration: CalibrationFns::load(instance, device, enabled),
            buffer_marker: is_enabled(ash::amd::buffer_marker::NAME)
                .then(|| ash::amd::buffer_marker::Device::new(&instance.instance, device)),
            checkpoints: is_enabled(ash::nv::device_diagnostic_checkpoints::NAME).then(|| {
                ash::nv::device_diagnostic_checkpoints::Device::new(&instance.instance, device)
            }),
            extended_dynamic_state2: is_enabled(ash::ext::extended_dynamic_state2::NAME).then(
                || ash::ext::extended_dynamic_state2::Device::new(&instance.instance, device),
            ),
            vertex_input_dynamic_state: is_enabled(ash::ext::vertex_input_dynamic_state::NAME)
                .then(|| {
                    ash::ext::vertex_input_dynamic_state::Device::new(&instance.instance, device)
                }),
            color_write_enable: is_enabled(ash::ext::color_write_enable::NAME)
                .then(|| ash::ext::color_write_enable::Device::new(&instance.instance, device)),
            extended_dynamic_state3: is_enabled(ash::ext::extended_dynamic_state3::NAME).then(
                || ash::ext::extended_dynamic_state3::Device::new(&instance.instance, device),
            ),
            line_stipple: LineStippleFns::load(instance, device, enabled),
            depth_bias_control: is_enabled(ash::ext::depth_bias_control::NAME)
                .then(|| ash::ext::depth_bias_control::Device::new(&instance.instance, device)),
            device_fault: is_enabled(ash::ext::device_fault::NAME)
                .then(|| ash::ext::device_fault::Device::new(&instance.instance, device)),
        }
    }
}
