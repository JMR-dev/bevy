//! Shader binaries: what a driver compiled a shader object into, kept in
//! the 16-byte aligned storage Vulkan needs to make a shader from it.

use alloc::vec::Vec;

use ash::vk;

use crate::device::{extension_properties, DeviceShared};
use crate::two_call::ATTEMPTS;

/// Sixteen bytes, aligned to 16.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(16))]
struct Block([u8; 16]);

/// A shader object's binary, usable on devices whose
/// [`ShaderBinary::compatibility`] matches the one it came from.
#[derive(Clone, Debug)]
pub struct ShaderBinary {
    blocks: Vec<Block>,
    len: usize,
}

/// What a device's shader binaries are compatible with: binaries from a
/// device with another UUID, or a later version, may be refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinaryCompatibility {
    /// `shaderBinaryUUID`.
    pub uuid: [u8; vk::UUID_SIZE],
    /// `shaderBinaryVersion`.
    pub version: u32,
}

impl ShaderBinary {
    /// A binary from stored bytes, copied into aligned storage.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let blocks = bytes
            .chunks(16)
            .map(|chunk| {
                let mut block = [0; 16];
                block[..chunk.len()].copy_from_slice(chunk);
                Block(block)
            })
            .collect();
        Self {
            blocks,
            len: bytes.len(),
        }
    }

    /// The binary `read` gives. `read` makes the Vulkan call with a size
    /// and either a null pointer, to get the size, or a pointer to that
    /// many bytes to fill, which starts on a 16-byte boundary.
    pub(super) fn read_with(
        mut read: impl FnMut(&mut usize, *mut u8) -> vk::Result,
    ) -> Result<Self, vk::Result> {
        for _ in 0..ATTEMPTS {
            let mut len = 0;
            read(&mut len, core::ptr::null_mut()).result()?;
            let mut blocks = alloc::vec![Block([0; 16]); len.div_ceil(16)];
            let room = len;
            let result = read(&mut len, blocks.as_mut_ptr().cast());
            if result == vk::Result::INCOMPLETE {
                continue;
            }
            result.result()?;
            // `bytes` relies on the blocks holding `len`.
            let len = len.min(room);
            return Ok(Self { blocks, len });
        }
        Err(vk::Result::INCOMPLETE)
    }

    /// The binary's bytes, starting on a 16-byte boundary.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `Block` is 16 plain bytes with no padding, so the blocks
        // are `16 * blocks.len()` initialized bytes, of which `len` are the
        // binary; the slice borrows `self`, so the storage outlives it.
        unsafe { core::slice::from_raw_parts(self.blocks.as_ptr().cast::<u8>(), self.len) }
    }

    /// What the device's binaries are compatible with; `None` unless
    /// `VK_EXT_shader_object` is enabled.
    pub fn compatibility(device: &DeviceShared) -> Option<BinaryCompatibility> {
        extension_properties::<vk::PhysicalDeviceShaderObjectPropertiesEXT>(
            device,
            ash::ext::shader_object::NAME,
        )
        .map(|properties| BinaryCompatibility {
            uuid: properties.shader_binary_uuid,
            version: properties.shader_binary_version,
        })
    }
}
