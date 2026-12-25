//! Unit tests for the indirect memory copy checks.

use core::mem::size_of;

use ash::vk;

use super::nv_copy_rules::{
    check_copy_commands, check_copy_queue, check_image_targets, check_target_queue, ImageBounds,
    COPY_MEMORY, COPY_MEMORY_TO_IMAGE,
};
use super::CommandError;

#[test]
fn command_sizes_match_vulkans_structs() {
    assert_eq!(
        size_of::<vk::CopyMemoryIndirectCommandNV>(),
        COPY_MEMORY as usize
    );
    assert_eq!(
        size_of::<vk::CopyMemoryToImageIndirectCommandNV>(),
        COPY_MEMORY_TO_IMAGE as usize
    );
}

#[test]
fn commands_start_on_four_bytes_and_strides_hold_a_command() {
    assert!(check_copy_commands(256, COPY_MEMORY, COPY_MEMORY).is_ok());
    assert!(check_copy_commands(256, 32, COPY_MEMORY).is_ok());
    for (address, stride) in [(258, COPY_MEMORY), (256, 26), (256, 20)] {
        assert!(matches!(
            check_copy_commands(address, stride, COPY_MEMORY),
            Err(CommandError::Misaligned(_))
        ));
    }
}

#[test]
fn copies_record_on_the_queues_the_device_names() {
    let supported = vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER;
    assert!(check_copy_queue(
        supported,
        vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE
    )
    .is_ok());
    assert!(matches!(
        check_copy_queue(supported, vk::QueueFlags::GRAPHICS),
        Err(CommandError::Invalid(_))
    ));
}

const BOUNDS: ImageBounds = ImageBounds {
    mip_levels: 2,
    image_type: vk::ImageType::TYPE_2D,
    depth: 1,
    array_layers: 3,
    aspects: vk::ImageAspectFlags::COLOR,
    samples: vk::SampleCountFlags::TYPE_1,
    flags: vk::ImageCreateFlags::empty(),
};

fn layers(mip_level: u32, base_array_layer: u32, layer_count: u32) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        mip_level,
        base_array_layer,
        layer_count,
    }
}

#[test]
fn image_targets_sit_inside_the_image_in_a_writable_layout() {
    let inside = [layers(0, 0, 3), layers(1, 2, 1)];
    let dst = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    assert!(check_image_targets(&inside, dst, &BOUNDS).is_ok());
    assert!(check_image_targets(&inside, vk::ImageLayout::GENERAL, &BOUNDS).is_ok());
    assert!(matches!(
        check_image_targets(&inside, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, &BOUNDS),
        Err(CommandError::Invalid(_))
    ));
    let depth = vk::ImageSubresourceLayers {
        aspect_mask: vk::ImageAspectFlags::DEPTH,
        ..layers(0, 0, 1)
    };
    for outside in [layers(2, 0, 1), layers(0, 2, 2), layers(0, 0, 0), depth] {
        assert!(matches!(
            check_image_targets(&[outside], dst, &BOUNDS),
            Err(CommandError::Invalid(_))
        ));
    }
    assert!(check_image_targets(&[], dst, &BOUNDS).is_err());
}

#[test]
fn slices_of_3d_images_count_as_layers() {
    // 8 slices, and 4 in the second level.
    let deep = ImageBounds {
        image_type: vk::ImageType::TYPE_3D,
        depth: 8,
        array_layers: 1,
        ..BOUNDS
    };
    let general = vk::ImageLayout::GENERAL;
    for target in [layers(0, 0, 8), layers(0, 7, 1), layers(1, 2, 2)] {
        assert!(check_image_targets(&[target], general, &deep).is_ok());
    }
    for outside in [layers(0, 8, 1), layers(1, 3, 2), layers(0, u32::MAX, 2)] {
        assert!(check_image_targets(&[outside], general, &deep).is_err());
    }
}

#[test]
fn each_image_target_names_one_aspect() {
    let both = vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
    let bounds = ImageBounds {
        aspects: both,
        ..BOUNDS
    };
    let check = |aspect_mask| {
        let target = vk::ImageSubresourceLayers {
            aspect_mask,
            ..layers(0, 0, 1)
        };
        check_image_targets(&[target], vk::ImageLayout::GENERAL, &bounds)
    };
    assert!(check(vk::ImageAspectFlags::DEPTH).is_ok());
    assert!(matches!(
        check(both),
        Err(CommandError::Invalid(
            "each copy targets mips, layers and one aspect the image has"
        ))
    ));
}

#[test]
fn image_targets_are_single_sampled() {
    let bounds = ImageBounds {
        samples: vk::SampleCountFlags::TYPE_4,
        ..BOUNDS
    };
    assert!(matches!(
        check_image_targets(&[layers(0, 0, 1)], vk::ImageLayout::GENERAL, &bounds),
        Err(CommandError::Invalid(
            "indirect copies write single-sampled images"
        ))
    ));
}

#[test]
fn image_targets_are_not_subsampled() {
    let bounds = ImageBounds {
        flags: vk::ImageCreateFlags::SUBSAMPLED_EXT,
        ..BOUNDS
    };
    let checked = check_image_targets(&[layers(0, 0, 1)], vk::ImageLayout::GENERAL, &bounds);
    assert!(
        matches!(
            checked,
            Err(CommandError::Invalid(
                "indirect copies don't write subsampled images"
            ))
        ),
        "{checked:?}"
    );
}

#[test]
fn depth_and_stencil_targets_need_a_graphics_queue() {
    use vk::ImageAspectFlags as Aspects;
    use vk::QueueFlags as Queues;
    let target = |aspect_mask| vk::ImageSubresourceLayers {
        aspect_mask,
        ..layers(0, 0, 1)
    };
    let color = target(Aspects::COLOR);
    let compute = Queues::COMPUTE | Queues::TRANSFER;
    assert!(check_target_queue(&[color], compute).is_ok());
    for aspect in [Aspects::DEPTH, Aspects::STENCIL] {
        let targets = [color, target(aspect)];
        assert!(check_target_queue(&targets, compute | Queues::GRAPHICS).is_ok());
        let checked = check_target_queue(&targets, compute);
        assert!(
            matches!(checked, Err(CommandError::WrongQueue(Queues::GRAPHICS))),
            "{aspect:?}: {checked:?}"
        );
    }
}
