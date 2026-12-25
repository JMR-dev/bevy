//! Tests of the rules at their edges: values just inside a limit, each row
//! of a table, and which of two broken rules is named.

use ash::vk;

use super::rules::{
    build_flag_features, check_address, check_build_flags, check_scratch, check_shapes,
    check_stride, check_update, instance, vertex_alignment, AccelError, AccelLimits, BuiltState,
    Level, Shape,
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
fn counts_at_the_limits_pass() {
    let limits = limits();
    assert_eq!(
        check_shapes(Level::Top, &[Shape::Instances(100)], &limits),
        Ok(())
    );
    // Four geometries of 250 boxes: both limits at once.
    assert_eq!(
        check_shapes(Level::Bottom, &[Shape::Aabbs(250); 4], &limits),
        Ok(())
    );
}

#[test]
fn a_bottom_level_may_be_empty_but_never_mixes_boxes_and_triangles() {
    let limits = limits();
    assert_eq!(check_shapes(Level::Bottom, &[], &limits), Ok(()));
    assert_eq!(
        check_shapes(
            Level::Bottom,
            &[Shape::Aabbs(1), Shape::Triangles(1)],
            &limits
        ),
        Err(AccelError::Invalid(
            "a bottom level's geometries are all one kind"
        ))
    );
}

#[test]
fn updates_keep_flags_kinds_and_the_number_of_geometries() {
    let shapes = [Shape::Triangles(3)];
    let built = BuiltState {
        flags: Flags::ALLOW_UPDATE | Flags::PREFER_FAST_TRACE,
        shapes: shapes.to_vec(),
    };
    let changed = Err(AccelError::Invalid(
        "an update keeps the build's flags and counts",
    ));
    assert_eq!(check_update(Some(&built), built.flags, &shapes), Ok(()));
    assert_eq!(
        check_update(Some(&built), Flags::ALLOW_UPDATE, &shapes),
        changed
    );
    assert_eq!(
        check_update(Some(&built), built.flags, &[Shape::Aabbs(3)]),
        changed
    );
    assert_eq!(check_update(Some(&built), built.flags, &[]), changed);
    let twice = [Shape::Triangles(3); 2];
    assert_eq!(check_update(Some(&built), built.flags, &twice), changed);
}

#[test]
fn an_update_names_a_fixed_source_before_what_it_changes() {
    let fixed = BuiltState {
        flags: Flags::PREFER_FAST_TRACE,
        shapes: vec![Shape::Triangles(3)],
    };
    assert_eq!(
        check_update(Some(&fixed), Flags::ALLOW_UPDATE, &[]),
        Err(AccelError::Invalid(
            "the source wasn't built with ALLOW_UPDATE"
        ))
    );
}

#[test]
fn an_alignment_of_zero_constrains_nothing() {
    assert_eq!(check_address("scratch address", 5, 0), Ok(()));
    assert_eq!(check_scratch(5, 8, 8, 0), Ok(()));
}

#[test]
fn scratch_names_its_alignment_before_its_size() {
    assert_eq!(
        check_scratch(64, 100, 512, 128),
        Err(AccelError::Unaligned {
            what: "scratch address",
            value: 64,
            alignment: 128,
        })
    );
}

#[test]
fn strides_are_multiples_of_their_alignment_up_to_32_bits() {
    let largest = u64::from(u32::MAX);
    assert_eq!(check_stride("vertex stride", largest, 1), Ok(()));
    assert_eq!(
        check_stride("vertex stride", 13, 4),
        Err(AccelError::Unaligned {
            what: "vertex stride",
            value: 13,
            alignment: 4,
        })
    );
    // Too large and not a multiple: the alignment is named.
    assert_eq!(
        check_stride("box stride", (1 << 32) + 1, 8),
        Err(AccelError::Unaligned {
            what: "box stride",
            value: (1 << 32) + 1,
            alignment: 8,
        })
    );
}

#[test]
fn vertex_alignment_runs_end_where_vulkan_numbers_them() {
    use vk::Format as F;
    let (bytes, packed_16, packed_32) = ((1, 1), (1, 2), (1, 4));
    let cases = [
        (F::UNDEFINED, bytes),
        (F::R4G4_UNORM_PACK8, bytes),
        (F::R4G4B4A4_UNORM_PACK16, packed_16),
        (F::A1R5G5B5_UNORM_PACK16, packed_16),
        (F::R8_UNORM, bytes),
        (F::B8G8R8A8_SRGB, bytes),
        (F::A8B8G8R8_UNORM_PACK32, packed_32),
        (F::A2B10G10R10_SINT_PACK32, packed_32),
        (F::R16_UNORM, (2, 2)),
        (F::R16G16B16A16_SFLOAT, (2, 2)),
        (F::R32_UINT, (4, 4)),
        (F::R32G32B32A32_SFLOAT, (4, 4)),
        (F::R64_UINT, (8, 8)),
        (F::R64G64B64A64_SFLOAT, (8, 8)),
        (F::B10G11R11_UFLOAT_PACK32, packed_32),
        (F::E5B9G9R9_UFLOAT_PACK32, packed_32),
        (F::D16_UNORM, bytes),
    ];
    for (format, expected) in cases {
        let alignment = vertex_alignment(format);
        assert_eq!(
            (alignment.stride, alignment.address),
            expected,
            "{format:?}"
        );
    }
}

#[test]
fn build_flags_are_known_ones_that_agree() {
    let known = [
        Flags::ALLOW_UPDATE,
        Flags::ALLOW_COMPACTION,
        Flags::PREFER_FAST_TRACE,
        Flags::PREFER_FAST_BUILD,
        Flags::LOW_MEMORY,
        Flags::ALLOW_DATA_ACCESS,
        Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT,
        Flags::ALLOW_DISABLE_OPACITY_MICROMAPS_EXT,
        Flags::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT,
    ];
    assert_eq!(check_build_flags(Flags::empty()), Ok(()));
    for flag in known {
        assert_eq!(check_build_flags(flag), Ok(()), "{flag:?}");
    }
    let unknown = Err(AccelError::Invalid("build flags are ones known here"));
    assert_eq!(check_build_flags(Flags::MOTION_NV), unknown);
    assert_eq!(check_build_flags(Flags::from_raw(1 << 31)), unknown);
    let contradict = Err(AccelError::Invalid(
        "build flags don't contradict each other",
    ));
    let speeds = Flags::PREFER_FAST_TRACE | Flags::PREFER_FAST_BUILD;
    let micromap_updates =
        Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT | Flags::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT;
    assert_eq!(check_build_flags(speeds), contradict);
    assert_eq!(check_build_flags(micromap_updates), contradict);
    // An unknown flag is named before a contradiction.
    assert_eq!(check_build_flags(speeds | Flags::MOTION_NV), unknown);
    let one_of_each_pair = Flags::PREFER_FAST_TRACE | Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT;
    let all_that_agree = known
        .into_iter()
        .filter(|flag| !speeds.contains(*flag) && !micromap_updates.contains(*flag))
        .fold(one_of_each_pair, |all, flag| all | flag);
    assert_eq!(check_build_flags(all_that_agree), Ok(()));
}

#[test]
fn micromap_build_flags_need_the_micromap_feature() {
    let names = |flags| -> Vec<_> {
        build_flag_features(flags)
            .into_iter()
            .map(Feature::name)
            .collect()
    };
    for flag in [
        Flags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT,
        Flags::ALLOW_DISABLE_OPACITY_MICROMAPS_EXT,
        Flags::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT,
    ] {
        assert_eq!(names(flag), ["micromap"], "{flag:?}");
    }
    let both = Flags::ALLOW_DISABLE_OPACITY_MICROMAPS_EXT | Flags::ALLOW_DATA_ACCESS;
    assert_eq!(names(both), ["rayTracingPositionFetch", "micromap"]);
}

#[test]
fn instances_hold_the_largest_values_of_their_fields() {
    let largest = (1 << 24) - 1;
    // Every flag Vulkan defines, which are bits 0 to 5.
    let every_flag = 0x3f;
    let flags = vk::GeometryInstanceFlagsKHR::from_raw(u32::from(every_flag));
    let packed = instance([[0.0; 4]; 3], (largest, 0xff), (largest, flags), u64::MAX).unwrap();
    let index_and_mask = packed.instance_custom_index_and_mask;
    let offset_and_flags = packed.instance_shader_binding_table_record_offset_and_flags;
    assert_eq!(
        (index_and_mask.low_24(), index_and_mask.high_8()),
        (largest, 0xff)
    );
    assert_eq!(
        (offset_and_flags.low_24(), offset_and_flags.high_8()),
        (largest, every_flag)
    );
}

#[test]
fn instance_flags_fit_8_bits() {
    let flags = vk::GeometryInstanceFlagsKHR::from_raw(1 << 8);
    assert_eq!(
        instance([[0.0; 4]; 3], (0, 0xff), (0, flags), 1).map(|_| ()),
        Err(AccelError::Invalid("instance flags fit in 8 bits"))
    );
}
