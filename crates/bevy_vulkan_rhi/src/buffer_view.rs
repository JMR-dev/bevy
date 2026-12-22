//! Texel buffer views: a buffer range read as formatted texels.

use alloc::sync::Arc;

use ash::vk;

use crate::buffer::Buffer;
use crate::buffer_view_rules::{check_texels, TexelRange};
use crate::descriptor::DescriptorError;
use crate::error::{VkResultExt, VulkanError};
use crate::image::format::format_features;

/// A view of a buffer range as texels of one format. It retains its buffer.
#[derive(Debug)]
pub struct BufferView {
    raw: vk::BufferView,
    buffer: Arc<Buffer>,
    format: vk::Format,
    offset: u64,
    range: u64,
}

impl BufferView {
    /// Views `range` bytes of `buffer` from `offset` as `format` texels;
    /// `vk::WHOLE_SIZE` runs to the end, rounded down to whole texels. Other
    /// ranges must be whole texels, and no view may hold more than
    /// `maxTexelBufferElements`. For formats Vulkan 1.0 doesn't have, those
    /// two rules aren't checked.
    pub fn new(
        buffer: &Arc<Buffer>,
        name: &str,
        format: vk::Format,
        offset: u64,
        range: u64,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = buffer.device();
        check(buffer, format, offset, range)?;
        let info = vk::BufferViewCreateInfo::default()
            .buffer(buffer.raw())
            .format(format)
            .offset(offset)
            .range(range);
        // SAFETY: usage, format features, alignment and range were checked.
        let raw =
            unsafe { device.raw().create_buffer_view(&info, None) }.during("vkCreateBufferView")?;
        let view = Self {
            raw,
            buffer: buffer.clone(),
            format,
            offset,
            range: if range == vk::WHOLE_SIZE {
                buffer.size() - offset
            } else {
                range
            },
        };
        // SAFETY: the view was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Arc::new(view))
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::BufferView {
        self.raw
    }

    /// The viewed buffer.
    pub fn buffer(&self) -> &Arc<Buffer> {
        &self.buffer
    }

    /// The texel format.
    pub fn format(&self) -> vk::Format {
        self.format
    }

    /// The first byte viewed, and how many. For a view made with
    /// `vk::WHOLE_SIZE`, that's every byte to the buffer's end, though
    /// shaders read only its whole texels.
    pub fn offset_and_range(&self) -> (u64, u64) {
        (self.offset, self.range)
    }
}

impl Drop for BufferView {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` is gone, so no set or list uses it.
        unsafe {
            self.buffer
                .device()
                .raw()
                .destroy_buffer_view(self.raw, None);
        }
    }
}

fn check(
    buffer: &Buffer,
    format: vk::Format,
    offset: u64,
    range: u64,
) -> Result<(), DescriptorError> {
    let device = buffer.device();
    let texel =
        vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER | vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER;
    if !buffer.usage().intersects(texel) {
        return Err(DescriptorError::MissingUsage(
            "UNIFORM_TEXEL_BUFFER or STORAGE_TEXEL_BUFFER",
        ));
    }
    let features = format_features(device, format).buffer;
    let needed = [
        (
            vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER,
            vk::FormatFeatureFlags2::UNIFORM_TEXEL_BUFFER,
        ),
        (
            vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER,
            vk::FormatFeatureFlags2::STORAGE_TEXEL_BUFFER,
        ),
    ];
    let unsupported = needed
        .iter()
        .any(|(usage, feature)| buffer.usage().contains(*usage) && !features.contains(*feature));
    if unsupported {
        return Err(DescriptorError::Invalid(
            "the format can't be used for this buffer's texel usage",
        ));
    }
    if !offset.is_multiple_of(device.limits().min_texel_buffer_offset_alignment) {
        return Err(DescriptorError::Invalid(
            "texel buffer offsets are multiples of minTexelBufferOffsetAlignment",
        ));
    }
    let fits = offset < buffer.size()
        && (range == vk::WHOLE_SIZE
            || offset
                .checked_add(range)
                .is_some_and(|end| end <= buffer.size()));
    if !fits || range == 0 {
        return Err(DescriptorError::Invalid(
            "the view's range must be non-empty and inside the buffer",
        ));
    }
    let range = if range == vk::WHOLE_SIZE {
        TexelRange::ToEnd(buffer.size() - offset)
    } else {
        TexelRange::Exactly(range)
    };
    check_texels(format, range, device.limits().max_texel_buffer_elements)
}
