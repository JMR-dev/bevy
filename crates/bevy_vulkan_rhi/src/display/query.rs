//! Lists displays, their modes and the planes that can show them.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::fns::DisplayFns;
use super::known::KnownModes;
use super::rules::{check_mode_parameters, DisplayError};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::two_call::enumerate;

/// Direct access to the displays connected to a device's GPU.
pub struct Displays {
    pub(super) device: Arc<DeviceShared>,
    pub(super) fns: DisplayFns,
    pub(super) known_modes: KnownModes,
}

/// A display connected to the GPU.
#[derive(Clone, Debug)]
pub struct DisplayInfo {
    /// The handle, which lives as long as the instance.
    pub display: vk::DisplayKHR,
    /// The driver's name for it, such as the monitor and connector.
    pub name: String,
    /// Its size in millimeters.
    pub physical_dimensions: vk::Extent2D,
    /// Its native resolution in pixels.
    pub physical_resolution: vk::Extent2D,
    /// The transforms a plane surface on it may use.
    pub transforms: vk::SurfaceTransformFlagsKHR,
    /// Whether its planes may be restacked.
    pub plane_reorder_possible: bool,
    /// Whether it can refresh on its own, presenting only changes.
    pub persistent_content: bool,
}

/// A display plane and what it shows now.
#[derive(Clone, Copy, Debug)]
pub struct PlaneInfo {
    /// The display it shows now; null when none.
    pub current_display: vk::DisplayKHR,
    /// Where it sits now among that display's planes.
    pub current_stack_index: u32,
}

impl Displays {
    /// Display access through `device`'s GPU; its instance needs
    /// `VK_KHR_display`.
    pub fn new(device: &Arc<DeviceShared>) -> Result<Self, DisplayError> {
        Ok(Self {
            device: device.clone(),
            fns: DisplayFns::load(&device.instance)?,
            known_modes: KnownModes::default(),
        })
    }

    pub(super) fn physical(&self) -> vk::PhysicalDevice {
        self.device.physical_device
    }

    /// The displays connected to the GPU.
    pub fn displays(&self) -> Result<Vec<DisplayInfo>, VulkanError> {
        let physical = self.physical();
        let Some(properties2) = &self.fns.properties2 else {
            // SAFETY: `physical` came from this instance.
            let listed = unsafe {
                self.fns
                    .display
                    .get_physical_device_display_properties(physical)
            }
            .during("vkGetPhysicalDeviceDisplayPropertiesKHR")?;
            return Ok(listed.iter().map(display_info).collect());
        };
        let list = properties2.fp().get_physical_device_display_properties2_khr;
        let listed = enumerate(
            "vkGetPhysicalDeviceDisplayProperties2KHR",
            |count, array| {
                // SAFETY: `physical` came from this instance; `array` is null or
                // holds `count` default-initialized structs.
                unsafe { list(physical, count, array) }
            },
        )?;
        Ok(listed
            .iter()
            .map(|listed: &vk::DisplayProperties2KHR<'_>| display_info(&listed.display_properties))
            .collect())
    }

    /// The modes `display`, one of [`Self::displays`], offers.
    pub fn modes(
        &self,
        display: vk::DisplayKHR,
    ) -> Result<Vec<vk::DisplayModePropertiesKHR>, VulkanError> {
        self.check_display(display)?;
        let modes = self.list_modes(display)?;
        let handles = modes.iter().map(|mode| (display, mode.display_mode));
        self.known_modes.lock().extend(handles);
        Ok(modes)
    }

    /// The modes of `display`, which was checked.
    fn list_modes(
        &self,
        display: vk::DisplayKHR,
    ) -> Result<Vec<vk::DisplayModePropertiesKHR>, VulkanError> {
        let physical = self.physical();
        let _shared = self.device.instance.shared_displays();
        let Some(properties2) = &self.fns.properties2 else {
            // SAFETY: `display` belongs to `physical`, and no call has it to
            // itself.
            return unsafe {
                self.fns
                    .display
                    .get_display_mode_properties(physical, display)
            }
            .during("vkGetDisplayModePropertiesKHR");
        };
        let list = properties2.fp().get_display_mode_properties2_khr;
        let listed = enumerate("vkGetDisplayModeProperties2KHR", |count, array| {
            // SAFETY: as above; `array` is null or holds `count` structs.
            unsafe { list(physical, display, count, array) }
        })?;
        Ok(listed
            .iter()
            .map(|mode: &vk::DisplayModeProperties2KHR<'_>| mode.display_mode_properties)
            .collect())
    }

    /// The GPU's display planes, indexed by plane index.
    pub fn planes(&self) -> Result<Vec<PlaneInfo>, VulkanError> {
        let physical = self.physical();
        let Some(properties2) = &self.fns.properties2 else {
            // SAFETY: `physical` came from this instance.
            let listed = unsafe {
                self.fns
                    .display
                    .get_physical_device_display_plane_properties(physical)
            }
            .during("vkGetPhysicalDeviceDisplayPlanePropertiesKHR")?;
            return Ok(listed.iter().map(plane_info).collect());
        };
        let list = properties2
            .fp()
            .get_physical_device_display_plane_properties2_khr;
        let listed = enumerate(
            "vkGetPhysicalDeviceDisplayPlaneProperties2KHR",
            |count, array| {
                // SAFETY: as above; `array` is null or holds `count` structs.
                unsafe { list(physical, count, array) }
            },
        )?;
        Ok(listed
            .iter()
            .map(|plane: &vk::DisplayPlaneProperties2KHR<'_>| {
                plane_info(&plane.display_plane_properties)
            })
            .collect())
    }

    /// The displays plane `plane_index` can show.
    pub fn plane_displays(&self, plane_index: u32) -> Result<Vec<vk::DisplayKHR>, VulkanError> {
        self.check_plane(plane_index)?;
        // SAFETY: the plane index is in range for this physical device.
        unsafe {
            self.fns
                .display
                .get_display_plane_supported_displays(self.physical(), plane_index)
        }
        .during("vkGetDisplayPlaneSupportedDisplaysKHR")
    }

    /// What plane `plane_index` can do while showing `mode`, which came from
    /// this value's [`Self::modes`] or [`Self::create_mode`].
    pub fn plane_capabilities(
        &self,
        mode: vk::DisplayModeKHR,
        plane_index: u32,
    ) -> Result<vk::DisplayPlaneCapabilitiesKHR, VulkanError> {
        self.check_plane(plane_index)?;
        self.check_any_mode(mode)?;
        let physical = self.physical();
        let _exclusive = self.device.instance.exclusive_displays();
        let Some(properties2) = &self.fns.properties2 else {
            // SAFETY: `mode` belongs to a display of `physical`, and no other
            // call uses it meanwhile; the plane index is in range.
            return unsafe {
                self.fns
                    .display
                    .get_display_plane_capabilities(physical, mode, plane_index)
            }
            .during("vkGetDisplayPlaneCapabilitiesKHR");
        };
        let info = vk::DisplayPlaneInfo2KHR::default()
            .mode(mode)
            .plane_index(plane_index);
        let mut capabilities = vk::DisplayPlaneCapabilities2KHR::default();
        // SAFETY: as above; both structs are valid for the call.
        unsafe {
            (properties2.fp().get_display_plane_capabilities2_khr)(
                physical,
                &raw const info,
                &raw mut capabilities,
            )
        }
        .result()
        .during("vkGetDisplayPlaneCapabilities2KHR")?;
        Ok(capabilities.capabilities)
    }

    /// Adds a mode to `display`. Modes live as long as the display.
    pub fn create_mode(
        &self,
        display: vk::DisplayKHR,
        parameters: vk::DisplayModeParametersKHR,
    ) -> Result<vk::DisplayModeKHR, VulkanError> {
        self.check_display(display)?;
        check_mode_parameters(&parameters)?;
        let info = vk::DisplayModeCreateInfoKHR::default().parameters(parameters);
        let exclusive = self.device.instance.exclusive_displays();
        // SAFETY: `display` belongs to this physical device, and no other
        // call uses it meanwhile; the parameters were checked.
        let mode = unsafe {
            self.fns
                .display
                .create_display_mode(self.physical(), display, &info, None)
        }
        .during("vkCreateDisplayModeKHR")?;
        drop(exclusive);
        self.known_modes.lock().insert((display, mode));
        Ok(mode)
    }

    /// Refuses a plane index past the GPU's planes.
    fn check_plane(&self, plane_index: u32) -> Result<(), VulkanError> {
        if (plane_index as usize) < self.planes()?.len() {
            Ok(())
        } else {
            Err(DisplayError::Unsupported("plane index").into())
        }
    }
}

fn display_info(properties: &vk::DisplayPropertiesKHR<'_>) -> DisplayInfo {
    // SAFETY: the driver filled the name with a NUL-terminated string that
    // lives as long as the instance.
    let name = unsafe { properties.display_name_as_c_str() }
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    DisplayInfo {
        display: properties.display,
        name,
        physical_dimensions: properties.physical_dimensions,
        physical_resolution: properties.physical_resolution,
        transforms: properties.supported_transforms,
        plane_reorder_possible: properties.plane_reorder_possible == vk::TRUE,
        persistent_content: properties.persistent_content == vk::TRUE,
    }
}

fn plane_info(properties: &vk::DisplayPlanePropertiesKHR) -> PlaneInfo {
    PlaneInfo {
        current_display: properties.current_display,
        current_stack_index: properties.current_stack_index,
    }
}
