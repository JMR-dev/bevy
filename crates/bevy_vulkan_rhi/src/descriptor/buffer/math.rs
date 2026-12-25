//! Descriptor buffer arithmetic: descriptor sizes, where each element's
//! bytes go, slot allocation and the binding limits. No Vulkan calls.

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use ash::vk;

use crate::descriptor::{DescriptorError, SetLayoutDesc};

/// Bytes per descriptor of each type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DescriptorSizes {
    /// `SAMPLER`.
    pub sampler: usize,
    /// `COMBINED_IMAGE_SAMPLER`.
    pub combined_image_sampler: usize,
    /// `SAMPLED_IMAGE`.
    pub sampled_image: usize,
    /// `STORAGE_IMAGE`.
    pub storage_image: usize,
    /// `UNIFORM_TEXEL_BUFFER`, robust when robust buffer access is on.
    pub uniform_texel_buffer: usize,
    /// `STORAGE_TEXEL_BUFFER`, robust when robust buffer access is on.
    pub storage_texel_buffer: usize,
    /// `UNIFORM_BUFFER`, robust when robust buffer access is on.
    pub uniform_buffer: usize,
    /// `STORAGE_BUFFER`, robust when robust buffer access is on.
    pub storage_buffer: usize,
    /// `INPUT_ATTACHMENT`.
    pub input_attachment: usize,
}

/// The descriptor buffer properties the RHI uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DescriptorBufferLimits {
    /// Bytes per descriptor.
    pub sizes: DescriptorSizes,
    /// `combinedImageSamplerDescriptorSingleArray`: when false, a binding's
    /// combined samplers are an image array followed by a sampler array.
    pub combined_single_array: bool,
    /// `descriptorBufferOffsetAlignment`.
    pub offset_alignment: u64,
    /// `maxDescriptorBufferBindings`.
    pub max_bindings: u32,
    /// `maxResourceDescriptorBufferBindings`.
    pub max_resource_bindings: u32,
    /// `maxSamplerDescriptorBufferBindings`.
    pub max_sampler_bindings: u32,
    /// `maxEmbeddedImmutableSamplerBindings`.
    pub max_embedded_sampler_bindings: u32,
    /// `maxResourceDescriptorBufferRange`.
    pub max_resource_range: u64,
    /// `maxSamplerDescriptorBufferRange`.
    pub max_sampler_range: u64,
}

/// Where one element's descriptor bytes go: `src` of what
/// `vkGetDescriptorEXT` wrote, at `dst` past the binding's offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Bytes past the binding's offset.
    pub dst: usize,
    /// The range of the descriptor's bytes.
    pub src: Range<usize>,
}

/// The descriptor types a descriptor buffer holds, which set its usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapKind {
    /// Everything but samplers.
    Resources,
    /// Samplers.
    Samplers,
    /// Both, counting against both binding limits.
    Mixed,
}

impl HeapKind {
    /// The buffer usage that marks a buffer as this kind of heap.
    pub fn usage(self) -> vk::BufferUsageFlags {
        use vk::BufferUsageFlags as U;
        match self {
            Self::Resources => U::RESOURCE_DESCRIPTOR_BUFFER_EXT,
            Self::Samplers => U::SAMPLER_DESCRIPTOR_BUFFER_EXT,
            Self::Mixed => U::RESOURCE_DESCRIPTOR_BUFFER_EXT | U::SAMPLER_DESCRIPTOR_BUFFER_EXT,
        }
    }

    /// Whether a heap of this kind can hold a set needing `resources` and
    /// `samplers`.
    pub fn serves(self, resources: bool, samplers: bool) -> bool {
        let (has_resources, has_samplers) = self.holds();
        (has_resources || !resources) && (has_samplers || !samplers)
    }

    fn holds(self) -> (bool, bool) {
        match self {
            Self::Resources => (true, false),
            Self::Samplers => (false, true),
            Self::Mixed => (true, true),
        }
    }
}

/// Whether sets of `desc` need a resource heap and a sampler heap.
/// Combined image samplers need both.
pub fn heap_needs(desc: &SetLayoutDesc) -> (bool, bool) {
    use vk::DescriptorType as T;
    let samplers = |kind: T| matches!(kind, T::SAMPLER | T::COMBINED_IMAGE_SAMPLER);
    let resources = desc.bindings.iter().any(|b| b.kind != T::SAMPLER);
    (resources, desc.bindings.iter().any(|b| samplers(b.kind)))
}

/// The first `size` bytes at or past `cursor` aligned to `alignment`, if
/// they end within `capacity`.
pub fn next_slot(cursor: u64, size: u64, alignment: u64, capacity: u64) -> Option<Range<u64>> {
    let start = cursor.checked_next_multiple_of(alignment.max(1))?;
    let end = start.checked_add(size)?;
    (end <= capacity).then_some(start..end)
}

impl DescriptorBufferLimits {
    /// The limits in `properties`, with robust sizes when `robust` buffer
    /// access is on.
    pub fn new(
        properties: &vk::PhysicalDeviceDescriptorBufferPropertiesEXT<'_>,
        robust: bool,
    ) -> Self {
        let pick = |plain: usize, robust_size: usize| if robust { robust_size } else { plain };
        let p = properties;
        Self {
            sizes: DescriptorSizes {
                sampler: p.sampler_descriptor_size,
                combined_image_sampler: p.combined_image_sampler_descriptor_size,
                sampled_image: p.sampled_image_descriptor_size,
                storage_image: p.storage_image_descriptor_size,
                uniform_texel_buffer: pick(
                    p.uniform_texel_buffer_descriptor_size,
                    p.robust_uniform_texel_buffer_descriptor_size,
                ),
                storage_texel_buffer: pick(
                    p.storage_texel_buffer_descriptor_size,
                    p.robust_storage_texel_buffer_descriptor_size,
                ),
                uniform_buffer: pick(
                    p.uniform_buffer_descriptor_size,
                    p.robust_uniform_buffer_descriptor_size,
                ),
                storage_buffer: pick(
                    p.storage_buffer_descriptor_size,
                    p.robust_storage_buffer_descriptor_size,
                ),
                input_attachment: p.input_attachment_descriptor_size,
            },
            combined_single_array: p.combined_image_sampler_descriptor_single_array == vk::TRUE,
            offset_alignment: p.descriptor_buffer_offset_alignment,
            max_bindings: p.max_descriptor_buffer_bindings,
            max_resource_bindings: p.max_resource_descriptor_buffer_bindings,
            max_sampler_bindings: p.max_sampler_descriptor_buffer_bindings,
            max_embedded_sampler_bindings: p.max_embedded_immutable_sampler_bindings,
            max_resource_range: p.max_resource_descriptor_buffer_range,
            max_sampler_range: p.max_sampler_descriptor_buffer_range,
        }
    }

    /// Bytes per descriptor of `kind`, or `None` for types descriptor
    /// buffers don't hold this way (dynamic buffers, inline blocks).
    pub fn size(&self, kind: vk::DescriptorType) -> Option<usize> {
        use vk::DescriptorType as T;
        let s = &self.sizes;
        match kind {
            T::SAMPLER => Some(s.sampler),
            T::COMBINED_IMAGE_SAMPLER => Some(s.combined_image_sampler),
            T::SAMPLED_IMAGE => Some(s.sampled_image),
            T::STORAGE_IMAGE => Some(s.storage_image),
            T::UNIFORM_TEXEL_BUFFER => Some(s.uniform_texel_buffer),
            T::STORAGE_TEXEL_BUFFER => Some(s.storage_texel_buffer),
            T::UNIFORM_BUFFER => Some(s.uniform_buffer),
            T::STORAGE_BUFFER => Some(s.storage_buffer),
            T::INPUT_ATTACHMENT => Some(s.input_attachment),
            _ => None,
        }
    }

    /// Where element `element` of a `count`-element binding of `kind` goes.
    pub fn placements(
        &self,
        kind: vk::DescriptorType,
        element: u32,
        count: u32,
    ) -> Option<Vec<Placement>> {
        let size = self.size(kind)?;
        let element = element as usize;
        if kind != vk::DescriptorType::COMBINED_IMAGE_SAMPLER || self.combined_single_array {
            return Some(vec![Placement {
                dst: element * size,
                src: 0..size,
            }]);
        }
        let image = self.sizes.sampled_image;
        let sampler = self.sizes.sampler;
        Some(vec![
            Placement {
                dst: element * image,
                src: 0..image,
            },
            Placement {
                dst: count as usize * image + element * sampler,
                src: image..image + sampler,
            },
        ])
    }

    /// Checks that `heaps` can be bound at once.
    pub fn check_binds(&self, heaps: &[HeapKind]) -> Result<(), DescriptorError> {
        let count = |wanted: fn((bool, bool)) -> bool| {
            u32::try_from(heaps.iter().filter(|heap| wanted(heap.holds())).count())
                .unwrap_or(u32::MAX)
        };
        let checks = [
            (
                "maxDescriptorBufferBindings",
                count(|_| true),
                self.max_bindings,
            ),
            (
                "maxResourceDescriptorBufferBindings",
                count(|(r, _)| r),
                self.max_resource_bindings,
            ),
            (
                "maxSamplerDescriptorBufferBindings",
                count(|(_, s)| s),
                self.max_sampler_bindings,
            ),
        ];
        match checks.into_iter().find(|(_, value, max)| value > max) {
            Some((what, value, max)) => Err(DescriptorError::Limit { what, value, max }),
            None => Ok(()),
        }
    }

    /// Checks that a set of `size` bytes at `offset` in a `heap` ends within
    /// the range shaders can reach from the buffer's address.
    pub fn check_range(
        &self,
        heap: HeapKind,
        offset: u64,
        size: u64,
    ) -> Result<(), DescriptorError> {
        let (resources, samplers) = heap.holds();
        let reach = match (resources, samplers) {
            (true, true) => self.max_resource_range.min(self.max_sampler_range),
            (true, false) => self.max_resource_range,
            _ => self.max_sampler_range,
        };
        match offset.checked_add(size) {
            Some(end) if end <= reach => Ok(()),
            _ => Err(DescriptorError::Invalid(
                "the set ends past the range shaders can reach in its descriptor buffer",
            )),
        }
    }
}
