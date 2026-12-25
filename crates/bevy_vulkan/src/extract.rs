//! Systems that copy windows and shaders from the main world into the Vulkan sub-app.

use bevy_asset::{AssetEvent, Assets};
use bevy_ecs::prelude::*;
use bevy_extract::{Extract, SubEntity};
use bevy_shader::Shader;
use bevy_window::{RawHandleWrapper, Window};

use crate::shader::VulkanShaderCache;
use crate::surface_loss::SurfaceLosses;
use crate::window::{ExtractedVulkanWindow, VulkanWindowFailed, VulkanWindowState};
use crate::VulkanApp;

/// Drops everything made for a handle that a window no longer has. On Android,
/// suspending the app destroys the native window, which cloning the handle
/// doesn't prevent, and the window gets a new handle later.
///
/// Runs before [`extract_windows`], so that a new handle is copied after what
/// belonged to the old one is gone.
pub(crate) fn drop_old_handles(
    mut commands: Commands,
    mut removed: Extract<RemovedComponents<RawHandleWrapper>>,
    changed: Extract<Query<&SubEntity<VulkanApp>, Changed<RawHandleWrapper>>>,
    windows: Extract<Query<&SubEntity<VulkanApp>>>,
) {
    // A window that is gone has no sub-app entity anymore.
    let without_handle = removed.read().filter_map(|window| windows.get(window).ok());
    for sub_entity in without_handle.chain(changed.iter()) {
        commands.entity(sub_entity.id()).remove::<(
            ExtractedVulkanWindow,
            VulkanWindowState,
            VulkanWindowFailed,
            SurfaceLosses,
        )>();
    }
}

/// Copies each window's handles and physical size onto its sub-app entity.
pub fn extract_windows(
    mut commands: Commands,
    windows: Extract<Query<(&SubEntity<VulkanApp>, &Window, Ref<RawHandleWrapper>)>>,
    mut extracted: Query<&mut ExtractedVulkanWindow>,
) {
    for (sub_entity, window, handle) in windows.iter() {
        let physical_size = (
            window.resolution.physical_width(),
            window.resolution.physical_height(),
        );
        // What is there for a changed handle is about to be removed.
        if !handle.is_changed()
            && let Ok(mut existing) = extracted.get_mut(sub_entity.id())
        {
            existing.physical_size = physical_size;
            continue;
        }
        commands
            .entity(sub_entity.id())
            .insert(ExtractedVulkanWindow {
                handle: RawHandleWrapper::clone(&handle),
                physical_size,
            });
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
