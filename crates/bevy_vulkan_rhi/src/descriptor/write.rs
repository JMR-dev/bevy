//! Typed descriptor writes, checked and turned into Vulkan's write structs
//! along with the resources each written element must keep alive.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::ops::Range;

use ash::vk;

use super::write_check::{
    check_buffer, check_image, check_target, check_written_sampler, BufferLimits, WriteKind,
};
use super::{DescriptorError, SetLayoutDesc};
use crate::accel::{AccelerationStructure, Level};
use crate::buffer::Buffer;
use crate::buffer_view::BufferView;
use crate::image::ImageView;
use crate::sampler::Sampler;

/// Why a `SAMPLER` binding with immutable samplers takes no others.
pub(super) const IMMUTABLE_SAMPLERS: &str = "a binding's immutable samplers can't be replaced";

/// A buffer range written as a uniform or storage buffer descriptor.
#[derive(Clone, Copy, Debug)]
pub struct BufferBinding<'a> {
    /// The buffer.
    pub buffer: &'a Arc<Buffer>,
    /// The first byte.
    pub offset: u64,
    /// Bytes, or `vk::WHOLE_SIZE` for the rest of the buffer.
    pub range: u64,
}

impl<'a> BufferBinding<'a> {
    /// All of `buffer`.
    pub fn whole(buffer: &'a Arc<Buffer>) -> Self {
        Self {
            buffer,
            offset: 0,
            range: vk::WHOLE_SIZE,
        }
    }
}

/// An image view written as an image descriptor.
#[derive(Clone, Copy, Debug)]
pub struct ImageBinding<'a> {
    /// The view.
    pub view: &'a Arc<ImageView>,
    /// The layout the image is in when shaders read it.
    pub layout: vk::ImageLayout,
    /// The sampler, for combined bindings without immutable samplers.
    pub sampler: Option<&'a Arc<Sampler>>,
}

/// One write into consecutive elements of one binding.
#[derive(Clone, Copy, Debug)]
pub enum DescriptorWrite<'a> {
    /// Uniform or storage buffers.
    Buffers {
        /// The binding written.
        binding: u32,
        /// The first array element written.
        first_element: u32,
        /// One per element.
        buffers: &'a [BufferBinding<'a>],
    },
    /// Sampled, storage or input attachment images, or combined samplers.
    Images {
        /// The binding written.
        binding: u32,
        /// The first array element written.
        first_element: u32,
        /// One per element.
        images: &'a [ImageBinding<'a>],
    },
    /// Samplers.
    Samplers {
        /// The binding written.
        binding: u32,
        /// The first array element written.
        first_element: u32,
        /// One per element.
        samplers: &'a [&'a Arc<Sampler>],
    },
    /// Uniform or storage texel buffers.
    TexelBuffers {
        /// The binding written.
        binding: u32,
        /// The first array element written.
        first_element: u32,
        /// One per element.
        views: &'a [&'a Arc<BufferView>],
    },
    /// Bytes of an inline uniform block.
    Inline {
        /// The binding written.
        binding: u32,
        /// The first byte written.
        offset: u32,
        /// The bytes.
        bytes: &'a [u8],
    },
    /// Top-level acceleration structures.
    AccelerationStructures {
        /// The binding written.
        binding: u32,
        /// The first array element written.
        first_element: u32,
        /// One per element.
        structures: &'a [&'a Arc<AccelerationStructure>],
    },
}

impl DescriptorWrite<'_> {
    /// The binding, first element or byte, element or byte count, and kind.
    pub(crate) fn target(&self) -> (u32, u32, usize, WriteKind) {
        match *self {
            Self::Buffers {
                binding,
                first_element,
                buffers,
            } => (binding, first_element, buffers.len(), WriteKind::Buffers),
            Self::Images {
                binding,
                first_element,
                images,
            } => (binding, first_element, images.len(), WriteKind::Images),
            Self::Samplers {
                binding,
                first_element,
                samplers,
            } => (binding, first_element, samplers.len(), WriteKind::Samplers),
            Self::TexelBuffers {
                binding,
                first_element,
                views,
            } => (binding, first_element, views.len(), WriteKind::TexelBuffers),
            Self::Inline {
                binding,
                offset,
                bytes,
            } => (binding, offset, bytes.len(), WriteKind::Inline),
            Self::AccelerationStructures {
                binding,
                first_element,
                structures,
            } => (
                binding,
                first_element,
                structures.len(),
                WriteKind::AccelerationStructures,
            ),
        }
    }
}

/// The resources one written element keeps alive.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    pub binding: u32,
    pub element: u32,
    resources: Vec<Arc<dyn Any + Send + Sync>>,
    /// A buffer read through the element, for host-access tracking.
    pub buffer: Option<Arc<Buffer>>,
    /// For dynamic buffers: the written offset and range, and the buffer size.
    pub dynamic_extent: Option<(u64, u64, u64)>,
}

impl Held {
    pub fn new(binding: u32, element: u32, resources: Vec<Arc<dyn Any + Send + Sync>>) -> Self {
        Self {
            binding,
            element,
            resources,
            buffer: None,
            dynamic_extent: None,
        }
    }

    /// Keeps `resource` alive too.
    pub fn keep(&mut self, resource: Arc<dyn Any + Send + Sync>) {
        self.resources.push(resource);
    }
}

enum Source {
    Buffers(Range<usize>),
    Images(Range<usize>),
    Texels(Range<usize>),
    Inline(u32),
    Structures(Range<usize>),
}

struct Plan {
    binding: u32,
    first: u32,
    kind: vk::DescriptorType,
    source: Source,
}

/// Checked writes, ready to hand to Vulkan.
pub(crate) struct PreparedWrites<'a> {
    buffers: Vec<vk::DescriptorBufferInfo>,
    images: Vec<vk::DescriptorImageInfo>,
    texels: Vec<vk::BufferView>,
    inline: Vec<vk::WriteDescriptorSetInlineUniformBlock<'a>>,
    structures: Vec<vk::AccelerationStructureKHR>,
    plans: Vec<Plan>,
    pub held: Vec<Held>,
}

/// Checks `writes` into a set of `desc` and gathers what they write.
pub(crate) fn prepare<'a>(
    desc: &SetLayoutDesc,
    variable_count: u32,
    writes: &'a [DescriptorWrite<'a>],
    limits: &BufferLimits,
) -> Result<PreparedWrites<'a>, DescriptorError> {
    let mut prepared = PreparedWrites {
        buffers: Vec::new(),
        images: Vec::new(),
        texels: Vec::new(),
        inline: Vec::new(),
        structures: Vec::new(),
        plans: Vec::new(),
        held: Vec::new(),
    };
    for write in writes {
        let (binding, first, count, kind) = write.target();
        let count = u32::try_from(count)
            .map_err(|_| DescriptorError::Invalid("too many descriptors in one write"))?;
        let target = check_target(desc, variable_count, binding, first, count, kind)?;
        let source = prepared.gather(write, target, limits)?;
        prepared.plans.push(Plan {
            binding,
            first,
            kind: target.kind,
            source,
        });
    }
    Ok(prepared)
}

impl<'a> PreparedWrites<'a> {
    fn gather(
        &mut self,
        write: &DescriptorWrite<'a>,
        target: &super::BindingDesc,
        limits: &BufferLimits,
    ) -> Result<Source, DescriptorError> {
        match *write {
            DescriptorWrite::Buffers {
                first_element,
                buffers,
                ..
            } => self.gather_buffers(target, first_element, buffers, limits),
            DescriptorWrite::Images {
                first_element,
                images,
                ..
            } => self.gather_images(target, first_element, images),
            DescriptorWrite::Samplers {
                first_element,
                samplers,
                ..
            } => self.gather_samplers(target, first_element, samplers),
            DescriptorWrite::TexelBuffers {
                first_element,
                views,
                ..
            } => self.gather_texels(target, first_element, views),
            DescriptorWrite::Inline { bytes, .. } => {
                self.inline
                    .push(vk::WriteDescriptorSetInlineUniformBlock::default().data(bytes));
                Ok(Source::Inline(
                    u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                ))
            }
            DescriptorWrite::AccelerationStructures {
                first_element,
                structures,
                ..
            } => self.gather_structures(target, first_element, structures),
        }
    }

    fn gather_structures(
        &mut self,
        target: &super::BindingDesc,
        first: u32,
        structures: &[&Arc<AccelerationStructure>],
    ) -> Result<Source, DescriptorError> {
        let start = self.structures.len();
        for (element, structure) in (first..).zip(structures) {
            if structure.level() != Level::Top {
                return Err(DescriptorError::Invalid(
                    "shaders read top-level acceleration structures only",
                ));
            }
            self.structures.push(structure.raw());
            let held = Held::new(target.binding, element, vec![(*structure).clone()]);
            self.held.push(held);
        }
        Ok(Source::Structures(start..self.structures.len()))
    }

    fn gather_buffers(
        &mut self,
        target: &super::BindingDesc,
        first: u32,
        buffers: &[BufferBinding<'_>],
        limits: &BufferLimits,
    ) -> Result<Source, DescriptorError> {
        let start = self.buffers.len();
        let dynamic = matches!(
            target.kind,
            vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC | vk::DescriptorType::STORAGE_BUFFER_DYNAMIC
        );
        for (element, binding) in (first..).zip(buffers) {
            check_buffer(
                target.kind,
                binding.buffer,
                binding.offset,
                binding.range,
                limits,
            )?;
            self.buffers.push(vk::DescriptorBufferInfo {
                buffer: binding.buffer.raw(),
                offset: binding.offset,
                range: binding.range,
            });
            let size = binding.buffer.size();
            let range = if binding.range == vk::WHOLE_SIZE {
                size.saturating_sub(binding.offset)
            } else {
                binding.range
            };
            let mut held = Held::new(target.binding, element, Vec::new());
            held.buffer = Some(binding.buffer.clone());
            held.dynamic_extent = dynamic.then_some((binding.offset, range, size));
            self.held.push(held);
        }
        Ok(Source::Buffers(start..self.buffers.len()))
    }

    fn gather_images(
        &mut self,
        target: &super::BindingDesc,
        first: u32,
        images: &[ImageBinding<'_>],
    ) -> Result<Source, DescriptorError> {
        let start = self.images.len();
        for (element, binding) in (first..).zip(images) {
            check_image(target, element, binding)?;
            let sampler = binding.sampler.map_or(vk::Sampler::null(), |s| s.raw());
            self.images.push(vk::DescriptorImageInfo {
                sampler,
                image_view: binding.view.raw(),
                image_layout: binding.layout,
            });
            let mut resources: Vec<Arc<dyn Any + Send + Sync>> = vec![binding.view.clone()];
            if let Some(sampler) = binding.sampler {
                resources.push(sampler.clone());
            }
            let held = Held::new(target.binding, element, resources);
            self.held.push(held);
        }
        Ok(Source::Images(start..self.images.len()))
    }

    fn gather_samplers(
        &mut self,
        target: &super::BindingDesc,
        first: u32,
        samplers: &[&Arc<Sampler>],
    ) -> Result<Source, DescriptorError> {
        if !target.immutable_samplers().is_empty() {
            return Err(DescriptorError::Invalid(IMMUTABLE_SAMPLERS));
        }
        let start = self.images.len();
        for (element, sampler) in (first..).zip(samplers) {
            check_written_sampler(sampler)?;
            self.images.push(vk::DescriptorImageInfo {
                sampler: sampler.raw(),
                ..Default::default()
            });
            let held = Held::new(target.binding, element, vec![(*sampler).clone()]);
            self.held.push(held);
        }
        Ok(Source::Images(start..self.images.len()))
    }

    fn gather_texels(
        &mut self,
        target: &super::BindingDesc,
        first: u32,
        views: &[&Arc<BufferView>],
    ) -> Result<Source, DescriptorError> {
        let start = self.texels.len();
        let usage = match target.kind {
            vk::DescriptorType::UNIFORM_TEXEL_BUFFER => (
                vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER,
                "UNIFORM_TEXEL_BUFFER",
            ),
            _ => (
                vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER,
                "STORAGE_TEXEL_BUFFER",
            ),
        };
        for (element, view) in (first..).zip(views) {
            if !view.buffer().usage().contains(usage.0) {
                return Err(DescriptorError::MissingUsage(usage.1));
            }
            self.texels.push(view.raw());
            let mut held = Held::new(target.binding, element, vec![(*view).clone()]);
            held.buffer = Some(view.buffer().clone());
            self.held.push(held);
        }
        Ok(Source::Texels(start..self.texels.len()))
    }

    /// The Vulkan writes into `set`; null for push descriptors. The
    /// acceleration structure writes they chain go in `chained`.
    pub fn raw<'s>(
        &'s mut self,
        set: vk::DescriptorSet,
        chained: &'s mut Vec<vk::WriteDescriptorSetAccelerationStructureKHR<'s>>,
    ) -> Vec<vk::WriteDescriptorSet<'s>> {
        let Self {
            buffers,
            images,
            texels,
            inline,
            structures,
            plans,
            ..
        } = self;
        let structures: &'s [vk::AccelerationStructureKHR] = structures;
        chained.extend(plans.iter().filter_map(|plan| {
            match &plan.source {
                Source::Structures(range) => Some(
                    vk::WriteDescriptorSetAccelerationStructureKHR::default()
                        .acceleration_structures(&structures[range.clone()]),
                ),
                _ => None,
            }
        }));
        let mut chained = chained.iter_mut();
        let mut inline = inline.iter_mut();
        let mut writes = Vec::with_capacity(plans.len());
        for plan in plans.iter() {
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(plan.binding)
                .dst_array_element(plan.first)
                .descriptor_type(plan.kind);
            let write = match &plan.source {
                Source::Buffers(range) => write.buffer_info(&buffers[range.clone()]),
                Source::Images(range) => write.image_info(&images[range.clone()]),
                Source::Texels(range) => write.texel_buffer_view(&texels[range.clone()]),
                Source::Inline(bytes) => match inline.next() {
                    Some(block) => write.push_next(block).descriptor_count(*bytes),
                    None => unreachable!("one inline block is gathered per inline write"),
                },
                Source::Structures(range) => match chained.next() {
                    Some(structures) => write
                        .push_next(structures)
                        .descriptor_count(u32::try_from(range.len()).unwrap_or(u32::MAX)),
                    None => unreachable!("one chained write is made per structures write"),
                },
            };
            writes.push(write);
        }
        writes
    }
}
