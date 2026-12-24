//! The Vulkan instance, validation layer setup and debug messenger.

use alloc::ffi::CString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::{c_void, CStr};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLockReadGuard, RwLockWriteGuard};

use ash::vk;
use raw_window_handle::RawDisplayHandle;
use tracing::{debug, error, info, trace, warn};

use crate::call_lock::CallLock;
#[cfg(unix)]
use crate::display::HeldCards;
use crate::error::{VkResultExt, VulkanError};
use crate::instance_extensions::{choose_instance_extensions, InstanceExtensionInput};
use crate::validation::{layer_bool_settings, ValidationExtras, ValidationLog};

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// The Vulkan API version instances are created for.
pub const INSTANCE_API_VERSION: u32 = vk::API_VERSION_1_3;

/// How to create an instance.
#[derive(Default)]
pub struct InstanceOptions {
    /// Adds the surface extensions for this display; `None` for headless use.
    pub display: Option<RawDisplayHandle>,
    /// Receives this instance's validation errors. Keep a clone to read it after the
    /// instance is gone.
    pub validation_log: Arc<ValidationLog>,
    /// Opt-in checks beyond core and synchronization validation.
    pub validation_extras: ValidationExtras,
    /// Instance extensions the caller requires, such as `VK_KHR_display`;
    /// their dependencies are added.
    pub extensions: Vec<&'static CStr>,
}

/// Owns the loader entry, the instance and the debug messenger. Destroyed last.
pub struct InstanceShared {
    pub(crate) entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    pub(crate) surface_fn: ash::khr::surface::Instance,
    /// `VK_KHR_get_surface_capabilities2`, when enabled.
    pub(crate) surface_capabilities2: Option<ash::khr::get_surface_capabilities2::Instance>,
    /// `VK_EXT_headless_surface`, when enabled.
    pub(crate) headless_surface: Option<ash::ext::headless_surface::Instance>,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    validation_layer: bool,
    enabled_extensions: Vec<&'static CStr>,
    /// Held by calls that take a display or a display mode. Every user of
    /// the instance may get the same handles.
    display_calls: CallLock,
    /// Displays are taken over by the instance, so the files they were
    /// taken through close only after `Drop` destroys it.
    #[cfg(unix)]
    held_cards: Mutex<HeldCards>,
    /// The messenger callback holds a raw pointer to this log, so it must outlive
    /// the messenger and the instance; `Drop` destroys both before fields drop.
    validation_log: Arc<ValidationLog>,
}

/// Which debugging aids the instance turns on.
struct DebugSetup {
    validation_layer: bool,
    layer_settings: bool,
    debug_utils: bool,
}

impl InstanceShared {
    /// Creates a Vulkan 1.3 instance.
    pub fn new(options: InstanceOptions) -> Result<Arc<Self>, VulkanError> {
        let mut loader = lock_loader();
        let entry = loaded_entry(&mut loader)?;
        let (debug_setup, extensions) =
            instance_setup(&entry, options.display, &options.extensions)?;
        let log = options.validation_log;
        let settings = if debug_setup.layer_settings {
            layer_bool_settings(true, options.validation_extras)
        } else {
            Vec::new()
        };
        let instance = create_instance(&entry, &extensions, &debug_setup, &settings, &log)?;
        let surface_fn = ash::khr::surface::Instance::new(&entry, &instance);
        let debug = debug_setup
            .debug_utils
            .then(|| create_messenger(&entry, &instance, &log))
            .transpose()
            .inspect_err(|_| {
                // SAFETY: the instance was just made and has no child objects.
                unsafe { instance.destroy_instance(None) };
            })?;
        let enabled = |name: &CStr| extensions.contains(&name);
        let surface_capabilities2 = enabled(ash::khr::get_surface_capabilities2::NAME)
            .then(|| ash::khr::get_surface_capabilities2::Instance::new(&entry, &instance));
        let headless_surface = enabled(ash::ext::headless_surface::NAME)
            .then(|| ash::ext::headless_surface::Instance::new(&entry, &instance));
        Ok(Arc::new(Self {
            entry,
            instance,
            surface_fn,
            surface_capabilities2,
            headless_surface,
            debug,
            validation_layer: debug_setup.validation_layer,
            enabled_extensions: extensions,
            display_calls: CallLock::default(),
            #[cfg(unix)]
            held_cards: Mutex::default(),
            validation_log: log,
        }))
    }

    /// Keeps other calls that take a display or a display mode out until the
    /// guard drops.
    pub(crate) fn exclusive_displays(&self) -> RwLockWriteGuard<'_, ()> {
        self.display_calls.exclusive()
    }

    /// Keeps calls that need a display or a display mode to themselves out
    /// until the guard drops.
    pub(crate) fn shared_displays(&self) -> RwLockReadGuard<'_, ()> {
        self.display_calls.shared()
    }

    /// The DRM files held for displays taken over through them.
    #[cfg(unix)]
    pub(crate) fn held_cards(&self) -> MutexGuard<'_, HeldCards> {
        self.held_cards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The instance extensions that were enabled.
    pub fn enabled_extensions(&self) -> &[&'static CStr] {
        &self.enabled_extensions
    }

    /// Whether `VK_EXT_debug_utils` is enabled, for object names and labels.
    pub fn has_debug_utils(&self) -> bool {
        self.debug.is_some()
    }

    /// The layers enabled on the instance.
    pub fn enabled_layers(&self) -> &'static [&'static CStr] {
        if self.validation_layer {
            &[VALIDATION_LAYER]
        } else {
            &[]
        }
    }

    /// Whether the Khronos validation layer is active, with a messenger to report to.
    pub fn validation_enabled(&self) -> bool {
        self.validation_layer && self.debug.is_some()
    }

    /// The log that receives this instance's validation errors.
    pub fn validation_log(&self) -> &Arc<ValidationLog> {
        &self.validation_log
    }
}

impl Drop for InstanceShared {
    fn drop(&mut self) {
        let _loader = lock_loader();
        // SAFETY: every child object holds an `Arc` to this instance, so none remain.
        unsafe {
            if let Some((debug_fn, messenger)) = self.debug.take() {
                debug_fn.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
        let errors = self.validation_log.error_count();
        if errors > 0 {
            error!("Vulkan validation reported {errors} error(s) for this instance");
        }
    }
}

/// The Vulkan loader, loaded once and never unloaded, behind the lock that
/// serializes its global commands and instance creation and destruction.
///
/// The spec makes those commands thread-safe, but with NVIDIA 620.85 two
/// threads creating instances at once crashed: one called a null pointer in
/// the loader's `loader_icd_scan` while the other was in the driver's
/// `vk_icdNegotiateLoaderICDInterfaceVersion`.
static LOADER: Mutex<Option<ash::Entry>> = Mutex::new(None);

fn lock_loader() -> MutexGuard<'static, Option<ash::Entry>> {
    // The guarded value is only ever replaced whole, so a poisoned lock still holds
    // a usable entry or none.
    LOADER.lock().unwrap_or_else(PoisonError::into_inner)
}

fn loaded_entry(loader: &mut Option<ash::Entry>) -> Result<ash::Entry, VulkanError> {
    if let Some(entry) = loader {
        return Ok(entry.clone());
    }
    // SAFETY: loading the system Vulkan loader runs its initialization code,
    // which is the documented way to obtain an entry; the lock is held.
    let entry = unsafe { ash::Entry::load() }?;
    *loader = Some(entry.clone());
    Ok(entry)
}

/// Whether to load the validation layer: in debug builds, when it is installed.
fn wants_validation_layer(entry: &ash::Entry) -> Result<bool, VulkanError> {
    if !cfg!(debug_assertions) {
        return Ok(false);
    }
    // SAFETY: plain query on a loaded entry.
    let layers = unsafe { entry.enumerate_instance_layer_properties() }
        .during("vkEnumerateInstanceLayerProperties")?;
    let installed = layers
        .iter()
        .any(|layer| layer.layer_name_as_c_str() == Ok(VALIDATION_LAYER));
    if !installed {
        warn!("{VALIDATION_LAYER:?} is not installed; running without validation");
    }
    Ok(installed)
}

/// Instance extensions offered by the loader and drivers, and by the
/// validation layer when it is loaded.
fn available_extensions(
    entry: &ash::Entry,
    validation_layer: bool,
) -> Result<Vec<CString>, VulkanError> {
    // SAFETY: plain query on a loaded entry.
    let mut properties = unsafe { entry.enumerate_instance_extension_properties(None) }
        .during("vkEnumerateInstanceExtensionProperties")?;
    if validation_layer {
        // SAFETY: plain query on a loaded entry, for a layer known to be present.
        let layer =
            unsafe { entry.enumerate_instance_extension_properties(Some(VALIDATION_LAYER)) }
                .during("vkEnumerateInstanceExtensionProperties (validation layer)")?;
        properties.extend(layer);
    }
    let mut names: Vec<CString> = properties
        .iter()
        .filter_map(|extension| extension.extension_name_as_c_str().ok())
        .map(CStr::to_owned)
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn choose_debug_setup(validation_layer: bool, available: &[&CStr]) -> DebugSetup {
    let layer_settings = validation_layer && available.contains(&ash::ext::layer_settings::NAME);
    if validation_layer && !layer_settings {
        warn!("VK_EXT_layer_settings is unavailable; synchronization validation is off");
    }
    DebugSetup {
        validation_layer,
        layer_settings,
        debug_utils: cfg!(debug_assertions) && available.contains(&ash::ext::debug_utils::NAME),
    }
}

/// The window system's surface extensions for `display`, if any.
fn surface_extensions(
    display: Option<RawDisplayHandle>,
) -> Result<Vec<&'static CStr>, VulkanError> {
    let Some(display) = display else {
        return Ok(Vec::new());
    };
    let names = ash_window::enumerate_required_extensions(display)
        .during("ash_window::enumerate_required_extensions")?;
    // SAFETY: ash-window returns pointers to ash's static, NUL-terminated
    // extension name constants.
    Ok(names
        .iter()
        .map(|&name| unsafe { CStr::from_ptr(name) })
        .collect())
}

/// The debugging aids and the resolved extension list for a new instance.
fn instance_setup(
    entry: &ash::Entry,
    display: Option<RawDisplayHandle>,
    requested: &[&'static CStr],
) -> Result<(DebugSetup, Vec<&'static CStr>), VulkanError> {
    let validation_layer = wants_validation_layer(entry)?;
    let owned = available_extensions(entry, validation_layer)?;
    let available: Vec<&CStr> = owned.iter().map(CString::as_c_str).collect();
    let debug_setup = choose_debug_setup(validation_layer, &available);
    let surface = surface_extensions(display)?;
    let resolved = choose_instance_extensions(&InstanceExtensionInput {
        surface: &surface,
        requested,
        available: &available,
        debug_utils: debug_setup.debug_utils,
        layer_settings: debug_setup.layer_settings,
    })?;
    debug!("Enabling instance extensions {:?}", resolved.enabled);
    Ok((debug_setup, resolved.enabled))
}

fn create_instance(
    entry: &ash::Entry,
    extensions: &[&'static CStr],
    debug_setup: &DebugSetup,
    setting_names: &[&'static CStr],
    log: &Arc<ValidationLog>,
) -> Result<ash::Instance, VulkanError> {
    let extension_names: Vec<_> = extensions.iter().map(|name| name.as_ptr()).collect();
    let app_info = vk::ApplicationInfo::default()
        .application_name(c"bevy")
        .engine_name(c"bevy_vulkan")
        .api_version(INSTANCE_API_VERSION);
    let layers = if debug_setup.validation_layer {
        vec![VALIDATION_LAYER.as_ptr()]
    } else {
        Vec::new()
    };

    let enabled = vk::TRUE.to_ne_bytes();
    let settings = bool_layer_settings(setting_names, &enabled);
    let mut layer_settings = vk::LayerSettingsCreateInfoEXT::default().settings(&settings);
    // Chained so that instance creation and destruction are validated too.
    let mut messenger_info = messenger_create_info(log);

    let mut create_info = vk::InstanceCreateInfo::default()
        .application_info(&app_info)
        .enabled_layer_names(&layers)
        .enabled_extension_names(&extension_names);
    if !settings.is_empty() {
        create_info = create_info.push_next(&mut layer_settings);
    }
    if debug_setup.debug_utils {
        create_info = create_info.push_next(&mut messenger_info);
    }
    // SAFETY: every pointer in `create_info` refers to locals that outlive the call,
    // and the messenger's user data points at a log the caller keeps alive.
    let instance =
        unsafe { entry.create_instance(&create_info, None) }.during("vkCreateInstance")?;
    info!(
        "Vulkan instance created (validation: {}, layer settings: {setting_names:?})",
        debug_setup.validation_layer
    );
    Ok(instance)
}

/// One `VK_TRUE` setting per name, for the Khronos layer.
fn bool_layer_settings<'a>(
    names: &[&'a CStr],
    enabled: &'a [u8; 4],
) -> Vec<vk::LayerSettingEXT<'a>> {
    names
        .iter()
        .map(|name| {
            let mut setting = vk::LayerSettingEXT::default()
                .layer_name(VALIDATION_LAYER)
                .setting_name(name)
                .ty(vk::LayerSettingTypeEXT::BOOL32)
                .values(enabled);
            // ash 0.38's `values` takes bytes and stores the byte count, but the count
            // is in values of `ty`: one 32-bit bool here.
            setting.value_count = 1;
            setting
        })
        .collect()
}

fn messenger_create_info(log: &Arc<ValidationLog>) -> vk::DebugUtilsMessengerCreateInfoEXT<'_> {
    let user_data = Arc::as_ptr(log).cast_mut().cast::<c_void>();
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
        .user_data(user_data)
}

fn create_messenger(
    entry: &ash::Entry,
    instance: &ash::Instance,
    log: &Arc<ValidationLog>,
) -> Result<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT), VulkanError> {
    let debug_fn = ash::ext::debug_utils::Instance::new(entry, instance);
    // SAFETY: the instance was created with VK_EXT_debug_utils enabled, and the user
    // data points at a log that `InstanceShared` keeps alive past the messenger.
    let messenger =
        unsafe { debug_fn.create_debug_utils_messenger(&messenger_create_info(log), None) }
            .during("vkCreateDebugUtilsMessengerEXT")?;
    Ok((debug_fn, messenger))
}

/// Routes layer and driver messages to `tracing`, and records validation errors.
///
/// # Safety
/// Called only by the Vulkan loader, with null or valid callback data, and with
/// `user_data` set by [`messenger_create_info`] to a live [`ValidationLog`].
unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    message_type: vk::DebugUtilsMessageTypeFlagsEXT,
    callback_data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    user_data: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the loader passes either null or valid callback data for the call's duration.
    let data = unsafe { callback_data.as_ref() };
    // SAFETY: `p_message` is null or a NUL-terminated string owned by the caller.
    let message = data.and_then(|data| unsafe { data.message_as_c_str() });
    // SAFETY: `p_message_id_name` is null or a NUL-terminated string owned by the caller.
    let message_id = data.and_then(|data| unsafe { data.message_id_name_as_c_str() });
    let message = message.map_or_else(|| "<no message>".into(), CStr::to_string_lossy);

    match severity {
        vk::DebugUtilsMessageSeverityFlagsEXT::ERROR => {
            if message_type.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION) {
                // SAFETY: the user data is the instance's `ValidationLog`, which lives
                // until after the messenger and the instance are destroyed.
                if let Some(log) = unsafe { user_data.cast::<ValidationLog>().as_ref() } {
                    let message_id = message_id.map(CStr::to_string_lossy);
                    log.record_error(message_id.as_deref());
                }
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
