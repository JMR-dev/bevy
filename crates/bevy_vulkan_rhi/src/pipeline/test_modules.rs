//! Shader modules and stages for tests.

use alloc::sync::Arc;

use ash::vk;

use super::{spirv_words, ShaderModule, ShaderModuleIdentifier, ShaderStage};
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// A module from `spirv`, one of the files compiled into `test_shaders`.
pub(crate) fn test_module(
    device: &Arc<DeviceShared>,
    name: &str,
    spirv: &[u8],
) -> Arc<ShaderModule> {
    let words = spirv_words(spirv).unwrap();
    // SAFETY: the files in `test_shaders` are written by `glslc`.
    unsafe { ShaderModule::new(device, name, &words) }.unwrap()
}

/// The identifier of the module [`test_module`] makes from `spirv`.
pub(crate) fn test_identifier(
    device: &DeviceShared,
    spirv: &[u8],
) -> Result<ShaderModuleIdentifier, VulkanError> {
    let words = spirv_words(spirv).unwrap();
    // SAFETY: as for `test_module`.
    unsafe { ShaderModuleIdentifier::of_spirv(device, &words) }
}

/// A stage without code, for rules checked before a driver sees the stage.
pub(crate) fn empty_stage(stage: vk::ShaderStageFlags) -> ShaderStage<'static> {
    // SAFETY: pipeline creation refuses empty code, so it goes nowhere.
    unsafe { ShaderStage::inline(stage, &[]) }
}
