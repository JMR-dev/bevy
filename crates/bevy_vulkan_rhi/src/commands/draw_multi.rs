//! Several draws in one call (`VK_EXT_multi_draw`), with arguments from
//! the host.

use ash::vk;

use super::{CommandError, CommandRecorder};
use crate::device::extension_properties;
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Draws each range of vertices in `draws`, `instance_count` times.
    /// Needs `multiDraw`, and at most `maxMultiDrawCount` draws.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw`], for every range.
    pub unsafe fn draw_multi(
        &mut self,
        draws: &[vk::MultiDrawInfoEXT],
        instance_count: u32,
        first_instance: u32,
    ) -> Result<(), VulkanError> {
        let count = self.check_multi_draw(draws.len())?;
        let draw = self.multi_draw_fns()?.cmd_draw_multi_ext;
        // SAFETY: inside rendering, with the feature on and the count within
        // the limit; the stride is the struct's size. The caller vouches for
        // the bound state.
        unsafe {
            draw(
                self.raw(),
                count,
                draws.as_ptr(),
                instance_count,
                first_instance,
                stride::<vk::MultiDrawInfoEXT>(),
            );
        }
        Ok(())
    }

    /// Draws each range of indices in `draws`, `instance_count` times,
    /// each with its own vertex offset, or with `vertex_offset` for all of
    /// them when given.
    ///
    /// # Safety
    ///
    /// As for [`Self::draw_indexed`], for every range.
    pub unsafe fn draw_multi_indexed(
        &mut self,
        draws: &[vk::MultiDrawIndexedInfoEXT],
        (instance_count, first_instance): (u32, u32),
        vertex_offset: Option<i32>,
    ) -> Result<(), VulkanError> {
        let count = self.check_multi_draw(draws.len())?;
        let draw = self.multi_draw_fns()?.cmd_draw_multi_indexed_ext;
        let offset = vertex_offset
            .as_ref()
            .map_or(core::ptr::null(), core::ptr::from_ref);
        // SAFETY: as for `draw_multi`; `offset` is null or points at a
        // value that outlives the call.
        unsafe {
            draw(
                self.raw(),
                count,
                draws.as_ptr(),
                instance_count,
                first_instance,
                stride::<vk::MultiDrawIndexedInfoEXT>(),
                offset,
            );
        }
        Ok(())
    }

    /// Checks a multi-draw of `len` draws may record, and gives its count.
    fn check_multi_draw(&self, len: usize) -> Result<u32, VulkanError> {
        self.require_rendering()?;
        self.require_feature("multiDraw")?;
        let max = extension_properties::<vk::PhysicalDeviceMultiDrawPropertiesEXT>(
            self.device_shared(),
            ash::ext::multi_draw::NAME,
        )
        .map(|properties| properties.max_multi_draw_count)
        .ok_or(CommandError::NeedsExtension("VK_EXT_multi_draw"))?;
        let count = u32::try_from(len).unwrap_or(u32::MAX);
        if count > max {
            return Err(CommandError::OverLimit {
                what: "maxMultiDrawCount",
                value: count,
                max,
            }
            .into());
        }
        Ok(count)
    }

    fn multi_draw_fns(&self) -> Result<&ash::ext::multi_draw::DeviceFn, CommandError> {
        self.device_shared()
            .extension_fns
            .multi_draw
            .as_ref()
            .map(ash::ext::multi_draw::Device::fp)
            .ok_or(CommandError::NeedsExtension("VK_EXT_multi_draw"))
    }
}

/// The stride between `T`s in a slice.
fn stride<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}
