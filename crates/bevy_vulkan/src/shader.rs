//! `VkShaderModule` creation behind Bevy's [`ShaderCache`].

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::time::Instant;

use bevy_asset::AssetId;
use bevy_ecs::resource::Resource;
use bevy_log::info;
use bevy_shader::{Shader, ShaderCache, ShaderCacheError, ShaderCacheSource, ValidateShader};

use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::pipeline::ShaderModule;

use crate::adapter::ShaderSupport;
use crate::entry_point::{choose_entry_point, ChosenEntry, EntryPointError};
use crate::shader_translation::{translate_spirv, wgsl_to_spirv, EntryPoint};

/// What the shader cache compiles for: the device and what its shaders may use.
pub struct ShaderContext {
    device: Arc<DeviceShared>,
    support: ShaderSupport,
}

impl ShaderContext {
    /// Shaders for `device`, validated against its enabled features.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            device: device.clone(),
            support: ShaderSupport::new(device.enabled_features()),
        }
    }
}

/// A shader module, and the entry points naga found in it.
///
/// Pipelines are checked against the entry points and built from the module,
/// so only this crate can pair them:
///
/// ```compile_fail,E0616
/// use bevy_vulkan::shader::CompiledShader;
///
/// fn swap(a: &mut CompiledShader, b: &mut CompiledShader) {
///     core::mem::swap(&mut a.module, &mut b.module);
/// }
/// ```
pub struct CompiledShader {
    module: Arc<ShaderModule>,
    entry_points: Vec<EntryPoint>,
}

impl CompiledShader {
    /// The module.
    pub fn module(&self) -> &Arc<ShaderModule> {
        &self.module
    }

    /// Every entry point in the module.
    pub fn entry_points(&self) -> &[EntryPoint] {
        &self.entry_points
    }

    /// The entry point for `stage`, chosen by [`choose_entry_point`].
    pub fn entry_point(
        &self,
        stage: naga::ShaderStage,
        requested: Option<&str>,
    ) -> Result<ChosenEntry, EntryPointError> {
        choose_entry_point(&self.entry_points, stage, requested)
    }
}

/// Bevy's shader cache, producing Vulkan modules.
///
/// Don't give it shaders from anyone you don't trust: [`wgsl_to_spirv`] and
/// [`translate_spirv`] say why.
#[derive(Resource)]
pub struct VulkanShaderCache {
    /// The cache itself.
    pub cache: ShaderCache<CompiledShader, ShaderContext>,
    /// Set when the cache is new and must be filled from every loaded shader.
    pub needs_full_reload: bool,
    /// Set when a shader used by a pipeline changed, so pipelines must be rebuilt.
    /// Also set when the cache is new, since it may have replaced another.
    pub pipelines_dirty: bool,
}

impl VulkanShaderCache {
    /// Creates an empty cache that compiles modules on `device`.
    pub fn new(device: &Arc<DeviceShared>) -> Self {
        Self {
            cache: ShaderCache::new(ShaderContext::new(device), load_module),
            needs_full_reload: true,
            pipelines_dirty: true,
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
///
/// SPIR-V sources are translated too, so naga validates and writes every
/// module a driver sees.
pub(crate) fn load_module(
    context: &ShaderContext,
    source: ShaderCacheSource,
    validate: &ValidateShader,
) -> Result<CompiledShader, ShaderCacheError> {
    let started = Instant::now();
    let shader = match source {
        ShaderCacheSource::Wgsl(wgsl) => wgsl_to_spirv(&wgsl, validate, &context.support)?,
        ShaderCacheSource::SpirV(bytes) => translate_spirv(bytes, validate, &context.support)?,
    };
    let translated = started.elapsed();
    // SAFETY: either way, naga wrote the words from a module it validated
    // against what the device enables.
    let module = unsafe { ShaderModule::new(&context.device, "bevy shader", &shader.words) }
        .map_err(|error| ShaderCacheError::CreateShaderModule(error.to_string()))?;
    info!(
        "Shader module: {} words, translated in {:?}, created in {:?}",
        shader.words.len(),
        translated,
        started.elapsed() - translated
    );
    Ok(CompiledShader {
        module,
        entry_points: shader.entry_points,
    })
}
