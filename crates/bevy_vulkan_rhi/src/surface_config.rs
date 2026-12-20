//! Pure swapchain configuration choices, kept free of Vulkan calls so they can be unit tested.

use ash::vk;

/// Environment variable that overrides the present mode: `fifo`, `fifo_relaxed`, `mailbox` or `immediate`.
pub const PRESENT_MODE_ENV: &str = "BEVY_VULKAN_PRESENT_MODE";

/// Picks an sRGB 8-bit BGRA or RGBA format if offered, otherwise the first format.
pub fn choose_surface_format(formats: &[vk::SurfaceFormatKHR]) -> Option<vk::SurfaceFormatKHR> {
    let preferred = [vk::Format::B8G8R8A8_SRGB, vk::Format::R8G8B8A8_SRGB];
    formats
        .iter()
        .find(|candidate| {
            preferred.contains(&candidate.format)
                && candidate.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .or_else(|| formats.first())
        .copied()
}

/// Parses a [`PRESENT_MODE_ENV`] value. Returns `None` for an unknown name.
pub fn parse_present_mode(name: &str) -> Option<vk::PresentModeKHR> {
    match name.to_ascii_lowercase().as_str() {
        "fifo" => Some(vk::PresentModeKHR::FIFO),
        "fifo_relaxed" => Some(vk::PresentModeKHR::FIFO_RELAXED),
        "mailbox" => Some(vk::PresentModeKHR::MAILBOX),
        "immediate" => Some(vk::PresentModeKHR::IMMEDIATE),
        _ => None,
    }
}

/// Uses `requested` when the surface offers it, and FIFO (always available) otherwise.
pub fn choose_present_mode(
    available: &[vk::PresentModeKHR],
    requested: Option<vk::PresentModeKHR>,
) -> vk::PresentModeKHR {
    requested
        .filter(|mode| available.contains(mode))
        .unwrap_or(vk::PresentModeKHR::FIFO)
}

/// Returns the swapchain extent, or `None` when the window has no area to draw into.
pub fn choose_extent(
    capabilities: &vk::SurfaceCapabilitiesKHR,
    window_width: u32,
    window_height: u32,
) -> Option<vk::Extent2D> {
    let extent = if capabilities.current_extent.width == u32::MAX {
        let min = capabilities.min_image_extent;
        let max = capabilities.max_image_extent;
        vk::Extent2D {
            width: window_width.clamp(min.width, max.width),
            height: window_height.clamp(min.height, max.height),
        }
    } else {
        capabilities.current_extent
    };
    let has_area = extent.width > 0 && extent.height > 0;
    has_area.then_some(extent)
}

/// Requests one image more than the minimum, within the surface's limit (0 means no limit).
pub fn choose_image_count(capabilities: &vk::SurfaceCapabilitiesKHR) -> u32 {
    let desired = capabilities.min_image_count + 1;
    if capabilities.max_image_count == 0 {
        desired
    } else {
        desired.min(capabilities.max_image_count)
    }
}

/// Whether the surface now dictates a different extent than the swapchain was built with.
///
/// X11 reports the window's real size, which can lag a requested resize; a
/// swapchain built in between keeps the stale size until rebuilt. A surface
/// with an undefined extent (Wayland) lets the swapchain set the size, so it never
/// reports a change here.
pub fn surface_extent_changed(current_extent: vk::Extent2D, built_extent: vk::Extent2D) -> bool {
    current_extent.width != u32::MAX && current_extent != built_extent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(format: vk::Format) -> vk::SurfaceFormatKHR {
        vk::SurfaceFormatKHR {
            format,
            color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
        }
    }

    fn capabilities(
        current: (u32, u32),
        min: (u32, u32),
        max: (u32, u32),
    ) -> vk::SurfaceCapabilitiesKHR {
        vk::SurfaceCapabilitiesKHR {
            current_extent: vk::Extent2D {
                width: current.0,
                height: current.1,
            },
            min_image_extent: vk::Extent2D {
                width: min.0,
                height: min.1,
            },
            max_image_extent: vk::Extent2D {
                width: max.0,
                height: max.1,
            },
            min_image_count: 2,
            max_image_count: 0,
            ..Default::default()
        }
    }

    #[test]
    fn prefers_srgb_bgra() {
        let formats = [
            format(vk::Format::A2B10G10R10_UNORM_PACK32),
            format(vk::Format::B8G8R8A8_SRGB),
        ];
        assert_eq!(choose_surface_format(&formats), Some(formats[1]));
    }

    #[test]
    fn accepts_srgb_rgba() {
        let formats = [
            format(vk::Format::B8G8R8A8_UNORM),
            format(vk::Format::R8G8B8A8_SRGB),
        ];
        assert_eq!(choose_surface_format(&formats), Some(formats[1]));
    }

    #[test]
    fn falls_back_to_first_format() {
        let formats = [
            format(vk::Format::B8G8R8A8_UNORM),
            format(vk::Format::R8G8B8A8_UNORM),
        ];
        assert_eq!(choose_surface_format(&formats), Some(formats[0]));
    }

    #[test]
    fn ignores_srgb_format_in_other_color_space() {
        let extended = vk::SurfaceFormatKHR {
            format: vk::Format::B8G8R8A8_SRGB,
            color_space: vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT,
        };
        let formats = [format(vk::Format::B8G8R8A8_UNORM), extended];
        assert_eq!(choose_surface_format(&formats), Some(formats[0]));
    }

    #[test]
    fn no_formats_gives_none() {
        assert_eq!(choose_surface_format(&[]), None);
    }

    #[test]
    fn parses_present_mode_names_case_insensitively() {
        assert_eq!(
            parse_present_mode("MAILBOX"),
            Some(vk::PresentModeKHR::MAILBOX)
        );
        assert_eq!(
            parse_present_mode("immediate"),
            Some(vk::PresentModeKHR::IMMEDIATE)
        );
        assert_eq!(parse_present_mode("fifo"), Some(vk::PresentModeKHR::FIFO));
        assert_eq!(
            parse_present_mode("fifo_relaxed"),
            Some(vk::PresentModeKHR::FIFO_RELAXED)
        );
        assert_eq!(parse_present_mode("vsync-ish"), None);
    }

    #[test]
    fn uses_requested_present_mode_when_available() {
        let available = [vk::PresentModeKHR::FIFO, vk::PresentModeKHR::MAILBOX];
        let chosen = choose_present_mode(&available, Some(vk::PresentModeKHR::MAILBOX));
        assert_eq!(chosen, vk::PresentModeKHR::MAILBOX);
    }

    #[test]
    fn falls_back_to_fifo_when_request_unavailable() {
        let available = [vk::PresentModeKHR::FIFO];
        let chosen = choose_present_mode(&available, Some(vk::PresentModeKHR::IMMEDIATE));
        assert_eq!(chosen, vk::PresentModeKHR::FIFO);
    }

    #[test]
    fn defaults_to_fifo() {
        let available = [vk::PresentModeKHR::MAILBOX, vk::PresentModeKHR::FIFO];
        assert_eq!(
            choose_present_mode(&available, None),
            vk::PresentModeKHR::FIFO
        );
    }

    #[test]
    fn uses_current_extent_when_defined() {
        let caps = capabilities((800, 600), (1, 1), (4096, 4096));
        let extent = choose_extent(&caps, 1024, 768);
        assert_eq!(
            extent,
            Some(vk::Extent2D {
                width: 800,
                height: 600
            })
        );
    }

    #[test]
    fn clamps_window_size_when_current_extent_is_undefined() {
        // Wayland reports u32::MAX: the swapchain decides the window size.
        let caps = capabilities((u32::MAX, u32::MAX), (16, 16), (1920, 1080));
        let extent = choose_extent(&caps, 2560, 8);
        assert_eq!(
            extent,
            Some(vk::Extent2D {
                width: 1920,
                height: 16
            })
        );
    }

    #[test]
    fn zero_current_extent_gives_none() {
        // X11 reports a zero extent for a minimized window.
        let caps = capabilities((0, 0), (0, 0), (4096, 4096));
        assert_eq!(choose_extent(&caps, 800, 600), None);
    }

    #[test]
    fn zero_window_size_gives_none_when_current_extent_is_undefined() {
        let caps = capabilities((u32::MAX, u32::MAX), (0, 0), (4096, 4096));
        assert_eq!(choose_extent(&caps, 0, 600), None);
    }

    #[test]
    fn image_count_is_min_plus_one_when_unbounded() {
        let caps = capabilities((1, 1), (1, 1), (1, 1));
        assert_eq!(choose_image_count(&caps), 3);
    }

    #[test]
    fn image_count_respects_maximum() {
        let mut caps = capabilities((1, 1), (1, 1), (1, 1));
        caps.max_image_count = 2;
        assert_eq!(choose_image_count(&caps), 2);
    }

    fn extent(width: u32, height: u32) -> vk::Extent2D {
        vk::Extent2D { width, height }
    }

    #[test]
    fn surface_extent_unchanged_when_equal() {
        assert!(!surface_extent_changed(extent(800, 600), extent(800, 600)));
    }

    #[test]
    fn surface_extent_changed_when_x11_caught_up_with_a_resize() {
        assert!(surface_extent_changed(
            extent(1530, 860),
            extent(2040, 1148)
        ));
    }

    #[test]
    fn undefined_surface_extent_never_reports_a_change() {
        let undefined = extent(u32::MAX, u32::MAX);
        assert!(!surface_extent_changed(undefined, extent(2048, 1152)));
    }
}
