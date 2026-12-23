use super::sbt::{SbtGroups, SbtLayout, SbtLimits, SbtRegion, SbtRegionKind};
use super::RayTracingError;

/// NVIDIA's limits.
const NVIDIA: SbtLimits = SbtLimits {
    handle_size: 32,
    handle_alignment: 32,
    base_alignment: 64,
    max_stride: 4096,
};
/// lavapipe's limits.
const LAVAPIPE: SbtLimits = SbtLimits {
    handle_size: 32,
    handle_alignment: 16,
    base_alignment: 32,
    max_stride: 16384,
};

fn groups<'a>(miss: &'a [u32], hit: &'a [u32], callable: &'a [u32]) -> SbtGroups<'a> {
    SbtGroups {
        raygen: 0,
        miss,
        hit,
        callable,
    }
}

#[test]
fn regions_start_on_the_base_alignment() {
    let layout = SbtLayout::new(&NVIDIA, &groups(&[1, 2], &[3], &[]), 0).unwrap();
    assert_eq!(
        layout.raygen,
        SbtRegion {
            offset: 0,
            stride: 32,
            size: 32
        }
    );
    assert_eq!(
        layout.miss,
        SbtRegion {
            offset: 64,
            stride: 32,
            size: 64
        }
    );
    assert_eq!(
        layout.hit,
        SbtRegion {
            offset: 128,
            stride: 32,
            size: 32
        }
    );
    assert_eq!(layout.callable, SbtRegion::EMPTY);
    assert_eq!(layout.size, 160);
}

#[test]
fn records_with_data_round_up_to_the_handle_alignment() {
    let nvidia = SbtLayout::new(&NVIDIA, &groups(&[1], &[], &[]), 4).unwrap();
    assert_eq!(nvidia.miss.stride, 64);
    let lavapipe = SbtLayout::new(&LAVAPIPE, &groups(&[1], &[], &[]), 4).unwrap();
    assert_eq!(lavapipe.miss.stride, 48);
    assert_eq!(lavapipe.miss.offset, 64);
}

#[test]
fn the_raygen_region_is_one_record() {
    let layout = SbtLayout::new(&LAVAPIPE, &groups(&[], &[], &[]), 16).unwrap();
    assert_eq!(layout.raygen.size, layout.raygen.stride);
    assert_eq!(layout.size, layout.raygen.size);
}

#[test]
fn a_stride_past_the_limit_is_refused() {
    assert!(matches!(
        SbtLayout::new(&NVIDIA, &groups(&[1], &[], &[]), 4096),
        Err(RayTracingError::Limit { .. })
    ));
}

#[test]
fn handles_are_placed_by_group() {
    let limits = SbtLimits {
        handle_size: 4,
        handle_alignment: 4,
        base_alignment: 8,
        max_stride: 64,
    };
    let layout = SbtLayout::new(&limits, &groups(&[2], &[1], &[]), 0).unwrap();
    // Three groups' handles, in pipeline order: 0, 1 and 2.
    let handles = [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2];
    let table = layout.fill(&groups(&[2], &[1], &[]), &handles).unwrap();
    assert_eq!(
        table,
        [0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 2, 2, 0, 0, 0, 0, 1, 1, 1, 1]
    );
}

#[test]
fn a_group_past_the_handles_is_refused() {
    let layout = SbtLayout::new(&LAVAPIPE, &groups(&[5], &[], &[]), 0).unwrap();
    assert!(matches!(
        layout.fill(&groups(&[5], &[], &[]), &[0; 64]),
        Err(RayTracingError::Invalid(_))
    ));
}

#[test]
fn regions_resolve_against_an_aligned_address() {
    let layout = SbtLayout::new(&NVIDIA, &groups(&[1], &[], &[]), 0).unwrap();
    let regions = layout.regions(0x1_0000, &NVIDIA).unwrap();
    assert_eq!(regions[0].device_address, 0x1_0000);
    assert_eq!(regions[1].device_address, 0x1_0040);
    assert_eq!(regions[2].device_address, 0);
    assert_eq!(regions[3].size, 0);
    assert!(matches!(
        layout.regions(0x1_0020, &NVIDIA),
        Err(RayTracingError::Unaligned { .. })
    ));
}

#[test]
fn record_data_follows_its_handle() {
    let layout = SbtLayout::new(&NVIDIA, &groups(&[1, 2], &[], &[]), 4).unwrap();
    assert_eq!(layout.data_offset(SbtRegionKind::Raygen, 0, 4), Ok(32));
    assert_eq!(
        layout.data_offset(SbtRegionKind::Miss, 1, 4),
        Ok(64 + 64 + 32)
    );
}

#[test]
fn record_data_stays_in_its_record() {
    let layout = SbtLayout::new(&NVIDIA, &groups(&[1], &[], &[]), 4).unwrap();
    // NVIDIA rounds a 36-byte record up to 64, leaving 32 bytes of data.
    assert!(layout.data_offset(SbtRegionKind::Miss, 0, 32).is_ok());
    assert!(matches!(
        layout.data_offset(SbtRegionKind::Miss, 0, 33),
        Err(RayTracingError::Invalid(_))
    ));
    assert!(matches!(
        layout.data_offset(SbtRegionKind::Miss, 1, 4),
        Err(RayTracingError::Invalid(_))
    ));
    assert!(matches!(
        layout.data_offset(SbtRegionKind::Hit, 0, 4),
        Err(RayTracingError::Invalid(_))
    ));
}

#[test]
fn records_in_a_region_are_a_stride_apart() {
    let limits = SbtLimits {
        handle_size: 4,
        handle_alignment: 8,
        base_alignment: 32,
        max_stride: 64,
    };
    let groups = groups(&[3, 1, 2], &[], &[]);
    // Five bytes of data after each handle round the stride up to 16.
    let layout = SbtLayout::new(&limits, &groups, 5).unwrap();
    assert_eq!((layout.miss.offset, layout.miss.stride), (32, 16));
    let handles = [9, 9, 9, 9, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
    let table = layout.fill(&groups, &handles).unwrap();
    let mut expected = [0_u8; 80];
    for (start, group) in [(0, 9), (32, 3), (48, 1), (64, 2)] {
        expected[start..start + 4].fill(group);
    }
    assert_eq!(table, expected);
}
