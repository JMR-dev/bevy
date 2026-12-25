//! A `wgpu` device on the noop backend, and what it reports to the tests. And,
//! for what the noop backend can't run, a real device that needs no GPU.

use alloc::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bevy_render::{
    renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue},
    settings::{RenderCreation, WgpuSettings},
};
use bevy_tasks::block_on;
use wgpu::{
    BackendOptions, Backends, DeviceDescriptor, Features, Instance, InstanceDescriptor,
    InstanceFlags, Limits, NoopBackendOptions, RequestAdapterOptions,
};

/// What the device claims to support. Bevy chooses its code paths by this.
///
/// The noop adapter offers every feature and no limits at all, and Bevy can't
/// run on that: it sizes buffers by the limits and takes paths the adapter then
/// refuses. So a test names what it wants, as a real GPU would.
///
/// One thing no profile can name. Bevy asks the adapter what each texture
/// format can be used for, and the noop adapter names no use for any format.
/// So on every profile Bevy takes the paths of a GPU whose formats can't be
/// storage textures:
///
/// - The atmosphere plugin doesn't load, so its passes never run, and a
///   camera's `AtmosphereEnvironmentMapLight` does nothing.
/// - Ambient occlusion keeps its depth in `R32Float`, not in `R16Float`.
/// - Mip generation in one pass binds its targets in two groups, not in one.
/// - The texture of motion vectors can't be bound as a storage texture.
///
/// A real device answers the question. The atmosphere is tested on one that
/// needs no GPU, without a profile: see [`software_render_creation`]. The
/// other three paths are tested nowhere.
/// [`RenderTestApp::plugins_not_loaded`](crate::RenderTestApp::plugins_not_loaded)
/// names the plugins that gave up on a device.
#[derive(Clone, Debug)]
pub struct DeviceProfile {
    /// The features the device is created with.
    pub features: Features,
    /// The limits the device is created with.
    pub limits: Limits,
}

impl DeviceProfile {
    /// What WebGPU promises and nothing more. Bevy then culls on the CPU,
    /// binds each material by itself, and leaves out ambient occlusion.
    pub fn minimal() -> Self {
        Self {
            features: Features::empty(),
            limits: Limits::default(),
        }
    }
}

impl Default for DeviceProfile {
    /// What most desktop GPUs offer, as far as Bevy asks for it and a profile
    /// can say it: GPU culling with multi-draw, bindless materials,
    /// immediates, wireframes, and enough storage textures for ambient
    /// occlusion.
    fn default() -> Self {
        Self {
            features: Features::INDIRECT_FIRST_INSTANCE
                | Features::MULTI_DRAW_INDIRECT_COUNT
                | Features::DEPTH_CLIP_CONTROL
                | Features::RG11B10UFLOAT_RENDERABLE
                | Features::FLOAT32_FILTERABLE
                | Features::DUAL_SOURCE_BLENDING
                | Features::POLYGON_MODE_LINE
                | Features::IMMEDIATES
                | Features::TEXTURE_BINDING_ARRAY
                | Features::BUFFER_BINDING_ARRAY
                | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
                | Features::PARTIALLY_BOUND_BINDING_ARRAY,
            limits: Limits {
                max_storage_buffers_per_shader_stage: 16,
                max_storage_textures_per_shader_stage: 8,
                max_immediate_size: 128,
                max_binding_array_elements_per_shader_stage: 1_000_000,
                // Bevy binds a material bindlessly only if this is at least
                // the material's samplers times the size of a slab, which is
                // 64 on macOS and 2,048 elsewhere. A limit between the two
                // would give macOS other draws than Linux and Windows.
                max_binding_array_sampler_elements_per_shader_stage: 1_000_000,
                ..Limits::default()
            },
        }
    }
}

/// Creates what [`bevy_render::RenderPlugin`] needs to render on the noop backend.
///
/// # Panics
///
/// If the profile asks for more than the noop backend offers.
pub fn noop_render_creation(profile: &DeviceProfile) -> RenderCreation {
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::NOOP,
        flags: Default::default(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: BackendOptions {
            noop: NoopBackendOptions {
                enable: true,
                ..Default::default()
            },
            ..Default::default()
        },
    });
    let adapter = block_on(instance.request_adapter(&RequestAdapterOptions::default()))
        .expect("the noop backend always has an adapter");
    let (device, queue) = block_on(adapter.request_device(&DeviceDescriptor {
        required_features: profile.features,
        required_limits: profile.limits.clone(),
        ..Default::default()
    }))
    .expect("the noop backend offers every feature and limit");

    RenderCreation::manual(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(adapter.get_info()),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
        #[cfg(feature = "raw_vulkan_init")]
        Default::default(),
    )
}

/// The variables by which Bevy lets a user choose the adapter. They would
/// overrule the choice of a software driver.
const ADAPTER_VARIABLES: [&str; 2] = ["WGPU_ADAPTER_NAME", "WGPU_FORCE_FALLBACK_ADAPTER"];

/// Creates what [`bevy_render::RenderPlugin`] needs to make a real device by
/// itself, as it does for a game, on a Vulkan driver that renders on the
/// processor, such as Mesa's lavapipe. Returns `None` if Vulkan has no such
/// driver. It never chooses a GPU.
///
/// # Panics
///
/// If one of the variables is set by which a user chooses Bevy's adapter.
pub fn software_render_creation() -> Option<RenderCreation> {
    for variable in ADAPTER_VARIABLES {
        assert!(
            std::env::var_os(variable).is_none(),
            "{variable} is set, and would overrule the choice of a software driver"
        );
    }
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::VULKAN,
        flags: InstanceFlags::empty(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: BackendOptions::default(),
    });
    let software_only = RequestAdapterOptions {
        force_fallback_adapter: true,
        ..Default::default()
    };
    block_on(instance.request_adapter(&software_only)).ok()?;
    let settings = WgpuSettings {
        backends: Some(Backends::VULKAN),
        force_fallback_adapter: true,
        ..Default::default()
    };
    Some(RenderCreation::Automatic(Box::new(settings)))
}

/// The errors `wgpu` reported outside an error scope, oldest first.
///
/// `wgpu` calls the handler inside the call that failed, so an error is here
/// when the frame that caused it returns. Bevy's own handler keeps one error
/// and reads it at the start of the next frame.
#[derive(Clone, Default)]
pub(crate) struct WgpuErrors(Arc<Mutex<Vec<String>>>);

impl WgpuErrors {
    /// Sends the device's errors here. This replaces the handler Bevy installed,
    /// since a device has only one.
    pub(crate) fn watch(&self, device: &RenderDevice) {
        let sink = self.clone();
        device
            .wgpu_device()
            .on_uncaptured_error(Arc::new(move |error| sink.lock().push(error.to_string())));
    }

    /// Returns the errors since the last call.
    pub(crate) fn take(&self) -> Vec<String> {
        core::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> MutexGuard<'_, Vec<String>> {
        // A panic while pushing a string leaves the list usable.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
