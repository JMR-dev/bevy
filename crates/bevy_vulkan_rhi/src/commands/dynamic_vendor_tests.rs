//! Unit tests for the checks the vendor dynamic state and local read
//! setters make before recording.

use ash::vk;

use super::dynamic_locations::{
    check_indices, check_input_indices, check_sample_locations, InputAttachmentIndices,
    SampleLocations,
};
use super::dynamic_vendor::{check_version_2, slot_range};
use super::CommandError;

const CENTER: vk::SampleLocationEXT = vk::SampleLocationEXT { x: 0.5, y: 0.5 };

fn grid(width: u32, height: u32) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

#[test]
fn slots_are_counted_from_first_up_to_the_maximum() {
    assert!(matches!(slot_range(1, 2, "max", 3), Ok(2)));
    for (first, len) in [(0, 0), (2, 2), (u32::MAX, 1)] {
        assert!(matches!(
            slot_range(first, len, "max", 3),
            Err(CommandError::OverLimit { what: "max", .. })
        ));
    }
}

#[test]
fn commands_version_2_added_are_refused_below_it() {
    assert!(matches!(
        check_version_2(1, "version 2 of an extension"),
        Err(CommandError::NeedsExtension("version 2 of an extension"))
    ));
    assert!(check_version_2(2, "version 2 of an extension").is_ok());
    assert!(check_version_2(3, "version 2 of an extension").is_ok());
}

#[test]
fn sample_locations_fill_a_grid_that_divides_the_largest() {
    let four = [CENTER; 4];
    let locations = SampleLocations {
        per_pixel: vk::SampleCountFlags::TYPE_1,
        grid: grid(2, 2),
        locations: &four,
    };
    assert!(check_sample_locations(&locations, grid(4, 4)).is_ok());
    assert!(matches!(
        check_sample_locations(&locations, grid(3, 3)),
        Err(CommandError::Invalid(_))
    ));
    let short = SampleLocations {
        locations: &four[..3],
        ..locations
    };
    assert!(matches!(
        check_sample_locations(&short, grid(4, 4)),
        Err(CommandError::Invalid(_))
    ));
    let empty_grid = SampleLocations {
        grid: grid(0, 2),
        ..locations
    };
    assert!(check_sample_locations(&empty_grid, grid(4, 4)).is_err());
    let two_counts = SampleLocations {
        per_pixel: vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_2,
        ..locations
    };
    assert!(matches!(
        check_sample_locations(&two_counts, grid(4, 4)),
        Err(CommandError::SampleCount(_))
    ));
}

#[test]
fn depth_and_stencil_share_an_input_index_but_colors_dont() {
    let mapping = |colors, depth, stencil| InputAttachmentIndices {
        colors,
        depth,
        stencil,
    };
    let unused = Some(vk::ATTACHMENT_UNUSED);
    for allowed in [
        mapping(&[0], Some(1), Some(1)),
        mapping(&[0], Some(1), Some(2)),
        mapping(&[0], None, unused),
        mapping(&[], Some(0), Some(0)),
    ] {
        let checked = check_input_indices(&allowed, 4);
        assert!(checked.is_ok(), "{allowed:?}: {checked:?}");
    }
    for repeated in [
        mapping(&[0, 0], None, None),
        mapping(&[0, 1], Some(1), None),
        mapping(&[0, 1], None, Some(1)),
    ] {
        let checked = check_input_indices(&repeated, 4);
        assert!(
            matches!(
                checked,
                Err(CommandError::Invalid("an attachment index repeats"))
            ),
            "{repeated:?}: {checked:?}"
        );
    }
    for too_big in [
        mapping(&[4], None, None),
        mapping(&[0], Some(4), None),
        mapping(&[0], None, Some(4)),
    ] {
        let checked = check_input_indices(&too_big, 4);
        assert!(
            matches!(
                checked,
                Err(CommandError::OverLimit {
                    what: "maxPerStageDescriptorInputAttachments",
                    ..
                })
            ),
            "{too_big:?}: {checked:?}"
        );
    }
}

#[test]
fn attachment_indices_are_unique_and_below_the_maximum() {
    let unused = vk::ATTACHMENT_UNUSED;
    assert!(check_indices(&[0, unused, 2, unused], 4, "max").is_ok());
    assert!(matches!(
        check_indices(&[1, 1], 4, "max"),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        check_indices(&[4], 4, "max"),
        Err(CommandError::OverLimit { .. })
    ));
}
