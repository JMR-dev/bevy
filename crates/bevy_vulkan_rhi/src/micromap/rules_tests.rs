use ash::vk;

use super::rules::{
    attached_usage_counts, check_triangles, data_bytes, index_bytes, triangle_bytes, usage_counts,
    MicromapError, MicromapLimits, MicromapTriangle, OpacityFormat, OpacityIndex,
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
