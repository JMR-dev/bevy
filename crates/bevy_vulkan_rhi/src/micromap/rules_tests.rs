use ash::vk;

use super::rules::{
    attached_usage_counts, check_build_flags, check_triangles, check_unindexed, check_usage_levels,
    data_bytes, index_bytes, triangle_bytes, usage_counts, MicromapError, MicromapLimits,
    MicromapTriangle, OpacityFormat, OpacityIndex,
};

const LIMITS: MicromapLimits = MicromapLimits {
    max_two_state_level: 12,
    max_four_state_level: 12,
};

fn triangle(data_offset: u32, subdivision_level: u16, format: OpacityFormat) -> MicromapTriangle {
    MicromapTriangle {
        data_offset,
        subdivision_level,
        format,
    }
}

/// A usage as (count, level, raw format), since ash's form can't be
/// compared.
fn usage(count: u32, level: u32, format: OpacityFormat) -> (u32, u32, u32) {
    (count, level, format.raw().as_raw() as u32)
}

fn usages(counts: &[vk::MicromapUsageEXT]) -> Vec<(u32, u32, u32)> {
    counts
        .iter()
        .map(|usage| (usage.count, usage.subdivision_level, usage.format))
        .collect()
}

#[test]
fn data_takes_a_bit_or_two_per_micro_triangle_rounded_up_to_bytes() {
    assert_eq!(data_bytes(OpacityFormat::TwoState, 0), 1);
    assert_eq!(data_bytes(OpacityFormat::TwoState, 2), 2);
    assert_eq!(data_bytes(OpacityFormat::FourState, 1), 1);
    assert_eq!(data_bytes(OpacityFormat::FourState, 3), 16);
}

#[test]
fn packs_triangles_as_vulkan_lays_them_out() {
    let bytes = triangle_bytes(&[
        triangle(0x0102_0304, 3, OpacityFormat::TwoState),
        triangle(9, 1, OpacityFormat::FourState),
    ]);
    assert_eq!(bytes, [4, 3, 2, 1, 3, 0, 1, 0, 9, 0, 0, 0, 1, 0, 2, 0]);
}

#[test]
fn packs_indices_with_the_special_values_negative() {
    let indices = [
        OpacityIndex::Triangle(2),
        OpacityIndex::FullyTransparent,
        OpacityIndex::FullyOpaque,
        OpacityIndex::UnknownTransparent,
        OpacityIndex::UnknownOpaque,
    ];
    let words: Vec<i32> = index_bytes(&indices)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| i32::from_le_bytes(*word))
        .collect();
    assert_eq!(words, [2, -1, -2, -3, -4]);
    assert!(index_bytes(&[OpacityIndex::Triangle(1 << 31)]).is_err());
}

#[test]
fn counts_triangles_by_format_and_level() {
    let triangles = [
        triangle(0, 1, OpacityFormat::TwoState),
        triangle(1, 0, OpacityFormat::FourState),
        triangle(2, 1, OpacityFormat::TwoState),
    ];
    assert_eq!(
        usages(&usage_counts(&triangles)),
        [
            usage(2, 1, OpacityFormat::TwoState),
            usage(1, 0, OpacityFormat::FourState)
        ]
    );
}

#[test]
fn counts_the_triangles_a_structure_attaches_skipping_special_indices() {
    let triangles = [
        triangle(0, 0, OpacityFormat::TwoState),
        triangle(1, 2, OpacityFormat::FourState),
    ];
    let indices = [
        OpacityIndex::Triangle(1),
        OpacityIndex::FullyOpaque,
        OpacityIndex::Triangle(1),
        OpacityIndex::Triangle(0),
    ];
    assert_eq!(
        usages(&attached_usage_counts(&indices, &triangles).unwrap()),
        [
            usage(1, 0, OpacityFormat::TwoState),
            usage(2, 2, OpacityFormat::FourState)
        ]
    );
    assert!(matches!(
        attached_usage_counts(&[OpacityIndex::Triangle(2)], &triangles),
        Err(MicromapError::Invalid(_))
    ));
}

#[test]
fn triangles_stay_within_their_data_and_the_device_levels() {
    let triangles = [
        triangle(0, 0, OpacityFormat::TwoState),
        triangle(1, 1, OpacityFormat::FourState),
    ];
    assert_eq!(check_triangles(&triangles, 2, LIMITS), Ok(()));
    assert!(matches!(
        check_triangles(&triangles, 1, LIMITS),
        Err(MicromapError::Invalid(_))
    ));
    assert!(matches!(
        check_triangles(&[], 1, LIMITS),
        Err(MicromapError::Invalid(_))
    ));
    let low = MicromapLimits {
        max_four_state_level: 0,
        ..LIMITS
    };
    assert_eq!(
        check_triangles(&triangles, 2, low),
        Err(MicromapError::Limit {
            what: "a four-state triangle's subdivision level",
            value: 1,
            max: 0,
        })
    );
}

#[test]
fn attached_counts_name_a_format_within_the_device_levels() {
    let limits = MicromapLimits {
        max_two_state_level: 3,
        max_four_state_level: 2,
    };
    let check = |format, subdivision_level| {
        let fine = usage_counts(&[triangle(0, 0, OpacityFormat::TwoState)])[0];
        let count = vk::MicromapUsageEXT {
            count: 1,
            subdivision_level,
            format,
        };
        check_usage_levels(&[fine, count], limits)
    };
    let past = |what, value, max| Err(MicromapError::Limit { what, value, max });
    let unknown = Err(MicromapError::Invalid(
        "an attachment counts two-state or four-state triangles",
    ));
    assert_eq!(check(1, 3), Ok(()));
    assert_eq!(check(2, 2), Ok(()));
    let two_state = "a two-state triangle's subdivision level";
    assert_eq!(check(1, 4), past(two_state, 4, 3));
    let four_state = "a four-state triangle's subdivision level";
    assert_eq!(check(2, 3), past(four_state, 3, 2));
    assert_eq!(check(0, 0), unknown);
    assert_eq!(check(3, 0), unknown);
}

#[test]
fn unindexed_attachments_stay_in_the_micromap() {
    let past = Err(MicromapError::Invalid(
        "without indices, an attachment's triangles are the micromap's",
    ));
    assert_eq!(check_unindexed(0, 4, 4), Ok(()));
    assert_eq!(check_unindexed(3, 1, 4), Ok(()));
    assert_eq!(check_unindexed(0, 5, 4), past);
    assert_eq!(check_unindexed(4, 1, 4), past);
    // No triangles use none of the micromap's.
    assert_eq!(check_unindexed(9, 0, 4), Ok(()));
    assert_eq!(check_unindexed(u32::MAX, u32::MAX, 4), past);
}

#[test]
fn data_never_shrinks_as_levels_grow() {
    for format in [OpacityFormat::TwoState, OpacityFormat::FourState] {
        assert_eq!(data_bytes(format, 32), u64::MAX, "{format:?}");
        assert_eq!(data_bytes(format, u16::MAX), u64::MAX, "{format:?}");
    }
    assert_eq!(data_bytes(OpacityFormat::FourState, 31), 1 << 60);
    let limits = MicromapLimits {
        max_two_state_level: 40,
        max_four_state_level: 40,
    };
    let deep = [triangle(1, 32, OpacityFormat::TwoState)];
    assert_eq!(
        check_triangles(&deep, 1024, limits),
        Err(MicromapError::Invalid(
            "a triangle's data runs past the data"
        ))
    );
}

#[test]
fn build_flags_are_defined_ones() {
    use vk::BuildMicromapFlagsEXT as F;
    let all = F::PREFER_FAST_TRACE | F::PREFER_FAST_BUILD | F::ALLOW_COMPACTION;
    assert_eq!(check_build_flags(F::empty()), Ok(()));
    assert_eq!(check_build_flags(all), Ok(()));
    assert_eq!(
        check_build_flags(all | F::from_raw(1 << 31)),
        Err(MicromapError::Invalid(
            "micromap build flags are ones known here"
        ))
    );
}

#[test]
fn each_refusal_says_what_is_wrong() {
    let invalid = |why| Err(MicromapError::Invalid(why));
    let triangles = [
        triangle(0, 0, OpacityFormat::TwoState),
        triangle(1, 1, OpacityFormat::FourState),
    ];
    assert_eq!(
        index_bytes(&[OpacityIndex::Triangle(1 << 31)]).map(|_| ()),
        invalid("a micromap index is past i32")
    );
    assert_eq!(
        attached_usage_counts(&[OpacityIndex::Triangle(2)], &triangles).map(|_| ()),
        invalid("an index is past the micromap's triangles")
    );
    assert_eq!(
        check_triangles(&[], 1, LIMITS),
        invalid("a micromap has triangles")
    );
    assert_eq!(
        check_triangles(&triangles, 1, LIMITS),
        invalid("a triangle's data runs past the data")
    );
}

#[test]
fn the_largest_index_and_the_last_triangle_are_fine() {
    let last = OpacityIndex::Triangle(i32::MAX as u32);
    assert_eq!(index_bytes(&[last]).unwrap(), i32::MAX.to_le_bytes());
    let triangles = [triangle(0, 0, OpacityFormat::TwoState); 2];
    let counts = attached_usage_counts(&[OpacityIndex::Triangle(1)], &triangles).unwrap();
    assert_eq!(usages(&counts), [usage(1, 0, OpacityFormat::TwoState)]);
}

#[test]
fn a_triangle_past_the_devices_level_is_named_before_its_data() {
    let limits = MicromapLimits {
        max_two_state_level: 2,
        max_four_state_level: 12,
    };
    let at_the_limit = [triangle(0, 2, OpacityFormat::TwoState)];
    assert_eq!(check_triangles(&at_the_limit, 2, limits), Ok(()));
    let deep = [triangle(0, 3, OpacityFormat::TwoState)];
    assert_eq!(
        check_triangles(&deep, 0, limits),
        Err(MicromapError::Limit {
            what: "a two-state triangle's subdivision level",
            value: 3,
            max: 2,
        })
    );
}
