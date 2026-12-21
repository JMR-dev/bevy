//! Chooses the instance extensions to enable, kept free of Vulkan calls so it
//! can be unit tested.

use alloc::vec::Vec;
use core::ffi::CStr;

use crate::capabilities::extension_info::{ExtensionKind, Platform};
use crate::capabilities::registry::extension;
use crate::capabilities::resolver::{
    resolve_extensions, ResolveError, ResolveRequest, ResolvedExtensions,
};
use crate::instance::INSTANCE_API_VERSION;

/// Enabled when offered on any instance: richer surface queries, HDR and
/// wide-gamut color spaces, and per-present-mode surface queries.
const PRESENTATION_EXTRAS: [&CStr; 3] = [
    ash::khr::get_surface_capabilities2::NAME,
    ash::ext::swapchain_colorspace::NAME,
    ash::ext::surface_maintenance1::NAME,
];

/// Also enabled when offered on a headless instance, for swapchains
/// without a window.
const HEADLESS_EXTRAS: [&CStr; 1] = [ash::ext::headless_surface::NAME];

/// What decides the instance extensions.
#[derive(Clone, Copy, Debug, Default)]
pub struct InstanceExtensionInput<'a> {
    /// The window system's surface extensions; empty for a headless instance.
    pub surface: &'a [&'static CStr],
    /// Extensions the caller requires.
    pub requested: &'a [&'a CStr],
    /// What the loader and the enabled layers offer.
    pub available: &'a [&'a CStr],
    /// Whether to enable `VK_EXT_debug_utils`.
    pub debug_utils: bool,
    /// Whether to enable `VK_EXT_layer_settings`.
    pub layer_settings: bool,
}

/// Resolves the instance extensions: the surface and requested ones and the
/// debugging aids are required; the extras are added only when offered.
pub fn choose_instance_extensions(
    input: &InstanceExtensionInput<'_>,
) -> Result<ResolvedExtensions, ResolveError> {
    let mut wanted: Vec<&CStr> = input.surface.to_vec();
    wanted.extend_from_slice(input.requested);
    if input.debug_utils {
        wanted.push(ash::ext::debug_utils::NAME);
    }
    if input.layer_settings {
        wanted.push(ash::ext::layer_settings::NAME);
    }
    let headless: &[&CStr] = if input.surface.is_empty() {
        &HEADLESS_EXTRAS
    } else {
        &[]
    };
    let extras = PRESENTATION_EXTRAS.iter().chain(headless);
    wanted.extend(extras.filter(|name| input.available.contains(name)));
    resolve_extensions(&ResolveRequest {
        kind: ExtensionKind::Instance,
        requested: &wanted,
        available: input.available,
        api_version: INSTANCE_API_VERSION,
        instance_extensions: &[],
        platforms: &allowed_platforms(input.surface.iter().chain(input.requested)),
    })
}

/// The platforms allowed: those of the window system's surface extensions
/// and of extensions the caller names outright.
fn allowed_platforms<'a>(named: impl Iterator<Item = &'a &'a CStr>) -> Vec<Platform> {
    named.filter_map(|name| extension(name)?.platform).collect()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use core::ffi::CStr;

    use super::*;
    use crate::capabilities::resolver::ResolveError;

    const WAYLAND: &[&CStr] = &[ash::khr::surface::NAME, ash::khr::wayland_surface::NAME];

    fn everything() -> Vec<&'static CStr> {
        vec![
            ash::khr::surface::NAME,
            ash::khr::wayland_surface::NAME,
            ash::khr::get_surface_capabilities2::NAME,
            ash::ext::swapchain_colorspace::NAME,
            ash::ext::headless_surface::NAME,
            ash::ext::surface_maintenance1::NAME,
            ash::ext::debug_utils::NAME,
            ash::ext::layer_settings::NAME,
        ]
    }

    fn sorted(mut names: Vec<&'static CStr>) -> Vec<&'static CStr> {
        names.sort();
        names
    }

    fn choose(input: &InstanceExtensionInput<'_>) -> Vec<&'static CStr> {
        sorted(choose_instance_extensions(input).unwrap().enabled)
    }

    #[test]
    fn a_window_gets_its_surface_extensions_and_presentation_extras() {
        let available = everything();
        let input = InstanceExtensionInput {
            surface: WAYLAND,
            available: &available,
            ..InstanceExtensionInput::default()
        };
        assert_eq!(
            choose(&input),
            sorted(vec![
                ash::khr::surface::NAME,
                ash::khr::wayland_surface::NAME,
                ash::khr::get_surface_capabilities2::NAME,
                ash::ext::swapchain_colorspace::NAME,
                ash::ext::surface_maintenance1::NAME,
            ])
        );
    }

    #[test]
    fn headless_gets_the_headless_surface_and_presentation_extras_when_offered() {
        let available = everything();
        let input = InstanceExtensionInput {
            available: &available,
            ..InstanceExtensionInput::default()
        };
        assert_eq!(
            choose(&input),
            sorted(vec![
                ash::khr::surface::NAME,
                ash::ext::headless_surface::NAME,
                ash::khr::get_surface_capabilities2::NAME,
                ash::ext::swapchain_colorspace::NAME,
                ash::ext::surface_maintenance1::NAME,
            ])
        );
    }

    #[test]
    fn optional_extensions_that_are_missing_are_left_out() {
        let input = InstanceExtensionInput {
            surface: WAYLAND,
            available: WAYLAND,
            ..InstanceExtensionInput::default()
        };
        assert_eq!(choose(&input), sorted(WAYLAND.to_vec()));
        assert!(choose(&InstanceExtensionInput::default()).is_empty());
    }

    #[test]
    fn debugging_aids_are_added_when_asked_for() {
        let available = everything();
        let input = InstanceExtensionInput {
            available: &available,
            debug_utils: true,
            layer_settings: true,
            ..InstanceExtensionInput::default()
        };
        let chosen = choose(&input);
        assert!(chosen.contains(&ash::ext::debug_utils::NAME));
        assert!(chosen.contains(&ash::ext::layer_settings::NAME));
    }

    #[test]
    fn a_requested_platform_extension_is_allowed_without_a_window() {
        let requested = [ash::ext::acquire_xlib_display::NAME];
        let mut available = everything();
        available.extend([
            ash::ext::acquire_xlib_display::NAME,
            ash::ext::direct_mode_display::NAME,
            ash::khr::display::NAME,
        ]);
        let input = InstanceExtensionInput {
            requested: &requested,
            available: &available,
            ..InstanceExtensionInput::default()
        };
        let chosen = choose(&input);
        assert!(chosen.contains(&ash::ext::acquire_xlib_display::NAME));
        assert!(chosen.contains(&ash::ext::direct_mode_display::NAME));
    }

    #[test]
    fn requested_extensions_are_required() {
        let requested = [ash::khr::display::NAME];
        let available = everything();
        let input = InstanceExtensionInput {
            requested: &requested,
            available: &available,
            ..InstanceExtensionInput::default()
        };
        assert_eq!(
            choose_instance_extensions(&input).unwrap_err(),
            ResolveError::Unavailable(ash::khr::display::NAME)
        );
    }
}
