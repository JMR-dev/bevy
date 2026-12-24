//! Device tests for direct display access. They only query: they find
//! displays, modes and planes, make a plane surface, and look displays up
//! by DRM connector and `RandR` output, but never take a display from the
//! compositor. Only drivers with `VK_KHR_display` run them.

use core::time::Duration;
use std::sync::mpsc;

use ash::vk;

use super::{DisplayError, Displays, PlaneSurfaceDesc, DISPLAY_EXTENSIONS};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{skip, support_for, test_device, test_device_on, TestDevice};

/// A device on an instance with `extensions`, and its displays; `None` with
/// a skip line when the loader or driver lacks them.
fn displays_on(
    test_name: &'static str,
    extensions: &[&'static core::ffi::CStr],
    request: &DeviceRequest,
) -> Option<(TestDevice, Displays)> {
    let test = test_device_on(test_name, extensions, request)?;
    let displays = Displays::new(&test.device).expect("display tables");
    match displays.displays() {
        Ok(found) if !found.is_empty() => Some((test, displays)),
        outcome => {
            skip(test_name, &format_args!("no displays: {outcome:?}"));
            test.finish();
            None
        }
    }
}

/// The first display, its first mode and a plane that can show it.
fn display_mode_plane(displays: &Displays) -> (vk::DisplayKHR, vk::DisplayModePropertiesKHR, u32) {
    let display = displays.displays().unwrap()[0].display;
    let mode = displays.modes(display).unwrap()[0];
    let plane = (0..displays.planes().unwrap().len() as u32)
        .find(|&plane| displays.plane_displays(plane).unwrap().contains(&display))
        .expect("a plane for the display");
    (display, mode, plane)
}

fn names(displays: &Displays) -> Vec<String> {
    let mut names: Vec<String> = displays
        .displays()
        .unwrap()
        .into_iter()
        .map(|display| display.name)
        .collect();
    names.sort();
    names
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_an_instance_without_display_support() {
    let Some(test) = test_device("refuses_an_instance_without_display_support") else {
        return;
    };
    assert!(matches!(
        Displays::new(&test.device),
        Err(DisplayError::NeedsExtension("VK_KHR_display"))
    ));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn lists_displays_modes_and_planes() {
    let test_name = "lists_displays_modes_and_planes";
    let request = DeviceRequest::default();
    let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
        return;
    };
    let with_properties2 = listing(&displays);
    assert!(with_properties2.names.iter().all(|name| !name.is_empty()));
    assert!(with_properties2.refresh_rate > 0);
    assert!(with_properties2.max_dst_width > 0);
    let (display, mode, plane) = display_mode_plane(&displays);
    let made = displays.create_mode(display, mode.parameters).unwrap();
    assert_ne!(made, vk::DisplayModeKHR::null());
    // A made mode works like a listed one.
    let capabilities = displays.plane_capabilities(made, plane).unwrap();
    assert!(capabilities.max_dst_extent.width > 0);
    drop(displays);
    test.finish();

    // The same without VK_KHR_get_display_properties2.
    let plain = [ash::khr::display::NAME];
    let Some((test, displays)) = displays_on(test_name, &plain, &request) else {
        return;
    };
    assert_eq!(listing(&displays), with_properties2);
    drop(displays);
    test.finish();
}

/// What both query paths must agree on.
#[derive(Debug, PartialEq)]
struct Listing {
    names: Vec<String>,
    planes: usize,
    refresh_rate: u32,
    max_dst_width: u32,
}

fn listing(displays: &Displays) -> Listing {
    let (_, mode, plane) = display_mode_plane(displays);
    let capabilities = displays
        .plane_capabilities(mode.display_mode, plane)
        .unwrap();
    Listing {
        names: names(displays),
        planes: displays.planes().unwrap().len(),
        refresh_rate: mode.parameters.refresh_rate,
        max_dst_width: capabilities.max_dst_extent.width,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn makes_a_surface_on_a_display_plane() {
    let test_name = "makes_a_surface_on_a_display_plane";
    let request = DeviceRequest::default();
    let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
        return;
    };
    let (display, mode, plane) = display_mode_plane(&displays);
    let stack_index = displays.planes().unwrap()[plane as usize].current_stack_index;
    let desc = PlaneSurfaceDesc {
        mode: mode.display_mode,
        plane_index: plane,
        stack_index,
        transform: vk::SurfaceTransformFlagsKHR::IDENTITY,
        alpha: vk::DisplayPlaneAlphaFlagsKHR::OPAQUE,
        global_alpha: 1.0,
        extent: mode.parameters.visible_region,
    };
    let surface = displays.create_plane_surface(display, &desc).unwrap();
    let counters = displays.surface_counters(&surface).unwrap();
    assert!(
        counters.contains(vk::SurfaceCounterFlagsEXT::VBLANK),
        "{counters:?}"
    );

    let rotated = PlaneSurfaceDesc {
        transform: vk::SurfaceTransformFlagsKHR::HORIZONTAL_MIRROR_ROTATE_270,
        ..desc
    };
    assert!(matches!(
        displays.create_plane_surface(display, &rotated),
        Err(VulkanError::Display(DisplayError::Unsupported("transform")))
    ));
    drop(surface);
    drop(displays);
    test.finish();
}

/// The part of a display request that was refused as unsupported.
fn unsupported<T>(result: Result<T, VulkanError>) -> &'static str {
    match result.map(drop) {
        Err(VulkanError::Display(DisplayError::Unsupported(what))) => what,
        other => panic!("expected an unsupported choice, got {other:?}"),
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_displays_and_modes_the_gpu_does_not_list() {
    let test_name = "refuses_displays_and_modes_the_gpu_does_not_list";
    let request = DeviceRequest::default();
    let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
        return;
    };
    let (display, mode, plane) = display_mode_plane(&displays);
    let never_refreshes = vk::DisplayModeParametersKHR {
        refresh_rate: 0,
        ..mode.parameters
    };
    assert_eq!(
        unsupported(displays.create_mode(display, never_refreshes)),
        "mode size or refresh rate"
    );
    let no_display = vk::DisplayKHR::null();
    let made = displays.create_mode(no_display, mode.parameters);
    assert_eq!(unsupported(made), "display");
    assert_eq!(unsupported(displays.modes(no_display)), "display");
    assert_eq!(unsupported(displays.release_display(no_display)), "display");
    let no_mode = vk::DisplayModeKHR::null();
    let capabilities = displays.plane_capabilities(no_mode, plane);
    assert_eq!(unsupported(capabilities), "mode");
    let desc = PlaneSurfaceDesc {
        mode: no_mode,
        plane_index: plane,
        stack_index: 0,
        transform: vk::SurfaceTransformFlagsKHR::IDENTITY,
        alpha: vk::DisplayPlaneAlphaFlagsKHR::OPAQUE,
        global_alpha: 1.0,
        extent: mode.parameters.visible_region,
    };
    let surface = displays.create_plane_surface(display, &desc);
    assert_eq!(unsupported(surface), "mode");
    drop(displays);
    test.finish();
}

/// As [`displays_on`], with display control enabled.
fn displays_with_control(test_name: &'static str) -> Option<(TestDevice, Displays)> {
    let control = [ash::ext::display_control::NAME, ash::khr::swapchain::NAME];
    support_for(test_name, &control, &[])?;
    let mut request = DeviceRequest::default();
    request.extensions.extend(control);
    displays_on(test_name, &DISPLAY_EXTENSIONS, &request)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_to_control_a_display_the_gpu_does_not_list() {
    let test_name = "refuses_to_control_a_display_the_gpu_does_not_list";
    let Some((test, displays)) = displays_with_control(test_name) else {
        return;
    };
    let no_display = vk::DisplayKHR::null();
    let fence = displays.register_first_pixel_out(no_display);
    assert_eq!(unsupported(fence), "display");
    let powered = displays.set_power_state(no_display, vk::DisplayPowerStateEXT::ON);
    assert_eq!(unsupported(powered), "display");
    drop(displays);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn registers_a_hotplug_fence() {
    let Some((test, displays)) = displays_with_control("registers_a_hotplug_fence") else {
        return;
    };
    let fence = displays.register_hotplug_event().unwrap();
    assert!(!fence.is_signaled().unwrap());
    drop(fence);
    drop(displays);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_display_control_without_the_extension() {
    let test_name = "refuses_display_control_without_the_extension";
    let request = DeviceRequest::default();
    let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
        return;
    };
    assert!(matches!(
        displays.register_hotplug_event(),
        Err(VulkanError::Display(DisplayError::NeedsExtension(
            "VK_EXT_display_control"
        )))
    ));
    drop(displays);
    test.finish();
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::display::drm_test_support::{connected_connectors, NoCard};
    use crate::display::randr_test_support::{with_randr_screen, RandrScreen};

    /// Looks up every output: each maps to a known display or to none, or,
    /// with no GPU behind the server (Xwayland), the call reports an error.
    #[expect(unsafe_code, reason = "passes an open X connection")]
    fn check_randr_lookups(displays: &Displays, screen: &RandrScreen) {
        assert!(!screen.outputs.is_empty());
        let listed = displays.displays().unwrap();
        for &output in &screen.outputs {
            // SAFETY: the connection stays open while the screen is lent.
            let found = unsafe { displays.randr_output_display(screen.connection, output) };
            match (screen.providers, found) {
                (0, Err(VulkanError::Call { call, .. })) => {
                    assert_eq!(call, "vkGetRandROutputDisplayEXT");
                }
                (0, unexpected) => panic!("Xwayland output {output}: {unexpected:?}"),
                (_, found) => {
                    let found = found.unwrap();
                    let known = |display: vk::DisplayKHR| {
                        listed.iter().any(|known| known.display == display)
                    };
                    assert!(found.is_none_or(known), "output {output}: {found:?}");
                }
            }
        }
    }

    #[test]
    #[ignore = "needs a Vulkan device"]
    fn looks_up_displays_by_randr_output() {
        let test_name = "looks_up_displays_by_randr_output";
        let request = DeviceRequest::default();
        let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
            return;
        };
        if let Err(reason) = with_randr_screen(|screen| check_randr_lookups(&displays, screen)) {
            skip(test_name, &reason);
        }
        drop(displays);
        test.finish();
    }

    #[test]
    #[ignore = "needs a Vulkan device"]
    fn refuses_to_take_over_a_display_the_gpu_does_not_list() {
        let test_name = "refuses_to_take_over_a_display_the_gpu_does_not_list";
        let request = DeviceRequest::default();
        let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
            return;
        };
        // Not a card, so nothing could be taken over even without the refusal.
        let not_a_card = std::fs::File::open("/dev/null").unwrap();
        let no_card = std::os::fd::AsFd::as_fd(&not_a_card);
        let taken = displays.acquire_drm_display(no_card, vk::DisplayKHR::null());
        assert_eq!(unsupported(taken), "display");
        drop(displays);
        test.finish();
    }

    #[test]
    #[ignore = "needs a Vulkan device"]
    fn finds_the_display_on_a_drm_connector() {
        let test_name = "finds_the_display_on_a_drm_connector";
        let request = DeviceRequest::default();
        let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
            return;
        };
        let vendor = test.device.properties().vendor_id;
        let (card, connectors) = match connected_connectors(vendor) {
            Ok(found) => found,
            Err(NoCard(reason)) => {
                skip(test_name, &reason);
                drop(displays);
                test.finish();
                return;
            }
        };
        let listed = displays.displays().unwrap();
        for connector in connectors {
            let found = displays
                .drm_display(std::os::fd::AsFd::as_fd(&card), connector)
                .unwrap();
            let display = found.expect("a display on a connected connector");
            assert!(listed.iter().any(|known| known.display == display));
        }
        drop(displays);
        test.finish();
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_mode_query_waits_for_other_display_calls() {
    let test_name = "a_mode_query_waits_for_other_display_calls";
    let request = DeviceRequest::default();
    let Some((test, displays)) = displays_on(test_name, &DISPLAY_EXTENSIONS, &request) else {
        return;
    };
    let (_, mode, plane) = display_mode_plane(&displays);
    let query = || displays.plane_capabilities(mode.display_mode, plane);
    let (answer, answered) = mpsc::channel();
    std::thread::scope(|scope| {
        let other_call = test.device.instance.exclusive_displays();
        scope.spawn(move || answer.send(query().is_ok()).unwrap());
        let early = answered.recv_timeout(Duration::from_secs(1));
        drop(other_call);
        assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
        assert_eq!(answered.recv_timeout(Duration::from_secs(10)), Ok(true));
    });
    drop(displays);
    test.finish();
}
