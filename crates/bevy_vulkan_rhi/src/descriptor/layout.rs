//! Descriptor set layouts, shared by value through a cache.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use ash::vk;

use super::layout_desc::check_acceleration_structures;
use super::{
    check, descriptor_features, DescriptorError, DescriptorFeatures, SetBacking, SetLayoutDesc,
    SetLayoutKey,
};
use crate::capabilities::capability::Feature;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// A descriptor set layout. It retains its immutable samplers.
#[derive(Debug)]
pub struct SetLayout {
    raw: vk::DescriptorSetLayout,
    desc: SetLayoutDesc,
    max_variable_count: u32,
    buffer_layout: Option<BufferLayout>,
    device: Arc<DeviceShared>,
}

/// Where a buffer-backed layout's bindings sit in a descriptor buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BufferLayout {
    /// Bytes a set takes.
    pub size: u64,
    /// Each binding's offset, by binding number.
    pub offsets: Vec<(u32, u64)>,
}

impl BufferLayout {
    /// The offset of `binding`, if the layout has it.
    pub fn offset(&self, binding: u32) -> Option<u64> {
        self.offsets
            .iter()
            .find(|(number, _)| *number == binding)
            .map(|(_, offset)| *offset)
    }
}

impl SetLayout {
    /// The raw handle.
    pub fn raw(&self) -> vk::DescriptorSetLayout {
        self.raw
    }

    /// The description the layout was made from.
    pub fn desc(&self) -> &SetLayoutDesc {
        &self.desc
    }

    /// Where sets of a buffer-backed layout put their bindings, or `None`
    /// for other backings.
    pub fn buffer_layout(&self) -> Option<&BufferLayout> {
        self.buffer_layout.as_ref()
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Refuses the layout for use on another device.
    pub(super) fn require_on(&self, device: &DeviceShared) -> Result<(), DescriptorError> {
        let refusal = DescriptorError::Invalid("the set layout is from another device");
        device.require_same(&self.device, refusal)
    }

    /// The largest count a set can give its variable-count binding, or 0
    /// without one.
    pub fn max_variable_count(&self) -> u32 {
        self.max_variable_count
    }

    fn new(
        device: &Arc<DeviceShared>,
        desc: &SetLayoutDesc,
        features: &DescriptorFeatures,
    ) -> Result<Self, VulkanError> {
        check(desc, features)?;
        let structures = device.has(Feature::ACCELERATION_STRUCTURE);
        check_acceleration_structures(desc, structures)?;
        let sorted = desc.sorted();
        let bindings: Vec<_> = sorted.iter().map(|b| raw_binding(b)).collect();
        let flags: Vec<_> = sorted.iter().map(|b| b.flags).collect();
        let mut flags_info =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let mut info = vk::DescriptorSetLayoutCreateInfo::default()
            .flags(desc.create_flags())
            .bindings(&bindings);
        if flags.iter().any(|f| !f.is_empty()) {
            info = info.push_next(&mut flags_info);
        }
        let declared_count = desc.variable_binding().map_or(0, |binding| binding.count);
        let max_variable_count = check_support(device, &info, declared_count)?;
        // SAFETY: the info was checked against the enabled features and the
        // device's support query; its pointers outlive the call.
        let raw = unsafe { device.raw().create_descriptor_set_layout(&info, None) }
            .during("vkCreateDescriptorSetLayout")?;
        let buffer_layout = (desc.backing == SetBacking::Buffer)
            .then(|| buffer_layout(device, raw, desc))
            .flatten();
        Ok(Self {
            raw,
            desc: desc.clone(),
            max_variable_count,
            buffer_layout,
            device: device.clone(),
        })
    }
}

impl Drop for SetLayout {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no pipeline layout, set or list
        // uses it.
        unsafe {
            self.device
                .raw()
                .destroy_descriptor_set_layout(self.raw, None);
        }
    }
}

/// Asks the driver where a buffer-backed layout's bindings go. `None` when
/// descriptor buffers are off, which the layout check already refused.
fn buffer_layout(
    device: &DeviceShared,
    raw: vk::DescriptorSetLayout,
    desc: &SetLayoutDesc,
) -> Option<BufferLayout> {
    let functions = device.descriptor_buffer()?;
    // SAFETY: the layout was just made with the descriptor buffer flag.
    let size = unsafe { functions.get_descriptor_set_layout_size(raw) };
    let offsets = desc
        .bindings
        .iter()
        .map(|binding| {
            // SAFETY: as above; the binding is in the layout.
            let offset =
                unsafe { functions.get_descriptor_set_layout_binding_offset(raw, binding.binding) };
            (binding.binding, offset)
        })
        .collect();
    Some(BufferLayout { size, offsets })
}

fn raw_binding(binding: &super::BindingDesc) -> vk::DescriptorSetLayoutBinding<'_> {
    let raw = vk::DescriptorSetLayoutBinding::default()
        .binding(binding.binding)
        .descriptor_type(binding.kind)
        .descriptor_count(binding.count)
        .stage_flags(binding.stages);
    if binding.immutable_samplers().is_empty() {
        raw
    } else {
        raw.immutable_samplers(binding.immutable_samplers())
    }
}

/// Asks the device whether it can make the layout, and returns the largest
/// count a set can give its variable-count binding, which declares
/// `declared_count` descriptors; 0 without one. The driver's own maximum
/// ignores the declared count, which Vulkan also holds sets to.
fn check_support(
    device: &DeviceShared,
    info: &vk::DescriptorSetLayoutCreateInfo<'_>,
    declared_count: u32,
) -> Result<u32, DescriptorError> {
    let mut variable_support = vk::DescriptorSetVariableDescriptorCountLayoutSupport::default();
    let mut support = vk::DescriptorSetLayoutSupport::default();
    if declared_count > 0 {
        support = support.push_next(&mut variable_support);
    }
    // SAFETY: the info is valid for creation; the query only reads it.
    unsafe {
        device
            .raw()
            .get_descriptor_set_layout_support(info, &mut support);
    }
    if support.supported != vk::TRUE {
        return Err(DescriptorError::Unsupported);
    }
    Ok(variable_support
        .max_variable_descriptor_count
        .min(declared_count))
}

/// Shares one layout per description. Layouts are small and few, so the
/// cache keeps every layout it makes.
#[derive(Debug)]
pub struct SetLayoutCache {
    entries: Mutex<HashMap<SetLayoutKey, Arc<SetLayout>>>,
    features: DescriptorFeatures,
    device: Arc<DeviceShared>,
}

impl SetLayoutCache {
    /// An empty cache for `device`.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            features: descriptor_features(device),
            device: device.clone(),
        }
    }

    /// The layout for `desc`, made if the cache doesn't hold one.
    pub fn get(&self, desc: &SetLayoutDesc) -> Result<Arc<SetLayout>, VulkanError> {
        for binding in &desc.bindings {
            binding.require_samplers_on(&self.device)?;
        }
        let key = desc.key();
        let mut entries = self.entries();
        if let Some(layout) = entries.get(&key) {
            return Ok(layout.clone());
        }
        let layout = Arc::new(SetLayout::new(&self.device, desc, &self.features)?);
        entries.insert(key, layout.clone());
        Ok(layout)
    }

    /// The enabled features layouts are checked against.
    pub fn features(&self) -> &DescriptorFeatures {
        &self.features
    }

    /// How many layouts the cache holds.
    pub fn len(&self) -> usize {
        self.entries().len()
    }

    /// Whether the cache holds no layouts.
    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<SetLayoutKey, Arc<SetLayout>>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
