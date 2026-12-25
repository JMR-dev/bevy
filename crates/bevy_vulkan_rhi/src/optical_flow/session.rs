//! Optical flow sessions, the images bound to them, and the formats the
//! device takes for each use.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, PoisonError};

use ash::vk;

use super::rules::{check_session, check_usage, OpticalFlowSupport};
use super::OpticalFlowSessionDesc;
use crate::capabilities::capability::Feature;
use crate::commands::CommandError;
use crate::device::{extension_properties, DeviceShared};
use crate::error::{VkResultExt, VulkanError};
use crate::image::ImageView;
use crate::two_call::enumerate;

const FEATURE: Feature = Feature::OPTICAL_FLOW;

/// The extension's functions, if it and its feature are enabled.
pub(crate) fn optical_flow_fns(
    device: &DeviceShared,
) -> Result<&ash::nv::optical_flow::DeviceFn, CommandError> {
    let fns = device
        .extension_fns
        .optical_flow
        .as_ref()
        .ok_or(CommandError::NeedsExtension("VK_NV_optical_flow"))?;
    if !device.has(FEATURE) {
        return Err(CommandError::FeatureNotEnabled(FEATURE.name()));
    }
    Ok(fns.fp())
}

impl OpticalFlowSupport {
    /// What the device supports, or `None` unless `VK_NV_optical_flow` is
    /// enabled.
    pub fn of_device(device: &DeviceShared) -> Option<Self> {
        extension_properties::<vk::PhysicalDeviceOpticalFlowPropertiesNV<'_>>(
            device,
            ash::nv::optical_flow::NAME,
        )
        .map(|properties| Self::of(&properties))
    }
}

/// The formats the device takes for images used as `usage`: one usage
/// bit at a time. ash offers this query only raw.
pub fn optical_flow_formats(
    device: &DeviceShared,
    usage: vk::OpticalFlowUsageFlagsNV,
) -> Result<Vec<vk::Format>, VulkanError> {
    optical_flow_fns(device)?;
    check_usage(usage)?;
    let instance = &device.instance;
    let functions = ash::nv::optical_flow::Instance::new(&instance.entry, &instance.instance);
    let list = functions
        .fp()
        .get_physical_device_optical_flow_image_formats_nv;
    let info = vk::OpticalFlowImageFormatInfoNV::default().usage(usage);
    let formats = enumerate(
        "vkGetPhysicalDeviceOpticalFlowImageFormatsNV",
        |count, formats: *mut vk::OpticalFlowImageFormatPropertiesNV<'static>| {
            // SAFETY: the physical device belongs to the instance the table
            // came from, and `formats` is null or holds `count` entries.
            unsafe { list(device.physical_device(), &info, count, formats) }
        },
    )?;
    Ok(formats.iter().map(|format| format.format).collect())
}

/// Checks each of the session's formats is one the device takes for its
/// use.
fn check_formats(
    device: &DeviceShared,
    desc: &OpticalFlowSessionDesc<'_>,
) -> Result<(), VulkanError> {
    let costed = desc
        .flags
        .contains(vk::OpticalFlowSessionCreateFlagsNV::ENABLE_COST);
    let mut uses = alloc::vec![
        (vk::OpticalFlowUsageFlagsNV::INPUT, desc.image_format),
        (vk::OpticalFlowUsageFlagsNV::OUTPUT, desc.flow_vector_format),
    ];
    if costed {
        uses.push((vk::OpticalFlowUsageFlagsNV::COST, desc.cost_format));
    }
    for (usage, format) in uses {
        if !optical_flow_formats(device, usage)?.contains(&format) {
            return Err(CommandError::Invalid(
                "each session format is one the device takes for its use",
            )
            .into());
        }
    }
    Ok(())
}

/// An optical flow session and the images bound to it.
#[derive(Debug)]
pub struct OpticalFlowSession {
    raw: vk::OpticalFlowSessionNV,
    flags: vk::OpticalFlowSessionCreateFlagsNV,
    max_regions: u32,
    bound: Mutex<Vec<(vk::OpticalFlowSessionBindingPointNV, Arc<ImageView>)>>,
    device: Arc<DeviceShared>,
}

impl OpticalFlowSession {
    /// Makes a session after checking `desc` against the device.
    pub fn new(
        device: &Arc<DeviceShared>,
        desc: &OpticalFlowSessionDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        let fns = optical_flow_fns(device)?;
        let support = OpticalFlowSupport::of_device(device)
            .ok_or(CommandError::NeedsExtension("VK_NV_optical_flow"))?;
        check_session(desc, &support)?;
        check_formats(device, desc)?;
        let info = vk::OpticalFlowSessionCreateInfoNV::default()
            .width(desc.width)
            .height(desc.height)
            .image_format(desc.image_format)
            .flow_vector_format(desc.flow_vector_format)
            .cost_format(desc.cost_format)
            .output_grid_size(desc.output_grid_size)
            .hint_grid_size(desc.hint_grid_size)
            .performance_level(desc.performance_level)
            .flags(desc.flags);
        let mut raw = vk::OpticalFlowSessionNV::null();
        // SAFETY: the extension and feature are on, and `info` is checked.
        unsafe {
            (fns.create_optical_flow_session_nv)(
                device.raw().handle(),
                &info,
                core::ptr::null(),
                &mut raw,
            )
        }
        .result()
        .during("vkCreateOpticalFlowSessionNV")?;
        let session = Arc::new(Self {
            raw,
            flags: desc.flags,
            max_regions: support.max_regions,
            bound: Mutex::new(Vec::new()),
            device: device.clone(),
        });
        // SAFETY: the session was just made on this device.
        unsafe { device.set_object_name(raw, desc.name) }?;
        Ok(session)
    }

    /// Binds `view` at `point`, in the general layout, replacing what was
    /// bound there. The session keeps the view alive.
    ///
    /// # Safety
    ///
    /// No recorded execution of the session that hasn't completed reads
    /// the binding being replaced.
    ///
    /// The view belongs to the session's device, and its image was made
    /// with the optical flow usage, format and size `point` takes, going
    /// by the session's description:
    ///
    /// - The input and reference: `INPUT` usage, the image format, and the
    ///   session's width and height.
    /// - Flow vectors, forward and backward: `OUTPUT` usage, the flow
    ///   vector format, and a texel per block of the output grid.
    /// - Costs, forward and backward: `COST` usage, the cost format, and a
    ///   texel per block of the output grid.
    /// - Hints: `HINT` usage, the flow vector format, and a texel per block
    ///   of the hint grid.
    /// - The global flow: `GLOBAL_FLOW` usage, a format
    ///   [`optical_flow_formats`] lists for it, and one texel.
    pub unsafe fn bind_image(
        &self,
        point: vk::OpticalFlowSessionBindingPointNV,
        view: &Arc<ImageView>,
    ) -> Result<(), VulkanError> {
        let fns = optical_flow_fns(&self.device)?;
        // Held across the call, so the views kept are always the ones the
        // driver has bound.
        let mut bound = self.bound.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the session and view are alive and on this device; the
        // caller vouches no pending execution uses the binding.
        unsafe {
            (fns.bind_optical_flow_session_image_nv)(
                self.device.raw().handle(),
                self.raw,
                point,
                view.raw(),
                vk::ImageLayout::GENERAL,
            )
        }
        .result()
        .during("vkBindOpticalFlowSessionImageNV")?;
        bound.retain(|(at, _)| *at != point);
        bound.push((point, view.clone()));
        Ok(())
    }

    /// The `VkOpticalFlowSessionNV`.
    pub fn raw(&self) -> vk::OpticalFlowSessionNV {
        self.raw
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Hints, costs, global flow, regions and both directions.
    pub fn flags(&self) -> vk::OpticalFlowSessionCreateFlagsNV {
        self.flags
    }

    /// The most regions of interest an execution may name.
    pub(crate) fn max_regions(&self) -> u32 {
        self.max_regions
    }

    /// The views bound now, for an execution to retain.
    pub(crate) fn bound_views(&self) -> Vec<Arc<ImageView>> {
        let bound = self.bound.lock().unwrap_or_else(PoisonError::into_inner);
        bound.iter().map(|(_, view)| view.clone()).collect()
    }
}

impl Drop for OpticalFlowSession {
    fn drop(&mut self) {
        if let Ok(fns) = optical_flow_fns(&self.device) {
            // SAFETY: the last `Arc` is gone, and executions retain their
            // session, so nothing uses it.
            unsafe {
                (fns.destroy_optical_flow_session_nv)(
                    self.device.raw().handle(),
                    self.raw,
                    core::ptr::null(),
                );
            }
        }
    }
}
