use ash::vk::PipelineCreateFlags2KHR as F;

use super::library::{
    check_library_flags, check_linking, check_replay_handles, LibraryInterface, LinkedLibrary,
    Linking,
};
use super::RayTracingError;

const INTERFACE: LibraryInterface = LibraryInterface {
    max_payload_size: 4,
    max_hit_attribute_size: 8,
};
const LIBRARY: LinkedLibrary = LinkedLibrary {
    group_count: 2,
    max_recursion_depth: 1,
    interface: INTERFACE,
};
const PLAIN: Linking<'static> = Linking {
    own_groups: 3,
    building_library: false,
    max_recursion_depth: 1,
    interface: None,
    libraries: &[],
};
const MAX_HIT_ATTRIBUTES: u32 = 32;

fn check(linking: &Linking<'_>) -> Result<u32, RayTracingError> {
    check_linking(linking, MAX_HIT_ATTRIBUTES)
}

fn invalid(linking: &Linking<'_>) -> bool {
    matches!(check(linking), Err(RayTracingError::Invalid(_)))
}

#[test]
fn a_plain_pipeline_counts_its_own_groups() {
    assert_eq!(check(&PLAIN), Ok(3));
}

#[test]
fn a_linked_pipeline_counts_its_libraries_groups_after_its_own() {
    let linked = Linking {
        own_groups: 1,
        interface: Some(INTERFACE),
        libraries: &[LIBRARY, LIBRARY],
        ..PLAIN
    };
    assert_eq!(check(&linked), Ok(5));
    assert_eq!(
        check(&Linking {
            own_groups: 0,
            ..linked
        }),
        Ok(4)
    );
}

#[test]
fn a_pipeline_has_groups_somewhere() {
    assert!(invalid(&Linking {
        own_groups: 0,
        ..PLAIN
    }));
}

#[test]
fn libraries_and_linked_pipelines_need_an_interface() {
    let library = Linking {
        building_library: true,
        ..PLAIN
    };
    assert!(invalid(&library));
    assert_eq!(
        check(&Linking {
            interface: Some(INTERFACE),
            ..library
        }),
        Ok(3)
    );
    assert!(invalid(&Linking {
        libraries: &[LIBRARY],
        ..PLAIN
    }));
}

#[test]
fn hit_attributes_stay_within_the_limit() {
    let wide = LibraryInterface {
        max_hit_attribute_size: 64,
        ..INTERFACE
    };
    let library = Linking {
        building_library: true,
        interface: Some(wide),
        ..PLAIN
    };
    assert!(matches!(
        check(&library),
        Err(RayTracingError::Limit {
            value: 64,
            max: 32,
            ..
        })
    ));
}

#[test]
fn libraries_share_the_pipelines_recursion_and_interface() {
    let linked = Linking {
        interface: Some(INTERFACE),
        libraries: &[LIBRARY],
        ..PLAIN
    };
    assert!(invalid(&Linking {
        max_recursion_depth: 2,
        ..linked
    }));
    let other = LibraryInterface {
        max_payload_size: 16,
        ..INTERFACE
    };
    assert!(invalid(&Linking {
        interface: Some(other),
        ..linked
    }));
}

#[test]
fn replay_handles_are_one_per_group() {
    assert_eq!(check_replay_handles(192, 3, 64), Ok(()));
    assert!(matches!(
        check_replay_handles(128, 3, 64),
        Err(RayTracingError::Invalid(_))
    ));
    assert!(matches!(
        check_replay_handles(0, 3, 0),
        Err(RayTracingError::Invalid(_))
    ));
}

#[test]
fn libraries_have_the_pipelines_ray_tracing_flags() {
    let missing = Err(RayTracingError::Invalid(
        "libraries have the ray tracing flags of the pipeline linking them",
    ));
    for flag in [
        F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY,
        F::RAY_TRACING_SKIP_AABBS,
        F::RAY_TRACING_SKIP_TRIANGLES,
        F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS,
        F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS,
        F::RAY_TRACING_NO_NULL_INTERSECTION_SHADERS,
        F::RAY_TRACING_NO_NULL_MISS_SHADERS,
        F::RAY_TRACING_OPACITY_MICROMAP_EXT,
        F::RAY_TRACING_DISPLACEMENT_MICROMAP_NV,
    ] {
        let library = F::LIBRARY | flag;
        assert_eq!(check_library_flags(flag, [library, library]), Ok(()));
        assert_eq!(check_library_flags(F::empty(), [library]), Ok(()));
        let refused = check_library_flags(flag, [library, F::LIBRARY]);
        assert_eq!(refused, missing, "{flag:?}");
    }
    let unshared = F::ALLOW_DERIVATIVES;
    assert_eq!(check_library_flags(unshared, [F::LIBRARY]), Ok(()));
}

#[test]
fn libraries_and_their_pipeline_agree_on_descriptor_buffers() {
    let plain = F::LIBRARY;
    let buffers = F::LIBRARY | F::DESCRIPTOR_BUFFER_EXT;
    let mixed = Err(RayTracingError::Invalid(
        "a pipeline and its libraries all use descriptor buffers or none do",
    ));
    assert_eq!(check_library_flags(F::empty(), [plain, plain]), Ok(()));
    assert_eq!(
        check_library_flags(F::DESCRIPTOR_BUFFER_EXT, [buffers]),
        Ok(())
    );
    assert_eq!(check_library_flags(F::DESCRIPTOR_BUFFER_EXT, []), Ok(()));
    assert_eq!(
        check_library_flags(F::DESCRIPTOR_BUFFER_EXT, [buffers, plain]),
        mixed
    );
    assert_eq!(check_library_flags(F::empty(), [plain, buffers]), mixed);
}
