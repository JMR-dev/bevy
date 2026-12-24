//! The instance-level function tables for direct display access, loaded for
//! the display extensions the instance enabled.

use core::ffi::CStr;

use crate::instance::InstanceShared;

use super::rules::DisplayError;

/// Every instance extension for direct display access. Requesting them all
/// fails where the loader lacks one, such as `VK_EXT_acquire_xlib_display`
/// without Xlib.
pub const DISPLAY_EXTENSIONS: [&CStr; 6] = [
    ash::khr::display::NAME,
    ash::khr::get_display_properties2::NAME,
    ash::ext::direct_mode_display::NAME,
    ash::ext::acquire_drm_display::NAME,
    ash::ext::acquire_xlib_display::NAME,
    ash::ext::display_surface_counter::NAME,
];

pub(super) struct DisplayFns {
    pub(super) display: ash::khr::display::Instance,
    pub(super) properties2: Option<ash::khr::get_display_properties2::Instance>,
    pub(super) direct_mode: Option<ash::ext::direct_mode_display::Instance>,
    #[cfg(unix)]
    pub(super) drm: Option<ash::ext::acquire_drm_display::Instance>,
    pub(super) xlib: Option<ash::ext::acquire_xlib_display::Instance>,
    pub(super) surface_counter: Option<ash::ext::display_surface_counter::Instance>,
}

impl DisplayFns {
    /// Loads the tables, refusing an instance without `VK_KHR_display`.
    pub(super) fn load(instance: &InstanceShared) -> Result<Self, DisplayError> {
        let enabled = |name: &CStr| instance.enabled_extensions().contains(&name);
        if !enabled(ash::khr::display::NAME) {
            return Err(DisplayError::NeedsExtension("VK_KHR_display"));
        }
        let (entry, raw) = (&instance.entry, &instance.instance);
        Ok(Self {
            display: ash::khr::display::Instance::new(entry, raw),
            properties2: enabled(ash::khr::get_display_properties2::NAME)
                .then(|| ash::khr::get_display_properties2::Instance::new(entry, raw)),
            direct_mode: enabled(ash::ext::direct_mode_display::NAME)
                .then(|| ash::ext::direct_mode_display::Instance::new(entry, raw)),
            #[cfg(unix)]
            drm: enabled(ash::ext::acquire_drm_display::NAME)
                .then(|| ash::ext::acquire_drm_display::Instance::new(entry, raw)),
            xlib: enabled(ash::ext::acquire_xlib_display::NAME)
                .then(|| ash::ext::acquire_xlib_display::Instance::new(entry, raw)),
            surface_counter: enabled(ash::ext::display_surface_counter::NAME)
                .then(|| ash::ext::display_surface_counter::Instance::new(entry, raw)),
        })
    }
}

/// The table, or a refusal naming the extension it needs.
pub(super) fn needs<'a, T>(
    table: Option<&'a T>,
    name: &'static str,
) -> Result<&'a T, DisplayError> {
    table.ok_or(DisplayError::NeedsExtension(name))
}
