//! Checks for ray tracing pipeline libraries, linking and replayed group
//! handles. Pure: no Vulkan calls.

use ash::vk::PipelineCreateFlags2KHR as F;

use super::RayTracingError;

/// The most a library's or linked pipeline's shaders pass between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryInterface {
    /// Bytes of the largest ray payload.
    pub max_payload_size: u32,
    /// Bytes of the largest hit attributes.
    pub max_hit_attribute_size: u32,
}

/// What linking needs to know of one library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkedLibrary {
    /// Its shader groups.
    pub group_count: u32,
    /// The recursion depth it was made with.
    pub max_recursion_depth: u32,
    /// The interface it was made with.
    pub interface: LibraryInterface,
}

/// A pipeline being made, as linking sees it.
#[derive(Clone, Copy, Debug)]
pub struct Linking<'a> {
    /// The groups it declares itself.
    pub own_groups: u32,
    /// Whether it's made as a library.
    pub building_library: bool,
    /// Its recursion depth.
    pub max_recursion_depth: u32,
    /// Its interface, if any.
    pub interface: Option<LibraryInterface>,
    /// The libraries it links.
    pub libraries: &'a [LinkedLibrary],
}

/// Checks `linking`, and returns the pipeline's groups in all: its own,
/// then each library's in order.
pub fn check_linking(
    linking: &Linking<'_>,
    max_hit_attribute_size: u32,
) -> Result<u32, RayTracingError> {
    check_interface(linking, max_hit_attribute_size)?;
    let mismatched = linking.libraries.iter().any(|library| {
        library.max_recursion_depth != linking.max_recursion_depth
            || Some(library.interface) != linking.interface
    });
    if mismatched {
        return Err(RayTracingError::Invalid(
            "libraries share the linking pipeline's recursion depth and interface",
        ));
    }
    let total = linking
        .libraries
        .iter()
        .try_fold(linking.own_groups, |total, library| {
            total.checked_add(library.group_count)
        });
    match total {
        Some(total) if total > 0 => Ok(total),
        _ => Err(RayTracingError::Invalid(
            "a ray tracing pipeline has groups",
        )),
    }
}

/// The flags every library linked into a pipeline with them was made with.
const LINKED_FLAGS: [F; 9] = [
    F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
    F::RAY_TRACING_SKIP_AABBS,
    F::RAY_TRACING_SKIP_TRIANGLES,
    F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS,
    F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS,
    F::RAY_TRACING_NO_NULL_INTERSECTION_SHADERS,
    F::RAY_TRACING_NO_NULL_MISS_SHADERS,
    F::RAY_TRACING_OPACITY_MICROMAP_EXT,
    F::RAY_TRACING_DISPLACEMENT_MICROMAP_NV,
];

/// Checks libraries made with `libraries` flags have the ray tracing flags
/// of the pipeline with `flags` that links them, and use descriptor buffers
/// only if it does. All the flags include any the RHI adds.
pub(crate) fn check_library_flags(
    flags: F,
    libraries: impl IntoIterator<Item = F>,
) -> Result<(), RayTracingError> {
    let shared = LINKED_FLAGS
        .into_iter()
        .filter(|flag| flags.contains(*flag))
        .fold(F::empty(), |shared, flag| shared | flag);
    let buffers = flags.contains(F::DESCRIPTOR_BUFFER_EXT);
    for library in libraries {
        if !library.contains(shared) {
            return Err(RayTracingError::Invalid(
                "libraries have the ray tracing flags of the pipeline linking them",
            ));
        }
        if library.contains(F::DESCRIPTOR_BUFFER_EXT) != buffers {
            return Err(RayTracingError::Invalid(
                "a pipeline and its libraries all use descriptor buffers or none do",
            ));
        }
    }
    Ok(())
}

/// Checks a library or linking pipeline has an interface, within the
/// device's hit attribute limit.
fn check_interface(
    linking: &Linking<'_>,
    max_hit_attribute_size: u32,
) -> Result<(), RayTracingError> {
    let uses_libraries = linking.building_library || !linking.libraries.is_empty();
    match linking.interface {
        None if uses_libraries => Err(RayTracingError::Invalid(
            "libraries and the pipelines linking them need an interface",
        )),
        Some(interface) if interface.max_hit_attribute_size > max_hit_attribute_size => {
            Err(RayTracingError::Limit {
                what: "the interface's hit attributes",
                value: u64::from(interface.max_hit_attribute_size),
                max: u64::from(max_hit_attribute_size),
            })
        }
        _ => Ok(()),
    }
}

/// Checks `len` bytes hold one replayed handle of `handle_size` bytes for
/// each of `groups` groups.
pub fn check_replay_handles(
    len: usize,
    groups: usize,
    handle_size: u32,
) -> Result<(), RayTracingError> {
    let needed = groups.checked_mul(handle_size as usize);
    match needed {
        Some(needed) if handle_size > 0 && needed == len => Ok(()),
        _ => Err(RayTracingError::Invalid(
            "replayed handles are one per group, of the device's size",
        )),
    }
}
