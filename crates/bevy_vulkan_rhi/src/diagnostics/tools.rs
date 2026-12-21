//! The tools active on a device, such as validation layers, profilers and
//! capture tools, as `vkGetPhysicalDeviceToolProperties` reports them.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_char;

use ash::vk;

use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// One active tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolInfo {
    /// The tool's name.
    pub name: String,
    /// Its version, in the tool's own format.
    pub version: String,
    /// What it does.
    pub purposes: vk::ToolPurposeFlags,
    /// A description.
    pub description: String,
    /// The layer that implements it, if any.
    pub layer: Option<String>,
}

impl ToolInfo {
    /// Reads `raw`, whose text fields may lack a terminator.
    pub fn from_raw(raw: &vk::PhysicalDeviceToolProperties<'_>) -> Self {
        let layer = text(&raw.layer);
        Self {
            name: text(&raw.name),
            version: text(&raw.version),
            purposes: raw.purposes,
            description: text(&raw.description),
            layer: (!layer.is_empty()).then_some(layer),
        }
    }
}

/// The text before the first NUL, or the whole array if it has none.
pub(super) fn text(raw: &[c_char]) -> String {
    let bytes: Vec<u8> = raw
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The tools active on `device`'s physical device.
pub fn active_tools(device: &DeviceShared) -> Result<Vec<ToolInfo>, VulkanError> {
    let instance = &device.instance.instance;
    let physical = device.physical_device();
    // SAFETY: the physical device came from this instance, which is alive.
    let count = unsafe { instance.get_physical_device_tool_properties_len(physical) }
        .during("vkGetPhysicalDeviceToolProperties")?;
    let mut raw = alloc::vec![vk::PhysicalDeviceToolProperties::default(); count];
    // SAFETY: as above; `raw` holds `count` structs.
    unsafe { instance.get_physical_device_tool_properties(physical, &mut raw) }
        .during("vkGetPhysicalDeviceToolProperties")?;
    Ok(raw.iter().map(ToolInfo::from_raw).collect())
}
