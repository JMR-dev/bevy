//! Systems that copy windows and shaders from the main world into the Vulkan sub-app.

use bevy_asset::{AssetEvent, Assets};
use bevy_ecs::prelude::*;
use bevy_extract::{Extract, SubEntity};
use bevy_shader::Shader;
use bevy_window::{RawHandleWrapper, Window};

use crate::shader::VulkanShaderCache;
use crate::window::ExtractedVulkanWindow;
use crate::VulkanApp;

/// Copies each window's handles and physical size onto its sub-app entity.
pub fn extract_windows(
    mut commands: Commands,
    windows: Extract<Query<(&SubEntity<VulkanApp>, &Window, &RawHandleWrapper)>>,
    mut extracted: Query<&mut ExtractedVulkanWindow>,
) {
    for (sub_entity, window, handle) in windows.iter() {
        let physical_size = (
            window.resolution.physical_width(),
            window.resolution.physical_height(),
        );
        match extracted.get_mut(sub_entity.id()) {
            Ok(mut existing) => existing.physical_size = physical_size,
            Err(_) => {
                commands
                    .entity(sub_entity.id())
                    .insert(ExtractedVulkanWindow {
                        handle: handle.clone(),
                        physical_size,
                    });
            }
        }
    }
}

/// Feeds shader asset changes into the cache, modeled on `bevy_render`'s `PipelineCache::extract_shaders`.
pub fn extract_shaders(
    cache: Option<ResMut<VulkanShaderCache>>,
    shaders: Extract<Res<Assets<Shader>>>,
    mut events: Extract<MessageReader<AssetEvent<Shader>>>,
) {
    let Some(mut cache) = cache else {
        // No device yet. The cache does a full reload once it exists.
        events.clear();
        return;
    };
    if cache.needs_full_reload {
        cache.needs_full_reload = false;
        for (id, shader) in shaders.iter() {
            cache.set_shader(id, shader.clone());
        }
        events.clear();
        return;
    }
    for event in events.read() {
        match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                if let Some(shader) = shaders.get(*id) {
                    cache.set_shader(*id, shader.clone());
                }
            }
            AssetEvent::Removed { id } => cache.remove_shader(*id),
            AssetEvent::Unused { .. } | AssetEvent::LoadedWithDependencies { .. } => {}
        }
    }
}
