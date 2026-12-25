//! Setting sample locations (`VK_EXT_sample_locations`) and, inside
//! dynamic rendering, where attachments land in shader outputs and inputs
//! (`VK_KHR_dynamic_rendering_local_read`).

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::DynamicState as S;

use super::queue_rules::GRAPHICS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, is_one_sample_count, sample_location_grid};
use crate::error::VulkanError;
use crate::non_empty::non_empty;

/// Custom sample locations for each pixel of a grid.
#[derive(Clone, Copy, Debug)]
pub struct SampleLocations<'a> {
    /// The samples per pixel, one count.
    pub per_pixel: vk::SampleCountFlags,
    /// The pixels the pattern covers before it repeats.
    pub grid: vk::Extent2D,
    /// `per_pixel` locations for each grid pixel, row by row.
    pub locations: &'a [vk::SampleLocationEXT],
}

/// Where each attachment goes in shader inputs, for local reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputAttachmentIndices<'a> {
    /// One input attachment index per color attachment, or
    /// `vk::ATTACHMENT_UNUSED`.
    pub colors: &'a [u32],
    /// The depth attachment's index; `None` for one without an index.
    pub depth: Option<u32>,
    /// The stencil attachment's index, which may be the depth attachment's;
    /// `None` for one without an index.
    pub stencil: Option<u32>,
}

impl CommandRecorder<'_> {
    /// Sets custom sample locations: a count the device supports, a grid
    /// that divides its largest one for that count, and every location.
    pub fn set_sample_locations(
        &mut self,
        locations: &SampleLocations<'_>,
    ) -> Result<(), VulkanError> {
        self.require_queue(GRAPHICS)?;
        let device = self.device_shared();
        let supported = extension_properties::<vk::PhysicalDeviceSampleLocationsPropertiesEXT>(
            device,
            ash::ext::sample_locations::NAME,
        )
        .ok_or(CommandError::NeedsExtension("VK_EXT_sample_locations"))?
        .sample_location_sample_counts;
        if !is_one_sample_count(locations.per_pixel) {
            return Err(CommandError::SampleCount("name one sample count").into());
        }
        if !supported.contains(locations.per_pixel) {
            return Err(CommandError::SampleCount("sample locations at that count").into());
        }
        let max_grid = sample_location_grid(device, locations.per_pixel)
            .ok_or(CommandError::NeedsExtension("VK_EXT_sample_locations"))?;
        check_sample_locations(locations, max_grid)?;
        let set = device
            .extension_fns
            .sample_locations
            .as_ref()
            .ok_or(CommandError::NeedsExtension("VK_EXT_sample_locations"))?;
        let info = vk::SampleLocationsInfoEXT::default()
            .sample_locations_per_pixel(locations.per_pixel)
            .sample_location_grid_size(locations.grid)
            .sample_locations(locations.locations);
        // SAFETY: the extension is on; the count, grid and locations were
        // checked against the device.
        unsafe { set.cmd_set_sample_locations(self.raw(), &info) };
        self.dynamic.set(S::SAMPLE_LOCATIONS_EXT);
        Ok(())
    }

    /// Sets the fragment output location of each color attachment, or
    /// `vk::ATTACHMENT_UNUSED`. Needs `dynamicRenderingLocalRead`, inside
    /// dynamic rendering this list began, with one entry per color
    /// attachment.
    pub fn set_rendering_attachment_locations(
        &mut self,
        locations: &[u32],
    ) -> Result<(), VulkanError> {
        self.require_local_read(locations.len())?;
        let max = self.device_shared().limits().max_color_attachments;
        check_indices(locations, max, "maxColorAttachments")?;
        let mut info = vk::RenderingAttachmentLocationInfoKHR::default();
        if let Some(locations) = non_empty(locations) {
            info = info.color_attachment_locations(locations);
        }
        let functions = self.local_read_fns()?;
        // SAFETY: inside rendering, with the feature on and the locations
        // checked.
        unsafe { functions.cmd_set_rendering_attachment_locations(self.raw(), &info) };
        Ok(())
    }

    /// Sets the input attachment index of each attachment. Needs
    /// `dynamicRenderingLocalRead`, inside dynamic rendering this list
    /// began, with one color entry per color attachment.
    pub fn set_rendering_input_attachment_indices(
        &mut self,
        indices: &InputAttachmentIndices<'_>,
    ) -> Result<(), VulkanError> {
        self.require_local_read(indices.colors.len())?;
        let max = self
            .device_shared()
            .limits()
            .max_per_stage_descriptor_input_attachments;
        check_input_indices(indices, max)?;
        let mut info = vk::RenderingInputAttachmentIndexInfoKHR::default();
        if let Some(colors) = non_empty(indices.colors) {
            info = info.color_attachment_input_indices(colors);
        }
        if let Some(depth) = indices.depth.as_ref() {
            info = info.depth_input_attachment_index(depth);
        }
        if let Some(stencil) = indices.stencil.as_ref() {
            info = info.stencil_input_attachment_index(stencil);
        }
        let functions = self.local_read_fns()?;
        // SAFETY: inside rendering, with the feature on and the indices
        // checked.
        unsafe { functions.cmd_set_rendering_input_attachment_indices(self.raw(), &info) };
        Ok(())
    }

    /// Checks a mapping of `colors` color attachments can be set now.
    fn require_local_read(&self, colors: usize) -> Result<(), CommandError> {
        self.require_queue(GRAPHICS)?;
        self.require_feature(Feature::DYNAMIC_RENDERING_LOCAL_READ)?;
        if self.rendering.is_none() {
            return Err(CommandError::OutsideRendering("local read mappings"));
        }
        let Some(begun) = self.begun else {
            return Err(CommandError::Invalid(
                "local read mappings are set in dynamic rendering that this list began",
            ));
        };
        if u32::try_from(colors) != Ok(begun.colors) {
            return Err(CommandError::Invalid(
                "local read mappings have one entry per color attachment",
            ));
        }
        Ok(())
    }

    fn local_read_fns(
        &self,
    ) -> Result<&ash::khr::dynamic_rendering_local_read::Device, CommandError> {
        self.device_shared()
            .extension_fns
            .dynamic_rendering_local_read
            .as_ref()
            .ok_or(CommandError::NeedsExtension(
                "VK_KHR_dynamic_rendering_local_read",
            ))
    }
}

/// Checks the grid divides `max_grid` and there is a location for each
/// sample of each grid pixel, given one sample count.
pub(super) fn check_sample_locations(
    locations: &SampleLocations<'_>,
    max_grid: vk::Extent2D,
) -> Result<(), CommandError> {
    let grid = locations.grid;
    let divides = |size: u32, max: u32| size != 0 && max.is_multiple_of(size);
    if !divides(grid.width, max_grid.width) || !divides(grid.height, max_grid.height) {
        return Err(CommandError::Invalid(
            "the sample location grid divides the device's largest grid",
        ));
    }
    let per_pixel = u64::from(locations.per_pixel.as_raw());
    let expected = per_pixel * u64::from(grid.width) * u64::from(grid.height);
    if u64::try_from(locations.locations.len()).ok() != Some(expected) {
        return Err(CommandError::Invalid(
            "there is a location for each sample of each grid pixel",
        ));
    }
    Ok(())
}

/// Checks each input attachment index is unused or below `max`, and that no
/// color attachment shares one. Depth and stencil may share theirs.
pub(super) fn check_input_indices(
    indices: &InputAttachmentIndices<'_>,
    max: u32,
) -> Result<(), CommandError> {
    for one in [indices.depth, indices.stencil] {
        let with_colors: Vec<u32> = indices.colors.iter().copied().chain(one).collect();
        check_indices(&with_colors, max, "maxPerStageDescriptorInputAttachments")?;
    }
    Ok(())
}

/// Checks each index is unused or below `max`, and no index repeats.
pub(super) fn check_indices(
    indices: &[u32],
    max: u32,
    what: &'static str,
) -> Result<(), CommandError> {
    let mut seen = BTreeSet::new();
    for &index in indices
        .iter()
        .filter(|&&index| index != vk::ATTACHMENT_UNUSED)
    {
        if index >= max {
            let value = index.saturating_add(1);
            return Err(CommandError::OverLimit { what, value, max });
        }
        if !seen.insert(index) {
            return Err(CommandError::Invalid("an attachment index repeats"));
        }
    }
    Ok(())
}
