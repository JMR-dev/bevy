//! Works out which extensions to enable for a request, adding what they depend on.

use alloc::ffi::CString;
use alloc::vec::Vec;
use core::ffi::CStr;

use crate::capabilities::extension_info::{
    Depends, ExtensionInfo, ExtensionKind, Platform, Replacement,
};
use crate::capabilities::registry::extension;

/// What to enable, and what the instance or device offers.
#[derive(Clone, Copy, Debug)]
pub struct ResolveRequest<'a> {
    /// Whether these are instance or device extensions.
    pub kind: ExtensionKind,
    /// The extensions the caller wants.
    pub requested: &'a [&'a CStr],
    /// The extensions the implementation reports.
    pub available: &'a [&'a CStr],
    /// The API version in use: the instance's, or the device's for device extensions.
    pub api_version: u32,
    /// For device extensions, those already enabled on the instance.
    pub instance_extensions: &'a [&'a CStr],
    /// Platforms whose extensions may be enabled.
    pub platforms: &'a [Platform],
}

/// The outcome of [`resolve_extensions`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedExtensions {
    /// Extensions to enable, requested ones and their dependencies.
    pub enabled: Vec<&'static CStr>,
    /// Requested extensions that are core at the API version, so need no enabling.
    pub in_core: Vec<&'static CStr>,
}

/// Why a request can't be met.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// The name isn't a Vulkan extension ash knows.
    #[error("{0:?} is not a known Vulkan extension")]
    Unknown(CString),
    /// A device extension was asked of the instance, or the other way round.
    #[error("{0:?} belongs to the other of instance and device")]
    WrongKind(&'static CStr),
    /// The extension belongs to a platform that wasn't allowed.
    #[error("{0:?} needs the {1:?} platform, which wasn't allowed")]
    Platform(&'static CStr, Platform),
    /// The implementation doesn't offer it.
    #[error("{0:?} is not available")]
    Unavailable(&'static CStr),
    /// None of the extension's dependency branches can be met.
    #[error("the dependencies of {0:?} can't be met")]
    Unsatisfiable(&'static CStr),
}

/// Resolves `request` into the extensions to enable.
///
/// A dependency expression's branches are tried in order, preferring one that
/// needs no new extension. Dependencies are added greedily, without
/// backtracking: when a chosen branch's own dependencies fail, the request fails.
pub fn resolve_extensions(
    request: &ResolveRequest<'_>,
) -> Result<ResolvedExtensions, ResolveError> {
    let mut resolved = ResolvedExtensions::default();
    let mut pending = request
        .requested
        .iter()
        .rev()
        .map(|name| known(name))
        .collect::<Result<Vec<_>, _>>()?;
    // Ends: each extension is enabled at most once, and each one pushes only the
    // finitely many names in its dependency expression.
    while let Some(info) = pending.pop() {
        if resolved.enabled.contains(&info.name) || resolved.in_core.contains(&info.name) {
            continue;
        }
        if info.kind != request.kind {
            return Err(ResolveError::WrongKind(info.name));
        }
        if in_core(info, request) {
            resolved.in_core.push(info.name);
            continue;
        }
        check_enableable(info, request)?;
        resolved.enabled.push(info.name);
        let Some(depends) = info.depends else {
            continue;
        };
        let needed = plan(&depends, request, &resolved.enabled)
            .ok_or(ResolveError::Unsatisfiable(info.name))?;
        for name in needed {
            pending.push(known(name)?);
        }
    }
    Ok(resolved)
}

fn known(name: &CStr) -> Result<&'static ExtensionInfo, ResolveError> {
    extension(name).ok_or_else(|| ResolveError::Unknown(name.into()))
}

/// Whether core provides `info`, so it needn't be enabled. An extension
/// requested by name that the device offers is enabled anyway: some
/// promotions left features and commands behind, such as
/// `VK_EXT_extended_dynamic_state2`'s logic op and patch control points.
fn in_core(info: &ExtensionInfo, request: &ResolveRequest<'_>) -> bool {
    let named_and_offered =
        request.requested.contains(&info.name) && request.available.contains(&info.name);
    promoted(info, request.api_version) && !named_and_offered
}

fn promoted(info: &ExtensionInfo, api_version: u32) -> bool {
    matches!(info.promoted_to, Some(Replacement::Core(version)) if api_version >= version)
}

fn check_enableable(
    info: &ExtensionInfo,
    request: &ResolveRequest<'_>,
) -> Result<(), ResolveError> {
    if let Some(platform) = info.platform
        && !request.platforms.contains(&platform)
    {
        return Err(ResolveError::Platform(info.name, platform));
    }
    if !request.available.contains(&info.name) {
        return Err(ResolveError::Unavailable(info.name));
    }
    Ok(())
}

/// The new extensions that would satisfy `depends`, or `None` if nothing can.
///
/// Recursion depth is the nesting depth of one generated registry expression.
fn plan(
    depends: &Depends,
    request: &ResolveRequest<'_>,
    enabled: &[&'static CStr],
) -> Option<Vec<&'static CStr>> {
    match *depends {
        Depends::Version(version) => (request.api_version >= version).then(Vec::new),
        Depends::Extension(name) => plan_extension(name, request, enabled),
        Depends::All(operands) => {
            let mut needed = Vec::new();
            for operand in operands {
                needed.extend(plan(operand, request, enabled)?);
            }
            Some(needed)
        }
        Depends::Any(operands) => {
            let options: Vec<_> = operands
                .iter()
                .filter_map(|operand| plan(operand, request, enabled))
                .collect();
            let free = options.iter().position(Vec::is_empty);
            options.into_iter().nth(free.unwrap_or(0))
        }
    }
}

fn plan_extension(
    name: &'static CStr,
    request: &ResolveRequest<'_>,
    enabled: &[&'static CStr],
) -> Option<Vec<&'static CStr>> {
    let info = extension(name)?;
    if enabled.contains(&name) || promoted(info, request.api_version) {
        return Some(Vec::new());
    }
    if info.kind != request.kind {
        return request.instance_extensions.contains(&name).then(Vec::new);
    }
    check_enableable(info, request).ok()?;
    Some(alloc::vec![name])
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use core::ffi::CStr;

    use ash::vk;

    use super::*;
    use crate::capabilities::extension_info::{ExtensionKind, Platform};

    fn device_request<'a>(
        requested: &'a [&'a CStr],
        available: &'a [&'a CStr],
        api_version: u32,
    ) -> ResolveRequest<'a> {
        ResolveRequest {
            kind: ExtensionKind::Device,
            requested,
            available,
            api_version,
            instance_extensions: &[ash::khr::surface::NAME],
            platforms: &[],
        }
    }

    fn sorted(mut names: Vec<&'static CStr>) -> Vec<&'static CStr> {
        names.sort();
        names
    }

    #[test]
    fn enables_an_extension_whose_dependency_is_on_the_instance() {
        let names = [ash::khr::swapchain::NAME];
        let resolved = resolve_extensions(&device_request(&names, &names, vk::API_VERSION_1_3));
        assert_eq!(resolved.unwrap().enabled, names);
    }

    #[test]
    fn accepts_an_instance_dependency_that_became_core() {
        let names = [
            ash::khr::external_fence::NAME,
            ash::khr::external_semaphore::NAME,
            ash::khr::device_group::NAME,
        ];
        let mut request = device_request(&names, &names, vk::API_VERSION_1_3);
        request.instance_extensions = &[];
        assert_eq!(resolve_extensions(&request).unwrap().enabled, names);
        request.api_version = vk::API_VERSION_1_0;
        assert_eq!(
            resolve_extensions(&request),
            Err(ResolveError::Unsatisfiable(ash::khr::external_fence::NAME))
        );
    }

    #[test]
    fn rejects_an_extension_whose_instance_dependency_is_missing() {
        let names = [ash::khr::swapchain::NAME];
        let mut request = device_request(&names, &names, vk::API_VERSION_1_3);
        request.instance_extensions = &[];
        assert_eq!(
            resolve_extensions(&request),
            Err(ResolveError::Unsatisfiable(ash::khr::swapchain::NAME))
        );
    }

    #[test]
    fn leaves_promoted_extensions_the_device_lacks_to_core() {
        let names = [ash::khr::dynamic_rendering::NAME];
        let resolved =
            resolve_extensions(&device_request(&names, &[], vk::API_VERSION_1_3)).unwrap();
        assert!(resolved.enabled.is_empty());
        assert_eq!(resolved.in_core, names);
    }

    #[test]
    fn enables_promoted_extensions_requested_by_name_when_offered() {
        // Vulkan 1.3 promoted VK_EXT_extended_dynamic_state2 but left its
        // logic op and patch control point features behind.
        let names = [ash::ext::extended_dynamic_state2::NAME];
        let resolved =
            resolve_extensions(&device_request(&names, &names, vk::API_VERSION_1_3)).unwrap();
        assert_eq!(resolved.enabled, names);
        assert!(resolved.in_core.is_empty());
    }

    #[test]
    fn adds_dependencies_below_the_promotion_version() {
        let requested = [ash::khr::dynamic_rendering::NAME];
        let available = [
            ash::khr::dynamic_rendering::NAME,
            ash::khr::depth_stencil_resolve::NAME,
            ash::khr::create_renderpass2::NAME,
        ];
        let resolved =
            resolve_extensions(&device_request(&requested, &available, vk::API_VERSION_1_1))
                .unwrap();
        assert_eq!(
            sorted(resolved.enabled),
            sorted(available.to_vec()),
            "depth_stencil_resolve needs create_renderpass2 below 1.2"
        );
    }

    #[test]
    fn prefers_a_dependency_branch_that_needs_nothing_new() {
        // descriptor_buffer depends on (... + synchronization2), VK_VERSION_1_3.
        let requested = [ash::ext::descriptor_buffer::NAME];
        let available = [
            ash::ext::descriptor_buffer::NAME,
            ash::khr::synchronization2::NAME,
        ];
        let resolved =
            resolve_extensions(&device_request(&requested, &available, vk::API_VERSION_1_3))
                .unwrap();
        assert_eq!(resolved.enabled, requested);
    }

    #[test]
    fn adds_dependencies_transitively() {
        let requested = [ash::khr::ray_tracing_pipeline::NAME];
        let available = [
            ash::khr::ray_tracing_pipeline::NAME,
            ash::khr::acceleration_structure::NAME,
            ash::khr::deferred_host_operations::NAME,
            ash::khr::spirv_1_4::NAME,
        ];
        let resolved =
            resolve_extensions(&device_request(&requested, &available, vk::API_VERSION_1_3))
                .unwrap();
        assert_eq!(
            sorted(resolved.enabled),
            sorted(vec![
                ash::khr::ray_tracing_pipeline::NAME,
                ash::khr::acceleration_structure::NAME,
                ash::khr::deferred_host_operations::NAME,
            ]),
            "spirv_1_4 is core in 1.2"
        );
    }

    #[test]
    fn adds_dependencies_the_pinned_registry_left_out() {
        let cases: [(&CStr, &[&CStr]); 3] = [
            (ash::khr::present_id::NAME, &[ash::khr::swapchain::NAME]),
            (
                ash::ext::image_compression_control_swapchain::NAME,
                &[
                    ash::ext::image_compression_control::NAME,
                    ash::khr::swapchain::NAME,
                ],
            ),
            (
                ash::nv::low_latency2::NAME,
                &[ash::khr::present_id::NAME, ash::khr::swapchain::NAME],
            ),
        ];
        for (name, needed) in cases {
            let requested = [name];
            let available = [&requested[..], needed].concat();
            let request = device_request(&requested, &available, vk::API_VERSION_1_3);
            let resolved = resolve_extensions(&request).unwrap();
            assert_eq!(sorted(resolved.enabled), sorted(available));
        }
        let names = [ash::khr::present_id::NAME];
        assert_eq!(
            resolve_extensions(&device_request(&names, &names, vk::API_VERSION_1_3)),
            Err(ResolveError::Unsatisfiable(ash::khr::present_id::NAME))
        );
    }

    #[test]
    fn enables_each_extension_once() {
        let names = [ash::khr::swapchain::NAME, ash::khr::swapchain::NAME];
        let resolved =
            resolve_extensions(&device_request(&names, &names, vk::API_VERSION_1_3)).unwrap();
        assert_eq!(resolved.enabled, [ash::khr::swapchain::NAME]);
    }

    #[test]
    fn rejects_unknown_and_unavailable_extensions() {
        let unknown = [c"VK_NOT_an_extension"];
        assert_eq!(
            resolve_extensions(&device_request(&unknown, &unknown, vk::API_VERSION_1_3)),
            Err(ResolveError::Unknown(c"VK_NOT_an_extension".into()))
        );
        let missing = [ash::khr::ray_tracing_pipeline::NAME];
        assert_eq!(
            resolve_extensions(&device_request(&missing, &[], vk::API_VERSION_1_3)),
            Err(ResolveError::Unavailable(
                ash::khr::ray_tracing_pipeline::NAME
            ))
        );
    }

    #[test]
    fn rejects_an_extension_of_the_other_kind() {
        let names = [ash::khr::surface::NAME];
        assert_eq!(
            resolve_extensions(&device_request(&names, &names, vk::API_VERSION_1_3)),
            Err(ResolveError::WrongKind(ash::khr::surface::NAME))
        );
    }

    #[test]
    fn enables_platform_extensions_only_for_allowed_platforms() {
        let requested = [ash::khr::wayland_surface::NAME];
        let available = [ash::khr::wayland_surface::NAME, ash::khr::surface::NAME];
        let mut request = ResolveRequest {
            kind: ExtensionKind::Instance,
            requested: &requested,
            available: &available,
            api_version: vk::API_VERSION_1_3,
            instance_extensions: &[],
            platforms: &[],
        };
        assert_eq!(
            resolve_extensions(&request),
            Err(ResolveError::Platform(
                ash::khr::wayland_surface::NAME,
                Platform::Wayland
            ))
        );
        request.platforms = &[Platform::Wayland];
        let resolved = resolve_extensions(&request).unwrap();
        assert_eq!(
            sorted(resolved.enabled),
            sorted(available.to_vec()),
            "wayland_surface brings in surface"
        );
    }
}
