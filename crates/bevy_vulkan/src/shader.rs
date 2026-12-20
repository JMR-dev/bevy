//! `VkShaderModule` creation behind Bevy's [`ShaderCache`].

use alloc::sync::Arc;
use std::time::Instant;

use ash::vk;
use bevy_asset::AssetId;
use bevy_ecs::resource::Resource;
use bevy_log::info;
use bevy_shader::{Shader, ShaderCache, ShaderCacheError, ShaderCacheSource, ValidateShader};

use crate::shader_translation::{spirv_bytes_to_words, wgsl_to_spirv};
use bevy_vulkan_rhi::device::DeviceShared;

/// A compiled shader module that destroys itself when dropped.
pub struct VulkanShaderModule {
    device: Arc<DeviceShared>,
    /// The Vulkan handle.
    pub module: vk::ShaderModule,
}

impl Drop for VulkanShaderModule {
    fn drop(&mut self) {
        // SAFETY: pipelines built from this module do not need it after creation,
        // and nothing else holds the handle.
        unsafe { self.device.raw().destroy_shader_module(self.module, None) };
    }
}

/// Bevy's shader cache, producing Vulkan modules.
#[derive(Resource)]
pub struct VulkanShaderCache {
    /// The cache itself.
    pub cache: ShaderCache<VulkanShaderModule, Arc<DeviceShared>>,
    /// Set when the cache is new and must be filled from every loaded shader.
    pub needs_full_reload: bool,
    /// Set when a shader used by a pipeline changed, so pipelines must be rebuilt.
    pub pipelines_dirty: bool,
}

impl VulkanShaderCache {
    /// Creates an empty cache that compiles modules on `device`.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            cache: ShaderCache::new(device.clone(), load_module),
            needs_full_reload: true,
            pipelines_dirty: false,
        }
    }

    /// Adds or replaces a shader, marking pipelines dirty if any used it.
    pub fn set_shader(&mut self, id: AssetId<Shader>, shader: Shader) {
        let affected = self.cache.set_shader(id, shader);
        self.pipelines_dirty |= !affected.is_empty();
    }

    /// Removes a shader, marking pipelines dirty if any used it.
    pub fn remove_shader(&mut self, id: AssetId<Shader>) {
        let affected = self.cache.remove(id);
        self.pipelines_dirty |= !affected.is_empty();
    }
}

/// The `ShaderCache` hook: translates composed source to SPIR-V and creates the module.
pub(crate) fn load_module(
    device: &Arc<DeviceShared>,
    source: ShaderCacheSource,
    validate: &ValidateShader,
) -> Result<VulkanShaderModule, ShaderCacheError> {
    let started = Instant::now();
    let words = match source {
        ShaderCacheSource::Wgsl(wgsl) => wgsl_to_spirv(&wgsl, validate)?,
        ShaderCacheSource::SpirV(bytes) => spirv_bytes_to_words(bytes)?,
    };
    let translated = started.elapsed();

    let create_info = vk::ShaderModuleCreateInfo::default().code(&words);
    // SAFETY: `words` is SPIR-V from naga's validated output or a caller-supplied
    // blob whose magic number was checked.
    let module = unsafe { device.raw().create_shader_module(&create_info, None) }
        .map_err(|result| ShaderCacheError::CreateShaderModule(result.to_string()))?;
    info!(
        "Shader module: {} words, translated in {:?}, created in {:?}",
        words.len(),
        translated,
        started.elapsed() - translated
    );
    Ok(VulkanShaderModule {
        device: device.clone(),
        module,
    })
}
