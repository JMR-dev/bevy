//! The Vulkan instance, validation layer setup and debug messenger.

use alloc::sync::Arc;
use core::ffi::{c_void, CStr};
use core::sync::atomic::{AtomicU32, Ordering};

use ash::vk;
use bevy_ecs::resource::Resource;
use bevy_log::{debug, error, info, trace, warn};
use raw_window_handle::RawDisplayHandle;

use crate::error::{VkResultExt, VulkanError};

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// Validation errors reported since startup.
///
/// A static, because the messenger callback is a C function pointer and the count
/// must stay readable after the instance and the `App` are gone.
static VALIDATION_ERRORS: AtomicU32 = AtomicU32::new(0);

/// Number of validation-layer errors reported so far in this process.
pub fn validation_error_count() -> u32 {
    VALIDATION_ERRORS.load(Ordering::Relaxed)
}

/// Owns the loader entry, the instance and the debug messenger. Destroyed last.
pub struct InstanceShared {
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    pub(crate) surface_fn: ash::khr::surface::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
}

/// The instance, shared with the Vulkan sub-app's systems.
#[derive(Resource, Clone)]
pub struct VulkanInstance(pub Arc<InstanceShared>);

/// Which debugging aids the instance turns on.
struct DebugSetup {
    validation_layer: bool,
    sync_validation: bool,
    debug_utils: bool,
}

impl InstanceShared {
    /// Creates a Vulkan 1.3 instance. `display` adds the surface extensions for that display.
    pub fn new(display: Option<RawDisplayHandle>) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: loading the system Vulkan loader runs its initialization code,
        // which is the documented way to obtain an entry.
        let entry = unsafe { ash::Entry::load() }?;
        let debug_setup = choose_debug_setup(&entry)?;
        let extensions = instance_extensions(display, &debug_setup)?;
        let instance = create_instance(&entry, &extensions, &debug_setup)?;
        let surface_fn = ash::khr::surface::Instance::new(&entry, &instance);
        let debug = if debug_setup.debug_utils {
            Some(create_messenger(&entry, &instance)?)
        } else {
            None
        };
        Ok(Arc::new(Self {
            entry,
            instance,
            surface_fn,
            debug,
        }))
    }
}

impl Drop for InstanceShared {
    fn drop(&mut self) {
        // SAFETY: every child object holds an `Arc` to this instance, so none remain.
        unsafe {
            if let Some((debug_fn, messenger)) = self.debug.take() {
                debug_fn.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
        let errors = validation_error_count();
        if errors > 0 {
            error!("Vulkan validation reported {errors} error(s) during this run");
        }
    }
}

fn choose_debug_setup(entry: &ash::Entry) -> Result<DebugSetup, VulkanError> {
    if !cfg!(debug_assertions) {
        return Ok(DebugSetup {
            validation_layer: false,
            sync_validation: false,
            debug_utils: false,
        });
    }
    // SAFETY: plain queries on a loaded entry.
    let layers = unsafe { entry.enumerate_instance_layer_properties() }
        .during("vkEnumerateInstanceLayerProperties")?;
    let validation_layer = layers
        .iter()
        .any(|layer| layer.layer_name_as_c_str() == Ok(VALIDATION_LAYER));
    if !validation_layer {
        warn!("{VALIDATION_LAYER:?} is not installed; running without validation");
    }
    let sync_validation =
        validation_layer && layer_has_extension(entry, ash::ext::layer_settings::NAME)?;
    if validation_layer && !sync_validation {
        warn!("VK_EXT_layer_settings is unavailable; synchronization validation is off");
    }
    let debug_utils = has_instance_extension(entry, ash::ext::debug_utils::NAME)?;
    Ok(DebugSetup {
        validation_layer,
        sync_validation,
        debug_utils,
    })
}

fn layer_has_extension(entry: &ash::Entry, name: &CStr) -> Result<bool, VulkanError> {
    // SAFETY: plain query on a loaded entry, for a layer known to be present.
    let extensions =
        unsafe { entry.enumerate_instance_extension_properties(Some(VALIDATION_LAYER)) }
            .during("vkEnumerateInstanceExtensionProperties")?;
    Ok(contains_extension(&extensions, name))
}

fn has_instance_extension(entry: &ash::Entry, name: &CStr) -> Result<bool, VulkanError> {
    // SAFETY: plain query on a loaded entry.
    let extensions = unsafe { entry.enumerate_instance_extension_properties(None) }
        .during("vkEnumerateInstanceExtensionProperties")?;
    Ok(contains_extension(&extensions, name))
}

fn contains_extension(extensions: &[vk::ExtensionProperties], name: &CStr) -> bool {
    extensions
        .iter()
        .any(|extension| extension.extension_name_as_c_str() == Ok(name))
}

fn instance_extensions(
    display: Option<RawDisplayHandle>,
    debug_setup: &DebugSetup,
) -> Result<Vec<*const core::ffi::c_char>, VulkanError> {
    let mut extensions = Vec::new();
    if let Some(display) = display {
        let surface_extensions = ash_window::enumerate_required_extensions(display)
            .during("ash_window::enumerate_required_extensions")?;
        extensions.extend_from_slice(surface_extensions);
    }
    if debug_setup.debug_utils {
        extensions.push(ash::ext::debug_utils::NAME.as_ptr());
    }
    if debug_setup.sync_validation {
        extensions.push(ash::ext::layer_settings::NAME.as_ptr());
    }
    Ok(extensions)
}

fn create_instance(
    entry: &ash::Entry,
    extensions: &[*const core::ffi::c_char],
    debug_setup: &DebugSetup,
) -> Result<ash::Instance, VulkanError> {
    let app_info = vk::ApplicationInfo::default()
        .application_name(c"bevy")
        .engine_name(c"bevy_vulkan")
        .api_version(vk::API_VERSION_1_3);
    let layers = if debug_setup.validation_layer {
        vec![VALIDATION_LAYER.as_ptr()]
    } else {
        Vec::new()
    };

    let sync_on = vk::TRUE.to_ne_bytes();
    let mut settings = [vk::LayerSettingEXT::default()
        .layer_name(VALIDATION_LAYER)
        .setting_name(c"validate_sync")
        .ty(vk::LayerSettingTypeEXT::BOOL32)
        .values(&sync_on)];
    // ash 0.38's `values` takes bytes and stores the byte count, but the count is
    // in values of `ty`: one 32-bit bool here.
    settings[0].value_count = 1;
    let mut layer_settings = vk::LayerSettingsCreateInfoEXT::default().settings(&settings);
    // Chained so that instance creation and destruction are validated too.
    let mut messenger_info = messenger_create_info();

    let mut create_info = vk::InstanceCreateInfo::default()
        .application_info(&app_info)
        .enabled_layer_names(&layers)
        .enabled_extension_names(extensions);
    if debug_setup.sync_validation {
        create_info = create_info.push_next(&mut layer_settings);
    }
    if debug_setup.debug_utils {
        create_info = create_info.push_next(&mut messenger_info);
    }
    // SAFETY: every pointer in `create_info` refers to locals that outlive the call.
    let instance =
        unsafe { entry.create_instance(&create_info, None) }.during("vkCreateInstance")?;
    info!(
        "Vulkan instance created (validation: {}, sync validation: {})",
        debug_setup.validation_layer, debug_setup.sync_validation
    );
    Ok(instance)
}

fn messenger_create_info() -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
    vk::DebugUtilsMessengerCreateInfoEXT::default()
        .message_severity(
            vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                | vk::DebugUtilsMessageSeverityFlagsEXT::INFO,
        )
        .message_type(
            vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
        )
        .pfn_user_callback(Some(debug_callback))
}

fn create_messenger(
    entry: &ash::Entry,
    instance: &ash::Instance,
) -> Result<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT), VulkanError> {
    let debug_fn = ash::ext::debug_utils::Instance::new(entry, instance);
    // SAFETY: the instance was created with VK_EXT_debug_utils enabled.
    let messenger =
        unsafe { debug_fn.create_debug_utils_messenger(&messenger_create_info(), None) }
            .during("vkCreateDebugUtilsMessengerEXT")?;
    Ok((debug_fn, messenger))
}

/// Routes layer and driver messages to `bevy_log`, and counts validation errors.
///
/// # Safety
/// Called only by the Vulkan loader, with null or valid callback data.
unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    message_type: vk::DebugUtilsMessageTypeFlagsEXT,
    callback_data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user_data: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the loader passes either null or valid callback data for the call's duration.
    let message = unsafe { callback_data.as_ref() }
        .and_then(|data| {
            // SAFETY: `p_message` is null or a NUL-terminated string owned by the caller.
            unsafe { data.message_as_c_str() }
        })
        .map_or_else(|| "<no message>".into(), CStr::to_string_lossy);

    match severity {
        vk::DebugUtilsMessageSeverityFlagsEXT::ERROR => {
            if message_type.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION) {
                VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
            error!("[vulkan {message_type:?}] {message}");
        }
        vk::DebugUtilsMessageSeverityFlagsEXT::WARNING => {
            warn!("[vulkan {message_type:?}] {message}");
        }
        vk::DebugUtilsMessageSeverityFlagsEXT::INFO => {
            debug!("[vulkan {message_type:?}] {message}");
        }
        _ => trace!("[vulkan {message_type:?}] {message}"),
    }
    vk::FALSE
}
