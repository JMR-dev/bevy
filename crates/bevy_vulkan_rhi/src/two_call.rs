//! Vulkan's two-call enumeration: ask for the count, then fill an array of
//! that size, asking again if the list grew in between.

use alloc::vec::Vec;

use ash::vk;

use crate::error::VulkanError;

/// How many times to ask when the list keeps growing between the two calls.
pub(crate) const ATTEMPTS: usize = 4;

/// Lists what `list` reports. `list` makes the Vulkan call with a count and
/// either a null array, to get the count, or an array of that many entries.
pub(crate) fn enumerate<T: Clone + Default>(
    call: &'static str,
    mut list: impl FnMut(&mut u32, *mut T) -> vk::Result,
) -> Result<Vec<T>, VulkanError> {
    let failed = |result| VulkanError::Call { call, result };
    for _ in 0..ATTEMPTS {
        let mut count = 0_u32;
        list(&mut count, core::ptr::null_mut())
            .result()
            .map_err(failed)?;
        let mut items = alloc::vec![T::default(); count as usize];
        let result = list(&mut count, items.as_mut_ptr());
        if result == vk::Result::INCOMPLETE {
            continue;
        }
        result.result().map_err(failed)?;
        items.truncate(count as usize);
        return Ok(items);
    }
    Err(failed(vk::Result::INCOMPLETE))
}
