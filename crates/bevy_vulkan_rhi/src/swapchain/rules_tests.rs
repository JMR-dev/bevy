//! Unit tests for checking a swapchain description against what the
//! surface supports, and for tracking acquired images.

use ash::vk;

use super::rules::{
    check_desc, check_image_limits, check_present_modes, check_scaling, check_usage_features,
    choose_image_count_for, is_over, AcquiredImages, SurfaceOffer, SwapchainDesc, SwapchainError,
};

const SRGB: vk::SurfaceFormatKHR = vk::SurfaceFormatKHR {
    format: vk::Format::B8G8R8A8_SRGB,
    color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR,
};
const HDR10: vk::SurfaceFormatKHR = vk::SurfaceFormatKHR {
    format: vk::Format::A2B10G10R10_UNORM_PACK32,
    color_space: vk::ColorSpaceKHR::HDR10_ST2084_EXT,
};

fn offer() -> SurfaceOffer<'static> {
    SurfaceOffer {
        formats: &[SRGB],
        usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_DST,
        composite_alpha: vk::CompositeAlphaFlagsKHR::OPAQUE,
        compatible_modes: &[vk::PresentModeKHR::FIFO, vk::PresentModeKHR::MAILBOX],
        scaling: vk::PresentScalingFlagsEXT::ONE_TO_ONE,
        maintenance1: true,
        low_latency: true,
    }
}

#[test]
fn a_plain_description_fits_the_surface() {
    let desc = SwapchainDesc::default();
    assert!(check_desc(&desc, SRGB, vk::PresentModeKHR::FIFO, &offer()).is_ok());
}

#[test]
fn unsupported_choices_are_named() {
    let fifo = vk::PresentModeKHR::FIFO;
    let cases = [
        (
            SwapchainDesc {
                usage: vk::ImageUsageFlags::STORAGE,
                ..SwapchainDesc::default()
            },
            SRGB,
            "image usage",
        ),
        (SwapchainDesc::default(), HDR10, "format and color space"),
        (
            SwapchainDesc {
                composite_alpha: vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                ..SwapchainDesc::default()
            },
            SRGB,
            "composite alpha",
        ),
        (
            SwapchainDesc {
                switchable_modes: &[vk::PresentModeKHR::FIFO, vk::PresentModeKHR::IMMEDIATE],
                ..SwapchainDesc::default()
            },
            SRGB,
            "switchable present modes",
        ),
        (
            SwapchainDesc {
                scaling: vk::PresentScalingFlagsEXT::STRETCH,
                ..SwapchainDesc::default()
            },
            SRGB,
            "present scaling",
        ),
    ];
    for (desc, format, what) in cases {
        assert!(
            matches!(
                check_desc(&desc, format, fifo, &offer()),
                Err(SwapchainError::Unsupported(named)) if named == what
            ),
            "{what}"
        );
    }
}

#[test]
fn images_need_a_usage_views_can_have() {
    let copies = vk::ImageUsageFlags::TRANSFER_DST;
    for usage in [vk::ImageUsageFlags::empty(), copies] {
        let desc = SwapchainDesc {
            usage,
            ..SwapchainDesc::default()
        };
        assert!(matches!(
            check_desc(&desc, SRGB, vk::PresentModeKHR::FIFO, &offer()),
            Err(SwapchainError::Invalid(
                "swapchain images need a usage that views can have"
            ))
        ));
    }
    let drawn_too = SwapchainDesc {
        usage: copies | vk::ImageUsageFlags::COLOR_ATTACHMENT,
        ..SwapchainDesc::default()
    };
    assert!(check_desc(&drawn_too, SRGB, vk::PresentModeKHR::FIFO, &offer()).is_ok());
}

#[test]
fn some_usages_need_a_feature() {
    let color = vk::ImageUsageFlags::COLOR_ATTACHMENT;
    let feedback = color | vk::ImageUsageFlags::ATTACHMENT_FEEDBACK_LOOP_EXT;
    assert!(check_usage_features(color, |_| false).is_ok());
    assert!(check_usage_features(feedback, |name| name == "attachmentFeedbackLoopLayout").is_ok());
    assert!(matches!(
        check_usage_features(feedback, |_| false),
        Err(SwapchainError::FeatureNotEnabled(
            "attachmentFeedbackLoopLayout"
        ))
    ));
}

#[test]
fn images_fit_what_their_format_allows() {
    let limits = Some(vk::ImageFormatProperties {
        max_extent: vk::Extent3D {
            width: 64,
            height: 32,
            depth: 1,
        },
        ..vk::ImageFormatProperties::default()
    });
    let extent = |width, height| vk::Extent2D { width, height };
    assert!(check_image_limits(limits, extent(64, 32)).is_ok());
    for (limits, extent, what) in [
        (None, extent(64, 32), "image usage with this format"),
        (limits, extent(65, 32), "image size with this format"),
        (limits, extent(64, 33), "image size with this format"),
    ] {
        assert!(
            matches!(
                check_image_limits(limits, extent),
                Err(SwapchainError::Unsupported(named)) if named == what
            ),
            "{extent:?}: {what}"
        );
    }
}

#[test]
fn switchable_modes_include_the_chosen_one() {
    let desc = SwapchainDesc {
        switchable_modes: &[vk::PresentModeKHR::MAILBOX],
        ..SwapchainDesc::default()
    };
    assert!(matches!(
        check_desc(&desc, SRGB, vk::PresentModeKHR::FIFO, &offer()),
        Err(SwapchainError::Invalid(_))
    ));
    let both = SwapchainDesc {
        switchable_modes: &[vk::PresentModeKHR::FIFO, vk::PresentModeKHR::MAILBOX],
        ..SwapchainDesc::default()
    };
    assert!(check_desc(&both, SRGB, vk::PresentModeKHR::FIFO, &offer()).is_ok());
}

#[test]
fn every_switchable_mode_offers_the_scaling() {
    let stretch = vk::PresentScalingFlagsEXT::STRETCH;
    let one_to_one = vk::PresentScalingFlagsEXT::ONE_TO_ONE;
    let none = vk::PresentScalingFlagsEXT::empty();
    for (scaling, offered) in [
        (none, [none, none]),
        (stretch, [stretch, stretch | one_to_one]),
    ] {
        assert!(check_scaling(scaling, offered).is_ok(), "{scaling:?}");
    }
    let both = stretch | one_to_one;
    for (scaling, offered) in [
        (stretch, [both, one_to_one]),
        (stretch, [one_to_one, both]),
        (both, [both, both]),
    ] {
        assert!(
            matches!(
                check_scaling(scaling, offered),
                Err(SwapchainError::Unsupported("present scaling"))
            ),
            "{scaling:?} of {offered:?}"
        );
    }
}

#[test]
fn some_present_modes_need_more_than_a_surface_that_offers_them() {
    let fifo = vk::PresentModeKHR::FIFO;
    let latest_ready = vk::PresentModeKHR::from_raw(1_000_361_000);
    assert!(check_present_modes(&[fifo, vk::PresentModeKHR::MAILBOX], |_| false).is_ok());
    let on = |name: &str| name == "presentModeFifoLatestReady";
    assert!(check_present_modes(&[fifo, latest_ready], on).is_ok());
    assert!(matches!(
        check_present_modes(&[fifo, latest_ready], |_| false),
        Err(SwapchainError::FeatureNotEnabled(
            "presentModeFifoLatestReady"
        ))
    ));
    for shared in [
        vk::PresentModeKHR::SHARED_DEMAND_REFRESH,
        vk::PresentModeKHR::SHARED_CONTINUOUS_REFRESH,
    ] {
        assert!(matches!(
            check_present_modes(&[shared], |_| true),
            Err(SwapchainError::Invalid(
                "swapchains of one shared image aren't supported"
            ))
        ));
    }
}

#[test]
fn maintenance1_choices_need_the_feature() {
    let without = SurfaceOffer {
        maintenance1: false,
        ..offer()
    };
    let descs = [
        SwapchainDesc {
            switchable_modes: &[vk::PresentModeKHR::FIFO],
            ..SwapchainDesc::default()
        },
        SwapchainDesc {
            scaling: vk::PresentScalingFlagsEXT::ONE_TO_ONE,
            ..SwapchainDesc::default()
        },
        SwapchainDesc {
            deferred_allocation: true,
            ..SwapchainDesc::default()
        },
    ];
    for desc in descs {
        assert!(matches!(
            check_desc(&desc, SRGB, vk::PresentModeKHR::FIFO, &without),
            Err(SwapchainError::FeatureNotEnabled("swapchainMaintenance1"))
        ));
    }
}

#[test]
fn low_latency_needs_the_extension() {
    let desc = SwapchainDesc {
        low_latency: true,
        ..SwapchainDesc::default()
    };
    let fifo = vk::PresentModeKHR::FIFO;
    assert!(check_desc(&desc, SRGB, fifo, &offer()).is_ok());
    let without = SurfaceOffer {
        low_latency: false,
        ..offer()
    };
    assert!(matches!(
        check_desc(&desc, SRGB, fifo, &without),
        Err(SwapchainError::NeedsExtension("VK_NV_low_latency2"))
    ));
}

#[test]
fn image_counts_cover_every_switchable_mode() {
    let caps = |min, max| vk::SurfaceCapabilitiesKHR {
        min_image_count: min,
        max_image_count: max,
        ..Default::default()
    };
    assert_eq!(choose_image_count_for(&[caps(2, 0)]), 3);
    assert_eq!(choose_image_count_for(&[caps(2, 8), caps(4, 8)]), 5);
    assert_eq!(choose_image_count_for(&[caps(3, 3)]), 3);
    assert_eq!(choose_image_count_for(&[caps(2, 4), caps(3, 0)]), 4);
}

#[test]
fn objects_go_once_their_work_is_over_or_the_device_lost() {
    let timed_out = Err(vk::Result::TIMEOUT);
    assert!(is_over(&Ok::<(), vk::Result>(()), false));
    assert!(!is_over(&timed_out, false));
    assert!(is_over(&timed_out, true));
}

/// Presents image `index` with nothing else to do first.
fn present(images: &mut AcquiredImages, index: u32) -> Result<(), SwapchainError> {
    images.present(index, || Ok(()))
}

#[test]
fn an_image_stays_acquired_when_its_present_cannot_start() {
    let mut images = AcquiredImages::new(2);
    let mut prepared = false;
    let refused = images.present(1, || {
        prepared = true;
        Ok::<_, SwapchainError>(())
    });
    assert!(matches!(refused, Err(SwapchainError::NotAcquired(1))));
    assert!(!prepared, "nothing is prepared for an image not acquired");

    images.acquire(1).unwrap();
    let failure = SwapchainError::Invalid("no memory");
    let failed: Result<(), _> = images.present(1, || Err(failure));
    assert!(matches!(failed, Err(SwapchainError::Invalid("no memory"))));
    present(&mut images, 1).unwrap();
}

#[test]
fn images_are_presented_or_released_only_while_acquired() {
    let mut images = AcquiredImages::new(3);
    assert!(matches!(
        present(&mut images, 1),
        Err(SwapchainError::NotAcquired(1))
    ));
    images.acquire(1).unwrap();
    images.acquire(2).unwrap();
    assert!(matches!(images.acquire(1), Err(SwapchainError::Invalid(_))));
    assert!(matches!(images.acquire(3), Err(SwapchainError::Invalid(_))));
    present(&mut images, 1).unwrap();
    assert!(matches!(
        images.release(&[1, 2]),
        Err(SwapchainError::NotAcquired(1))
    ));
    assert!(matches!(
        images.release(&[2, 2]),
        Err(SwapchainError::Invalid("a release names each image once"))
    ));
    // A refused release changes nothing.
    images.release(&[2]).unwrap();
    assert!(matches!(
        images.release(&[2]),
        Err(SwapchainError::NotAcquired(2))
    ));
    assert!(matches!(
        images.release(&[]),
        Err(SwapchainError::Invalid(_))
    ));
}
