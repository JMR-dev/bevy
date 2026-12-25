//! Shader module identifiers (`VK_EXT_shader_module_identifier`): short
//! names for modules a driver may already have compiled, so a pipeline
//! cache hit needs no SPIR-V.

use ash::vk;

use super::stage::check_spirv;
use super::{PipelineError, ShaderModule};
use crate::capabilities::capability::Feature;
use crate::device::{extension_properties, DeviceShared};
use crate::error::VulkanError;

const MAX_SIZE: usize = vk::MAX_SHADER_MODULE_IDENTIFIER_SIZE_EXT;

/// The identifier of a shader module, valid on devices whose
/// [`ShaderModuleIdentifier::algorithm`] matches the one it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShaderModuleIdentifier {
    bytes: [u8; MAX_SIZE],
    len: usize,
}

impl ShaderModuleIdentifier {
    /// An identifier from stored bytes; `None` when empty or longer than
    /// Vulkan allows.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > MAX_SIZE {
            return None;
        }
        let mut stored = [0; MAX_SIZE];
        stored[..bytes.len()].copy_from_slice(bytes);
        Some(Self {
            bytes: stored,
            len: bytes.len(),
        })
    }

    /// The identifier's bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The identifier a module made from SPIR-V `words` would have,
    /// without making it. Needs `shaderModuleIdentifier`.
    ///
    /// # Safety
    ///
    /// `words` must be valid SPIR-V for the device, as a compiler or
    /// `spirv-val` leaves it. Only the header is checked, and drivers trust
    /// the rest: a malformed module can crash one or use up its memory.
    pub unsafe fn of_spirv(device: &DeviceShared, words: &[u32]) -> Result<Self, VulkanError> {
        check_spirv(words)?;
        let get = identifier_fns(device)?.get_shader_module_create_info_identifier_ext;
        let info = vk::ShaderModuleCreateInfo::default().code(words);
        let mut raw = vk::ShaderModuleIdentifierEXT::default();
        // SAFETY: the feature is on, and the caller vouches for the SPIR-V.
        unsafe { get(device.raw().handle(), &info, &mut raw) };
        Ok(from_raw(&raw)?)
    }

    /// The algorithm the device makes identifiers with; identifiers from
    /// another algorithm don't match. `None` unless the extension is
    /// enabled.
    pub fn algorithm(device: &DeviceShared) -> Option<[u8; vk::UUID_SIZE]> {
        extension_properties::<vk::PhysicalDeviceShaderModuleIdentifierPropertiesEXT>(
            device,
            ash::ext::shader_module_identifier::NAME,
        )
        .map(|properties| properties.shader_module_identifier_algorithm_uuid)
    }
}

impl ShaderModule {
    /// The module's identifier. Needs `shaderModuleIdentifier`.
    pub fn identifier(&self) -> Result<ShaderModuleIdentifier, VulkanError> {
        let device = self.device();
        let get = identifier_fns(device)?.get_shader_module_identifier_ext;
        let mut raw = vk::ShaderModuleIdentifierEXT::default();
        // SAFETY: the feature is on, and the module belongs to the device.
        unsafe { get(device.raw().handle(), self.raw(), &mut raw) };
        Ok(from_raw(&raw)?)
    }
}

fn identifier_fns(
    device: &DeviceShared,
) -> Result<&ash::ext::shader_module_identifier::DeviceFn, PipelineError> {
    if !device.has(Feature::SHADER_MODULE_IDENTIFIER) {
        return Err(PipelineError::FeatureNotEnabled(
            Feature::SHADER_MODULE_IDENTIFIER.name(),
        ));
    }
    device
        .extension_fns
        .shader_module_identifier
        .as_ref()
        .map(ash::ext::shader_module_identifier::Device::fp)
        .ok_or(PipelineError::NeedsExtension(
            "VK_EXT_shader_module_identifier",
        ))
}

fn from_raw(
    raw: &vk::ShaderModuleIdentifierEXT<'_>,
) -> Result<ShaderModuleIdentifier, PipelineError> {
    let len = usize::try_from(raw.identifier_size).unwrap_or(usize::MAX);
    raw.identifier
        .get(..len)
        .and_then(ShaderModuleIdentifier::from_bytes)
        .ok_or(PipelineError::Invalid(
            "the driver returned an identifier of no or too many bytes",
        ))
}
