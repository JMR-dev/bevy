//! The arguments `vkCmdTraceRaysIndirect2KHR` reads from memory. Pure: no
//! Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

/// Bytes of `VkTraceRaysIndirectCommand2KHR`, padding included.
pub const INDIRECT2_SIZE: usize = 104;

/// The bytes of a trace of `extent` rays through `regions` (ray
/// generation, miss, hit, callable), as `VkTraceRaysIndirectCommand2KHR`
/// lays them out.
pub fn indirect2_arguments(
    regions: &[vk::StridedDeviceAddressRegionKHR; 4],
    extent: [u32; 3],
) -> Vec<u8> {
    let [raygen, tables @ ..] = regions;
    let mut bytes = Vec::with_capacity(INDIRECT2_SIZE);
    // Ray generation has one record, so its stride isn't stored.
    for value in [raygen.device_address, raygen.size] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for region in tables {
        for value in [region.device_address, region.size, region.stride] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    for value in extent {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.resize(INDIRECT2_SIZE, 0);
    bytes
}
