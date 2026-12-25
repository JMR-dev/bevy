use ash::vk;

use super::rules::{
    build_flag_features, check_address, check_compaction, check_geometry_flags, check_index_type,
    check_scratch, check_shapes, check_stride, check_update, instance, instance_bytes,
    vertex_alignment, AccelError, AccelLimits, BuiltState, Level, Shape,
};
use crate::capabilities::capability::Feature;

type Flags = vk::BuildAccelerationStructureFlagsKHR;

fn limits() -> AccelLimits {
    AccelLimits {
        max_geometries: 4,
        max_instances: 100,
        max_primitives: 1000,
        scratch_alignment: 128,
    }
}

#[test]
fn a_top_level_holds_exactly_one_instances_geometry() {
    let limits = limits();
    assert_eq!(
        check_shapes(Level::Top, &[Shape::Instances(3)], &limits),
        Ok(())
    );
    let wrong: [&[Shape]; 3] = [
        &[],
        &[Shape::Instances(1), Shape::Instances(1)],
        &[Shape::Triangles(1)],
    ];
    for shapes in wrong {
        assert_eq!(
            check_shapes(Level::Top, shapes, &limits),
            Err(AccelError::Invalid(
                "a top level holds one instances geometry"
            ))
        );
    }
    assert_eq!(
        check_shapes(Level::Top, &[Shape::Instances(101)], &limits),
        Err(AccelError::Limit {
            what: "maxInstanceCount",
            value: 101,
            max: 100,
        })
    );
}

#[test]
fn a_bottom_level_holds_triangles_or_boxes_of_one_kind() {
    let limits = limits();
    let triangles = [Shape::Triangles(10), Shape::Triangles(20)];
    assert_eq!(check_shapes(Level::Bottom, &triangles, &limits), Ok(()));
    assert_eq!(
        check_shapes(
            Level::Bottom,
            &[Shape::Triangles(1), Shape::Aabbs(1)],
            &limits
        ),
        Err(AccelError::Invalid(
            "a bottom level's geometries are all one kind"
        ))
    );
    assert_eq!(
        check_shapes(Level::Bottom, &[Shape::Instances(1)], &limits),
        Err(AccelError::Invalid("instances belong in a top level"))
    );
}

#[test]
fn a_bottom_level_stays_within_geometry_and_primitive_limits() {
    let limits = limits();
    let five = [Shape::Aabbs(1); 5];
    assert_eq!(
        check_shapes(Level::Bottom, &five, &limits),
        Err(AccelError::Limit {
            what: "maxGeometryCount",
            value: 5,
            max: 4,
        })
    );
    let many = [Shape::Triangles(600), Shape::Triangles(600)];
    assert_eq!(
        check_shapes(Level::Bottom, &many, &limits),
        Err(AccelError::Limit {
            what: "maxPrimitiveCount",
            value: 1200,
            max: 1000,
        })
    );
}

#[test]
fn triangles_index_with_none_or_16_or_32_bit_indices() {
    for index_type in [
        vk::IndexType::NONE_KHR,
        vk::IndexType::UINT16,
        vk::IndexType::UINT32,
    ] {
        assert_eq!(check_index_type(index_type), Ok(()));
    }
    assert_eq!(
        check_index_type(vk::IndexType::UINT8_EXT),
        Err(AccelError::Invalid(
            "triangles index with none, 16 or 32 bits"
        ))
    );
}

#[test]
fn updates_keep_the_source_build_and_need_it_updatable() {
    let shapes = [Shape::Triangles(3)];
    let updatable = BuiltState {
        flags: Flags::ALLOW_UPDATE,
        shapes: shapes.to_vec(),
    };
    assert_eq!(
        check_update(Some(&updatable), Flags::ALLOW_UPDATE, &shapes),
        Ok(())
    );
    assert_eq!(
        check_update(None, Flags::ALLOW_UPDATE, &shapes),
        Err(AccelError::Invalid("an update needs a built source"))
    );
    let fixed = BuiltState {
        flags: Flags::empty(),
        shapes: shapes.to_vec(),
    };
    assert_eq!(
        check_update(Some(&fixed), Flags::empty(), &shapes),
        Err(AccelError::Invalid(
            "the source wasn't built with ALLOW_UPDATE"
        ))
    );
    assert_eq!(
        check_update(
            Some(&updatable),
            Flags::ALLOW_UPDATE,
            &[Shape::Triangles(4)]
        ),
        Err(AccelError::Invalid(
            "an update keeps the build's flags and counts"
        ))
    );
}

#[test]
fn compaction_needs_a_source_built_compactable() {
    let compactable = BuiltState {
        flags: Flags::ALLOW_COMPACTION,
        shapes: vec![Shape::Aabbs(1)],
    };
    assert_eq!(check_compaction(Some(&compactable)), Ok(()));
    assert_eq!(
        check_compaction(None),
        Err(AccelError::Invalid("compaction needs a built source"))
    );
    let fixed = BuiltState {
        flags: Flags::empty(),
        shapes: vec![Shape::Aabbs(1)],
    };
    assert_eq!(
        check_compaction(Some(&fixed)),
        Err(AccelError::Invalid(
            "the source wasn't built with ALLOW_COMPACTION"
        ))
    );
}

#[test]
fn scratch_is_aligned_and_large_enough() {
    assert_eq!(check_scratch(256, 512, 512, 128), Ok(()));
    assert_eq!(
        check_scratch(64, 512, 512, 128),
        Err(AccelError::Unaligned {
            what: "scratch address",
            value: 64,
            alignment: 128,
        })
    );
    assert_eq!(
        check_scratch(256, 100, 512, 128),
        Err(AccelError::TooSmall {
            what: "scratch",
            size: 100,
            needed: 512,
        })
    );
}

#[test]
fn input_addresses_align_to_what_they_hold() {
    assert_eq!(check_address("instances", 32, 16), Ok(()));
    assert_eq!(
        check_address("instances", 40, 16),
        Err(AccelError::Unaligned {
            what: "instances",
            value: 40,
            alignment: 16,
        })
    );
}

#[test]
#[expect(unsafe_code, reason = "reads a union the test wrote")]
fn instances_pack_their_fields() {
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let flags = vk::GeometryInstanceFlagsKHR::TRIANGLE_FACING_CULL_DISABLE;
    let packed = instance(identity, (7, 0xff), (2, flags), 0x1234).unwrap();
    assert_eq!(packed.instance_custom_index_and_mask.low_24(), 7);
    assert_eq!(packed.instance_custom_index_and_mask.high_8(), 0xff);
    assert_eq!(
        packed
            .instance_shader_binding_table_record_offset_and_flags
            .low_24(),
        2
    );
    assert_eq!(
        packed
            .instance_shader_binding_table_record_offset_and_flags
            .high_8(),
        flags.as_raw() as u8
    );
    // SAFETY: the union was written as a device handle.
    let reference = unsafe { packed.acceleration_structure_reference.device_handle };
    assert_eq!(reference, 0x1234);
    assert_eq!(packed.transform.matrix[5], 1.0);
}

#[test]
fn instances_lay_out_as_vulkan_reads_them() {
    let mut transform = [[0.0; 4]; 3];
    transform[0][3] = 2.0;
    let flags = vk::GeometryInstanceFlagsKHR::FORCE_OPAQUE;
    let packed = instance(transform, (5, 0x0f), (3, flags), 0x0102_0304_0506_0708).unwrap();
    let bytes = instance_bytes(&packed);
    assert_eq!(
        bytes.len(),
        size_of::<vk::AccelerationStructureInstanceKHR>()
    );
    assert_eq!(bytes[12..16], 2.0_f32.to_le_bytes());
    assert_eq!(bytes[48..52], (5_u32 | 0x0f << 24).to_le_bytes());
    let sbt = 3_u32 | (flags.as_raw() << 24);
    assert_eq!(bytes[52..56], sbt.to_le_bytes());
    assert_eq!(bytes[56..64], 0x0102_0304_0506_0708_u64.to_le_bytes());
}

#[test]
fn instance_fields_fit_their_bits() {
    let identity = [[0.0; 4]; 3];
    let none = vk::GeometryInstanceFlagsKHR::empty();
    assert_eq!(
        instance(identity, (1 << 24, 0xff), (0, none), 1).map(|_| ()),
        Err(AccelError::Limit {
            what: "instance custom index",
            value: 1 << 24,
            max: (1 << 24) - 1,
        })
    );
    assert_eq!(
        instance(identity, (0, 0xff), (1 << 24, none), 1).map(|_| ()),
        Err(AccelError::Limit {
            what: "instance shader binding table offset",
            value: 1 << 24,
            max: (1 << 24) - 1,
        })
    );
}

#[test]
fn vertices_align_to_their_components_or_packed_format() {
    let cases = [
        (vk::Format::R8G8B8A8_SNORM, 1, 1),
        (vk::Format::R5G6B5_UNORM_PACK16, 1, 2),
        (vk::Format::A2B10G10R10_UNORM_PACK32, 1, 4),
        (vk::Format::R16G16_SFLOAT, 2, 2),
        (vk::Format::R32G32B32_SFLOAT, 4, 4),
        (vk::Format::R64G64B64_SFLOAT, 8, 8),
        (vk::Format::B10G11R11_UFLOAT_PACK32, 1, 4),
    ];
    for (format, stride, address) in cases {
        let alignment = vertex_alignment(format);
        assert_eq!(
            (alignment.stride, alignment.address),
            (stride, address),
            "{format:?}"
        );
    }
}

#[test]
fn strides_fit_32_bits() {
    assert_eq!(check_stride("box stride", 24, 8), Ok(()));
    assert_eq!(
        check_stride("box stride", 1 << 32, 8),
        Err(AccelError::Limit {
            what: "box stride",
            value: 1 << 32,
            max: u64::from(u32::MAX),
        })
    );
}

#[test]
fn names_the_features_build_flags_need() {
    assert!(build_flag_features(Flags::PREFER_FAST_TRACE | Flags::ALLOW_UPDATE).is_empty());
    let features = build_flag_features(Flags::ALLOW_DATA_ACCESS);
    let names: Vec<_> = features.into_iter().map(Feature::name).collect();
    assert_eq!(names, ["rayTracingPositionFetch"]);
}

#[test]
fn geometry_flags_are_defined_ones() {
    use vk::GeometryFlagsKHR as F;
    let all = F::OPAQUE | F::NO_DUPLICATE_ANY_HIT_INVOCATION;
    assert_eq!(check_geometry_flags(F::empty()), Ok(()));
    assert_eq!(check_geometry_flags(all), Ok(()));
    assert_eq!(
        check_geometry_flags(all | F::from_raw(1 << 8)),
        Err(AccelError::Invalid("geometry flags are ones known here"))
    );
}
