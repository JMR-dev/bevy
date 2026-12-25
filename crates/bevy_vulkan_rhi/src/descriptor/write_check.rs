//! Checks on descriptor writes. Where a write lands is checked without
//! Vulkan calls; what it writes is checked against the resources.

use alloc::sync::Arc;

use ash::vk;

use super::image_rules::{check_readable, check_volume_view, ViewFacts, VolumeView};
use super::{BindingDesc, DescriptorError, ImageBinding, SetLayoutDesc};
use crate::buffer::Buffer;
use crate::capabilities::capability::Feature;
use crate::image::ImageView;
use crate::sampler::{Sampler, YcbcrConversion};

/// Which kind of resource a write carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteKind {
    /// Uniform or storage buffers, dynamic or not.
    Buffers,
    /// Image views, with samplers for combined bindings.
    Images,
    /// Samplers alone.
    Samplers,
    /// Texel buffer views.
    TexelBuffers,
    /// Bytes of an inline uniform block.
    Inline,
    /// Top-level acceleration structures.
    AccelerationStructures,
}

impl WriteKind {
    /// The kind of resource a descriptor type takes, or `None` for types
    /// later slices wrap.
    pub fn of(kind: vk::DescriptorType) -> Option<Self> {
        use vk::DescriptorType as T;
        match kind {
            T::UNIFORM_BUFFER
            | T::STORAGE_BUFFER
            | T::UNIFORM_BUFFER_DYNAMIC
            | T::STORAGE_BUFFER_DYNAMIC => Some(Self::Buffers),
            T::SAMPLED_IMAGE
            | T::STORAGE_IMAGE
            | T::COMBINED_IMAGE_SAMPLER
            | T::INPUT_ATTACHMENT => Some(Self::Images),
            T::SAMPLER => Some(Self::Samplers),
            T::UNIFORM_TEXEL_BUFFER | T::STORAGE_TEXEL_BUFFER => Some(Self::TexelBuffers),
            T::INLINE_UNIFORM_BLOCK => Some(Self::Inline),
            T::ACCELERATION_STRUCTURE_KHR => Some(Self::AccelerationStructures),
            _ => None,
        }
    }

    fn accepts(self, kind: vk::DescriptorType) -> bool {
        Self::of(kind) == Some(self)
    }

    /// Bytes one descriptor of this kind takes in template data; for inline
    /// blocks, one byte per counted byte.
    fn template_size(self) -> usize {
        match self {
            Self::Buffers => size_of::<vk::DescriptorBufferInfo>(),
            Self::Images | Self::Samplers => size_of::<vk::DescriptorImageInfo>(),
            Self::TexelBuffers => size_of::<vk::BufferView>(),
            Self::Inline => 1,
            Self::AccelerationStructures => size_of::<vk::AccelerationStructureKHR>(),
        }
    }
}

/// Checks a write of `count` elements from `first` into `binding` of a set
/// of `desc` whose variable-count binding holds `variable_count`. For inline
/// blocks, `first` and `count` are bytes.
pub fn check_target(
    desc: &SetLayoutDesc,
    variable_count: u32,
    binding: u32,
    first: u32,
    count: u32,
    kind: WriteKind,
) -> Result<&BindingDesc, DescriptorError> {
    let target = desc
        .bindings
        .iter()
        .find(|b| b.binding == binding)
        .ok_or(DescriptorError::Invalid("the layout has no such binding"))?;
    if !kind.accepts(target.kind) {
        return Err(DescriptorError::Invalid(
            "the write's resources don't match the binding's type",
        ));
    }
    let variable = target
        .flags
        .contains(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT);
    let length = if variable {
        variable_count
    } else {
        target.count
    };
    let fits = first.checked_add(count).is_some_and(|end| end <= length);
    if count == 0 || !fits {
        return Err(DescriptorError::Invalid(
            "the write must be non-empty and inside its binding",
        ));
    }
    let unaligned = !first.is_multiple_of(4) || !count.is_multiple_of(4);
    if kind == WriteKind::Inline && unaligned {
        return Err(DescriptorError::Invalid(
            "inline uniform writes are multiples of 4 bytes",
        ));
    }
    Ok(target)
}

/// Device limits buffer writes are checked against.
#[derive(Clone, Copy, Debug)]
pub struct BufferLimits {
    /// `minUniformBufferOffsetAlignment`.
    pub uniform_alignment: u64,
    /// `minStorageBufferOffsetAlignment`.
    pub storage_alignment: u64,
    /// `maxUniformBufferRange`.
    pub max_uniform_range: u64,
    /// `maxStorageBufferRange`.
    pub max_storage_range: u64,
}

impl BufferLimits {
    /// The limits of a device.
    pub fn new(limits: &vk::PhysicalDeviceLimits) -> Self {
        Self {
            uniform_alignment: limits.min_uniform_buffer_offset_alignment,
            storage_alignment: limits.min_storage_buffer_offset_alignment,
            max_uniform_range: u64::from(limits.max_uniform_buffer_range),
            max_storage_range: u64::from(limits.max_storage_buffer_range),
        }
    }
}

/// Checks one buffer written to a binding of `kind`.
pub fn check_buffer(
    kind: vk::DescriptorType,
    buffer: &Buffer,
    offset: u64,
    range: u64,
    limits: &BufferLimits,
) -> Result<(), DescriptorError> {
    let uniform = matches!(
        kind,
        vk::DescriptorType::UNIFORM_BUFFER | vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC
    );
    let (usage, name, alignment, max_range) = if uniform {
        (
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            "UNIFORM_BUFFER",
            limits.uniform_alignment,
            limits.max_uniform_range,
        )
    } else {
        (
            vk::BufferUsageFlags::STORAGE_BUFFER,
            "STORAGE_BUFFER",
            limits.storage_alignment,
            limits.max_storage_range,
        )
    };
    if !buffer.usage().contains(usage) {
        return Err(DescriptorError::MissingUsage(name));
    }
    if !offset.is_multiple_of(alignment) {
        return Err(DescriptorError::Invalid(
            "buffer descriptor offsets need the device's offset alignment",
        ));
    }
    let size = buffer.size();
    let effective = if range == vk::WHOLE_SIZE {
        size.saturating_sub(offset)
    } else {
        range
    };
    let inside = offset < size && offset.checked_add(effective).is_some_and(|end| end <= size);
    if effective == 0 || !inside || effective > max_range {
        return Err(DescriptorError::Invalid(
            "buffer descriptor ranges must be inside the buffer and its range limit",
        ));
    }
    Ok(())
}

/// Checks a sampler that is written into a set. Shaders are compiled for the
/// conversion of a sampler, so one that has a conversion must be known from
/// the layout.
pub(super) fn check_written_sampler(sampler: &Sampler) -> Result<(), DescriptorError> {
    if sampler.ycbcr().is_some() {
        return Err(DescriptorError::Invalid(
            "samplers with a YCbCr conversion must be immutable samplers of a layout",
        ));
    }
    Ok(())
}

/// Checks one image written to `element` of `binding`.
pub fn check_image(
    binding: &BindingDesc,
    element: u32,
    image: &ImageBinding<'_>,
) -> Result<(), DescriptorError> {
    let (kind, view) = (binding.kind, image.view);
    let has_sampler = image.sampler.is_some();
    let (usage, name) = match kind {
        vk::DescriptorType::STORAGE_IMAGE => (vk::ImageUsageFlags::STORAGE, "STORAGE"),
        vk::DescriptorType::INPUT_ATTACHMENT => {
            (vk::ImageUsageFlags::INPUT_ATTACHMENT, "INPUT_ATTACHMENT")
        }
        _ => (vk::ImageUsageFlags::SAMPLED, "SAMPLED"),
    };
    if !view.usage().contains(usage) {
        return Err(DescriptorError::MissingUsage(name));
    }
    let combined = kind == vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let immutable = !binding.immutable_samplers().is_empty();
    if combined && !immutable && !has_sampler {
        return Err(DescriptorError::Invalid(
            "combined image samplers need a sampler unless the binding has immutable ones",
        ));
    }
    if has_sampler && (!combined || immutable) {
        return Err(DescriptorError::Invalid(
            "a sampler is given only to combined bindings without immutable samplers",
        ));
    }
    if let Some(sampler) = image.sampler {
        check_written_sampler(sampler)?;
    }
    let sampled_through = binding
        .immutable_sampler(element)
        .and_then(|sampler| sampler.ycbcr());
    let definition = |conversion: &Arc<YcbcrConversion>| conversion.definition();
    if view.ycbcr().map(definition) != sampled_through.map(definition) {
        return Err(DescriptorError::Invalid(
            "a view needs the same YCbCr conversion as its immutable sampler",
        ));
    }
    if view.image().image_type() == vk::ImageType::TYPE_3D {
        check_volume_view(kind, volume_view(view))?;
    }
    let facts = ViewFacts {
        aspects: view.range().aspect_mask,
        identity_swizzle: view.has_identity_swizzle(),
    };
    check_readable(kind, facts, image.layout)
}

fn volume_view(view: &ImageView) -> VolumeView {
    let image = view.image();
    let features = image.device().enabled_features();
    VolumeView {
        view_type: view.view_type(),
        image_flags: image.flags(),
        storage_slices: features.has(Feature::IMAGE2_D_VIEW_OF3_D),
        sampled_slices: features.has(Feature::SAMPLER2_D_VIEW_OF3_D),
    }
}

/// The bytes of template data `entries` read, or `None` if an entry is
/// empty, of a type this crate doesn't wrap, or past `usize`. An inline
/// block entry reads its count of bytes at its offset; others read
/// `count` descriptors `stride` apart.
pub fn template_data_size(entries: &[vk::DescriptorUpdateTemplateEntry]) -> Option<usize> {
    let mut size = 0;
    for entry in entries {
        let kind = WriteKind::of(entry.descriptor_type)?;
        let count = usize::try_from(entry.descriptor_count)
            .ok()
            .filter(|count| *count > 0)?;
        let end = if kind == WriteKind::Inline {
            entry.offset.checked_add(count)?
        } else {
            let last = entry.stride.checked_mul(count - 1)?;
            entry
                .offset
                .checked_add(last)?
                .checked_add(kind.template_size())?
        };
        size = size.max(end);
    }
    Some(size)
}

/// Whether every descriptor `entries` read from data at `address` is aligned
/// for its type. Inline blocks are bytes, which can start anywhere.
pub fn template_data_is_aligned(
    entries: &[vk::DescriptorUpdateTemplateEntry],
    address: usize,
) -> bool {
    // Descriptors are read as handles, or as structs of them and sizes.
    let alignment = align_of::<vk::DescriptorBufferInfo>();
    entries.iter().all(|entry| {
        let inline = entry.descriptor_type == vk::DescriptorType::INLINE_UNIFORM_BLOCK;
        let start = address.wrapping_add(entry.offset);
        let stride_fits = entry.descriptor_count <= 1 || entry.stride.is_multiple_of(alignment);
        inline || (start.is_multiple_of(alignment) && stride_fits)
    })
}

/// Checks each template entry lands inside a binding of its type, in a set
/// of `desc` whose variable-count binding holds `variable_count`.
pub fn check_entries(
    desc: &SetLayoutDesc,
    variable_count: u32,
    entries: &[vk::DescriptorUpdateTemplateEntry],
) -> Result<(), DescriptorError> {
    for entry in entries {
        let kind = WriteKind::of(entry.descriptor_type).ok_or(DescriptorError::Invalid(
            "templates of this descriptor type aren't wrapped yet",
        ))?;
        let target = check_target(
            desc,
            variable_count,
            entry.dst_binding,
            entry.dst_array_element,
            entry.descriptor_count,
            kind,
        )?;
        if target.kind != entry.descriptor_type {
            return Err(DescriptorError::Invalid(
                "a template entry's type must equal its binding's",
            ));
        }
    }
    Ok(())
}
