//! Surfaces that show images on a display plane directly, and the counters
//! such a surface offers.

use alloc::boxed::Box;

use ash::vk;

use super::fns::needs;
use super::query::Displays;
use super::rules::{check_plane_surface, DisplayError, PlaneOffer, PlaneSurfaceDesc};
use crate::error::{VkResultExt, VulkanError};
use crate::surface::WindowSurface;

impl Displays {
    /// A surface showing images on `display` through the plane, mode and
    /// placement in `desc`, refused if the display or plane can't do them.
    pub fn create_plane_surface(
        &self,
        display: vk::DisplayKHR,
        desc: &PlaneSurfaceDesc,
    ) -> Result<WindowSurface, VulkanError> {
        self.check_plane_surface(display, desc)?;
        let info = vk::DisplaySurfaceCreateInfoKHR::default()
            .display_mode(desc.mode)
            .plane_index(desc.plane_index)
            .plane_stack_index(desc.stack_index)
            .transform(desc.transform)
            .global_alpha(desc.global_alpha)
            .alpha_mode(desc.alpha)
            .image_extent(desc.extent);
        let shared = self.device.instance.shared_displays();
        // SAFETY: the checks above match `info` to what the display, mode
        // and plane offer, and no call has the mode to itself.
        let surface = unsafe { self.fns.display.create_display_plane_surface(&info, None) }
            .during("vkCreateDisplayPlaneSurfaceKHR")?;
        drop(shared);
        Ok(WindowSurface::from_raw(
            &self.device.instance,
            surface,
            Box::new(()),
        ))
    }

    /// The counters a display surface offers, such as vertical blanks.
    pub fn surface_counters(
        &self,
        surface: &WindowSurface,
    ) -> Result<vk::SurfaceCounterFlagsEXT, VulkanError> {
        let counter = needs(
            self.fns.surface_counter.as_ref(),
            "VK_EXT_display_surface_counter",
        )?;
        self.device.ensure_can_present_to(surface)?;
        let mut capabilities = vk::SurfaceCapabilities2EXT::default();
        let _shared = surface.shared();
        // SAFETY: the physical device can present to the surface, and no
        // call has it to itself.
        unsafe {
            (counter.fp().get_physical_device_surface_capabilities2_ext)(
                self.physical(),
                surface.raw(),
                &raw mut capabilities,
            )
        }
        .result()
        .during("vkGetPhysicalDeviceSurfaceCapabilities2EXT")?;
        Ok(capabilities.supported_surface_counters)
    }

    fn check_plane_surface(
        &self,
        display: vk::DisplayKHR,
        desc: &PlaneSurfaceDesc,
    ) -> Result<(), VulkanError> {
        let planes = self.planes()?;
        let Some(plane) = planes.get(desc.plane_index as usize) else {
            return Err(DisplayError::Unsupported("plane index").into());
        };
        let displays = self.displays()?;
        let Some(info) = displays.iter().find(|info| info.display == display) else {
            return Err(DisplayError::Unsupported("display").into());
        };
        self.check_mode(display, desc.mode)?;
        let plane_displays = self.plane_displays(desc.plane_index)?;
        let capabilities = self.plane_capabilities(desc.mode, desc.plane_index)?;
        let offer = PlaneOffer {
            display,
            plane_count: planes.len() as u32,
            plane_displays: &plane_displays,
            current_stack_index: plane.current_stack_index,
            reorder_possible: info.plane_reorder_possible,
            transforms: info.transforms,
            alpha: capabilities.supported_alpha,
            max_extent: self.device.limits().max_image_dimension2_d,
        };
        Ok(check_plane_surface(desc, &offer)?)
    }
}
