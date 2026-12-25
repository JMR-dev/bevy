//! Descriptor update templates: descriptors read from caller-laid-out bytes.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::known_values::check_bind_point;
use super::write_check::{check_entries, template_data_is_aligned, template_data_size};
use super::SetBacking;
use super::{DescriptorError, PipelineLayout, SetLayout};
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// What a template updates.
#[derive(Clone, Debug)]
pub enum TemplateTarget {
    /// Sets of a layout.
    Set(Arc<SetLayout>),
    /// The push descriptor set `set` of `layout`, at `bind_point`.
    Push {
        /// The pipeline layout pushed through.
        layout: Arc<PipelineLayout>,
        /// The bind point pushed at.
        bind_point: vk::PipelineBindPoint,
        /// The set number of the push descriptor set.
        set: u32,
    },
}

/// A descriptor update template. It retains the layout it targets. In the
/// data it reads, descriptors are aligned as Vulkan's structs are, to 8 bytes;
/// inline uniform blocks can start anywhere.
#[derive(Debug)]
pub struct DescriptorUpdateTemplate {
    raw: vk::DescriptorUpdateTemplate,
    target: TemplateTarget,
    entries: Vec<vk::DescriptorUpdateTemplateEntry>,
    data_size: usize,
    device: Arc<DeviceShared>,
}

impl DescriptorUpdateTemplate {
    /// A template that updates sets of `layout` from `entries`.
    pub fn for_set(
        layout: &Arc<SetLayout>,
        name: &str,
        entries: &[vk::DescriptorUpdateTemplateEntry],
    ) -> Result<Arc<Self>, VulkanError> {
        if layout.desc().backing != SetBacking::Pool {
            return Err(DescriptorError::Invalid(
                "set templates update pool-backed sets; push layouts take push templates",
            )
            .into());
        }
        let info = vk::DescriptorUpdateTemplateCreateInfo::default()
            .template_type(vk::DescriptorUpdateTemplateType::DESCRIPTOR_SET)
            .descriptor_set_layout(layout.raw());
        Self::new(
            layout,
            TemplateTarget::Set(layout.clone()),
            info,
            name,
            entries,
        )
    }

    /// A template that pushes set `set` of `layout` at `bind_point`.
    pub fn for_push(
        layout: &Arc<PipelineLayout>,
        bind_point: vk::PipelineBindPoint,
        set: u32,
        name: &str,
        entries: &[vk::DescriptorUpdateTemplateEntry],
    ) -> Result<Arc<Self>, VulkanError> {
        let set_layout = push_set_layout(layout, set)?;
        let features = set_layout.device().enabled_features();
        check_bind_point(bind_point, features.has(Feature::RAY_TRACING_PIPELINE))?;
        let info = vk::DescriptorUpdateTemplateCreateInfo::default()
            .template_type(vk::DescriptorUpdateTemplateType::PUSH_DESCRIPTORS_KHR)
            .pipeline_bind_point(bind_point)
            .pipeline_layout(layout.raw())
            .set(set);
        let target = TemplateTarget::Push {
            layout: layout.clone(),
            bind_point,
            set,
        };
        Self::new(set_layout, target, info, name, entries)
    }

    fn new(
        set_layout: &SetLayout,
        target: TemplateTarget,
        info: vk::DescriptorUpdateTemplateCreateInfo<'_>,
        name: &str,
        entries: &[vk::DescriptorUpdateTemplateEntry],
    ) -> Result<Arc<Self>, VulkanError> {
        if entries.is_empty() {
            return Err(DescriptorError::Invalid("a template needs at least one entry").into());
        }
        check_entries(set_layout.desc(), set_layout.max_variable_count(), entries)?;
        let data_size = template_data_size(entries).ok_or(DescriptorError::Invalid(
            "template entries need counts, wrapped types and sizes that fit",
        ))?;
        let device = set_layout.device();
        let info = info.descriptor_update_entries(entries);
        // SAFETY: the entries were checked against the layout, which is alive.
        let raw = unsafe { device.raw().create_descriptor_update_template(&info, None) }
            .during("vkCreateDescriptorUpdateTemplate")?;
        let template = Self {
            raw,
            target,
            entries: entries.to_vec(),
            data_size,
            device: device.clone(),
        };
        // SAFETY: the template was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Arc::new(template))
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::DescriptorUpdateTemplate {
        self.raw
    }

    /// What the template updates.
    pub fn target(&self) -> &TemplateTarget {
        &self.target
    }

    /// The template's entries.
    pub fn entries(&self) -> &[vk::DescriptorUpdateTemplateEntry] {
        &self.entries
    }

    /// The fewest bytes of data an update through the template reads.
    pub fn data_size(&self) -> usize {
        self.data_size
    }

    /// Fails unless `data` holds every byte the template reads, with its
    /// descriptors aligned.
    pub(crate) fn check_data(&self, data: &[u8]) -> Result<(), DescriptorError> {
        if data.len() < self.data_size {
            return Err(DescriptorError::Invalid(
                "template data is shorter than its entries read",
            ));
        }
        if !template_data_is_aligned(&self.entries, data.as_ptr().addr()) {
            return Err(DescriptorError::Invalid(
                "template data isn't aligned for the descriptors in it",
            ));
        }
        Ok(())
    }
}

impl Drop for DescriptorUpdateTemplate {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no list or update uses it.
        unsafe {
            self.device
                .raw()
                .destroy_descriptor_update_template(self.raw, None);
        }
    }
}

/// The set layout of push descriptor set `set` of `layout`.
pub(crate) fn push_set_layout(
    layout: &PipelineLayout,
    set: u32,
) -> Result<&Arc<SetLayout>, DescriptorError> {
    layout
        .set_layouts()
        .get(set as usize)
        .filter(|set_layout| set_layout.desc().backing == SetBacking::Push)
        .ok_or(DescriptorError::Invalid(
            "the set isn't a push descriptor set of the layout",
        ))
}
