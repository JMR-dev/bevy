use ash::vk;

use super::rules::{
    blocks_in, check_block, check_features, check_memory, check_metadata, check_range, image_kind,
    mip_extent, SparseError, SparseFeatures, SparseKind, SparseUse,
};

const PAGE: u64 = 65_536;

#[test]
fn image_shapes_map_onto_sparse_kinds() {
    let four = vk::SampleCountFlags::TYPE_4;
    assert_eq!(
        image_kind(vk::ImageType::TYPE_2D, four, true),
        Ok(SparseKind::Image2D(four))
    );
    assert_eq!(
        image_kind(vk::ImageType::TYPE_3D, vk::SampleCountFlags::TYPE_1, true),
        Ok(SparseKind::Image3D)
    );
    let single = vk::SampleCountFlags::TYPE_1;
    assert_eq!(
        image_kind(vk::ImageType::TYPE_1D, single, false),
        Ok(SparseKind::Image2D(single))
    );
    assert_eq!(
        image_kind(vk::ImageType::TYPE_1D, single, true),
        Err(SparseError::Invalid("a 1D image can't be sparse resident"))
    );
}

fn all_features() -> SparseFeatures {
    SparseFeatures {
        binding: true,
        residency_buffer: true,
        residency_image_2d: true,
        residency_image_3d: true,
        residency_aliased: true,
        residency_samples: vk::SampleCountFlags::TYPE_2 | vk::SampleCountFlags::TYPE_4,
    }
}

fn extent(width: u32, height: u32, depth: u32) -> vk::Extent3D {
    vk::Extent3D {
        width,
        height,
        depth,
    }
}

fn offset(x: i32, y: i32, z: i32) -> vk::Offset3D {
    vk::Offset3D { x, y, z }
}

#[test]
fn binding_needs_the_sparse_binding_feature() {
    let features = SparseFeatures {
        binding: false,
        ..all_features()
    };
    let bound = SparseUse::default();
    assert_eq!(
        check_features(SparseKind::Buffer, bound, &features),
        Err(SparseError::FeatureNotEnabled("sparseBinding"))
    );
    assert_eq!(
        check_features(SparseKind::Buffer, bound, &all_features()),
        Ok(())
    );
}

#[test]
fn residency_needs_the_feature_for_its_kind() {
    let resident = SparseUse {
        residency: true,
        aliased: false,
    };
    let cases = [
        (SparseKind::Buffer, "sparseResidencyBuffer"),
        (
            SparseKind::Image2D(vk::SampleCountFlags::TYPE_1),
            "sparseResidencyImage2D",
        ),
        (SparseKind::Image3D, "sparseResidencyImage3D"),
    ];
    for (kind, name) in cases {
        let features = SparseFeatures {
            residency_buffer: false,
            residency_image_2d: false,
            residency_image_3d: false,
            ..all_features()
        };
        assert_eq!(
            check_features(kind, resident, &features),
            Err(SparseError::FeatureNotEnabled(name))
        );
        assert_eq!(check_features(kind, resident, &all_features()), Ok(()));
    }
}

#[test]
fn multisampled_residency_needs_its_sample_count() {
    let resident = SparseUse {
        residency: true,
        aliased: false,
    };
    let four = SparseKind::Image2D(vk::SampleCountFlags::TYPE_4);
    let eight = SparseKind::Image2D(vk::SampleCountFlags::TYPE_8);
    assert_eq!(check_features(four, resident, &all_features()), Ok(()));
    assert_eq!(
        check_features(eight, resident, &all_features()),
        Err(SparseError::FeatureNotEnabled("sparseResidency8Samples"))
    );
}

#[test]
fn aliasing_needs_its_feature_with_or_without_residency() {
    let features = SparseFeatures {
        residency_aliased: false,
        ..all_features()
    };
    for residency in [false, true] {
        let aliased = SparseUse {
            residency,
            aliased: true,
        };
        assert_eq!(
            check_features(SparseKind::Buffer, aliased, &all_features()),
            Ok(())
        );
        assert_eq!(
            check_features(SparseKind::Buffer, aliased, &features),
            Err(SparseError::FeatureNotEnabled("sparseResidencyAliased"))
        );
    }
}

#[test]
fn ranges_are_whole_pages_within_the_resource() {
    let size = PAGE * 4;
    assert_eq!(check_range(size, PAGE, PAGE, PAGE * 2), Ok(()));
    assert_eq!(
        check_range(size, PAGE, 4, PAGE),
        Err(SparseError::Unaligned {
            what: "a bind's offset",
            value: 4,
            alignment: PAGE,
        })
    );
    assert_eq!(
        check_range(size, PAGE, 0, 4),
        Err(SparseError::Unaligned {
            what: "a bind's size",
            value: 4,
            alignment: PAGE,
        })
    );
    assert_eq!(
        check_range(size, PAGE, PAGE * 3, PAGE * 2),
        Err(SparseError::OutOfRange {
            what: "a bind",
            end: PAGE * 5,
            size,
        })
    );
    assert_eq!(
        check_range(size, PAGE, 0, 0),
        Err(SparseError::Invalid("a bind covers no bytes"))
    );
}

/// An aspect whose mip tail is two pages, from page 4 on and again every
/// 8 pages.
fn aspect(
    aspect_mask: vk::ImageAspectFlags,
    flags: vk::SparseImageFormatFlags,
) -> vk::SparseImageMemoryRequirements {
    vk::SparseImageMemoryRequirements {
        format_properties: vk::SparseImageFormatProperties {
            aspect_mask,
            image_granularity: extent(128, 128, 1),
            flags,
        },
        image_mip_tail_first_lod: 0,
        image_mip_tail_size: PAGE * 2,
        image_mip_tail_offset: PAGE * 4,
        image_mip_tail_stride: PAGE * 8,
    }
}

#[test]
fn metadata_binds_span_layers_without_a_gap() {
    use vk::{ImageAspectFlags as A, SparseImageFormatFlags as F};
    // Two pages for each of two layers, from page 4 on.
    let adjoining = [vk::SparseImageMemoryRequirements {
        image_mip_tail_stride: PAGE * 2,
        ..aspect(A::METADATA, F::empty())
    }];
    for (offset, size, fits) in [(4, 4, true), (5, 2, true), (7, 1, true), (4, 5, false)] {
        let checked = check_metadata(&adjoining, 2, (offset * PAGE, size * PAGE));
        assert_eq!(checked.is_ok(), fits, "{size} pages from {offset}");
    }
}

#[test]
fn metadata_binds_stay_in_one_layers_metadata() {
    use vk::{ImageAspectFlags as A, SparseImageFormatFlags as F};
    let color = aspect(A::COLOR, F::empty());
    let layered = [color, aspect(A::METADATA, F::empty())];
    let single = [color, aspect(A::METADATA, F::SINGLE_MIPTAIL)];
    let outside = Err(SparseError::Invalid(
        "a metadata bind lies in the image's metadata",
    ));
    let missing = Err(SparseError::Invalid("the image has no metadata to bind"));
    let cases = [
        (&layered[..], 4, 2, Ok(())),
        (&layered, 5, 1, Ok(())),
        (&layered, 12, 2, Ok(())),
        (&layered, 3, 1, outside),
        (&layered, 5, 2, outside),
        (&layered, 4, 10, outside),
        (&layered, 20, 1, outside),
        (&single, 4, 2, Ok(())),
        (&single, 12, 2, outside),
        (&layered[..1], 4, 2, missing),
        (&[], 0, 1, missing),
    ];
    for (aspects, offset, size, expected) in cases {
        let bytes = (offset * PAGE, size * PAGE);
        let checked = check_metadata(aspects, 2, bytes);
        assert_eq!(checked, expected, "{size} pages at {offset}");
    }
    assert_eq!(check_metadata(&layered, 2, (u64::MAX, PAGE)), outside);
}

#[test]
fn a_range_may_end_on_a_partial_last_page() {
    let size = PAGE * 2 + 100;
    assert_eq!(check_range(size, PAGE, PAGE * 2, 100), Ok(()));
    assert_eq!(check_range(size, PAGE, PAGE, PAGE + 100), Ok(()));
}

#[test]
fn memory_ranges_are_aligned_and_inside_their_block() {
    assert_eq!(check_memory(PAGE * 2, PAGE, PAGE, PAGE), Ok(()));
    assert_eq!(
        check_memory(PAGE * 2, PAGE, 8, PAGE),
        Err(SparseError::Unaligned {
            what: "a bind's memory offset",
            value: 8,
            alignment: PAGE,
        })
    );
    assert_eq!(
        check_memory(PAGE * 2, PAGE, PAGE, PAGE * 2),
        Err(SparseError::OutOfRange {
            what: "a bind's memory",
            end: PAGE * 3,
            size: PAGE * 2,
        })
    );
}

#[test]
fn mip_extents_halve_down_to_one() {
    let base = extent(256, 64, 1);
    assert_eq!(mip_extent(base, 0), base);
    assert_eq!(mip_extent(base, 2), extent(64, 16, 1));
    assert_eq!(mip_extent(base, 8), extent(1, 1, 1));
}

#[test]
fn blocks_are_counted_rounding_up_each_axis() {
    let granularity = extent(128, 128, 1);
    assert_eq!(blocks_in(extent(256, 128, 1), granularity), 2);
    assert_eq!(blocks_in(extent(200, 130, 1), granularity), 4);
}

#[test]
fn image_blocks_start_on_the_granularity_and_end_on_it_or_the_edge() {
    let granularity = extent(128, 128, 1);
    let mip = extent(300, 128, 1);
    assert_eq!(
        check_block(granularity, mip, offset(128, 0, 0), extent(128, 128, 1)),
        Ok(())
    );
    assert_eq!(
        check_block(granularity, mip, offset(256, 0, 0), extent(44, 128, 1)),
        Ok(())
    );
    assert_eq!(
        check_block(granularity, mip, offset(64, 0, 0), extent(128, 128, 1)),
        Err(SparseError::Invalid(
            "an image bind's offset isn't on a block"
        ))
    );
    assert_eq!(
        check_block(granularity, mip, offset(0, 0, 0), extent(100, 128, 1)),
        Err(SparseError::Invalid(
            "an image bind's extent isn't whole blocks"
        ))
    );
    assert_eq!(
        check_block(granularity, mip, offset(256, 0, 0), extent(128, 128, 1)),
        Err(SparseError::Invalid(
            "an image bind reaches past its mip level"
        ))
    );
    assert_eq!(
        check_block(granularity, mip, offset(-128, 0, 0), extent(128, 128, 1)),
        Err(SparseError::Invalid(
            "an image bind's offset isn't on a block"
        ))
    );
}
