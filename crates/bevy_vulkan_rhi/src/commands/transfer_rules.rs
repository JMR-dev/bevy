//! What every transfer needs: a place in the list where transfers may
//! record, and something to do that the queue family can. Without
//! graphics, families copy less of depth and stencil; `maintenance10` and
//! `maintenance11`, which lift some of those limits, aren't wrapped.

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;
use ash::vk::QueueFlags as Queues;

use super::queue_rules::{GRAPHICS, SHADERS};
use super::{CommandError, CommandRecorder};

impl CommandRecorder<'_> {
    /// Checks a transfer may record here: outside video coding and
    /// rendering, on a queue family with one of `any_of`.
    pub(super) fn require_transfer(&self, any_of: Queues) -> Result<(), CommandError> {
        self.outside_video_coding()?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("transfers"));
        }
        self.require_queue(any_of)
    }
}

/// Checks a transfer has at least one of `regions` to work on.
pub(super) fn check_regions<T>(regions: &[T]) -> Result<(), CommandError> {
    if regions.is_empty() {
        return Err(CommandError::Invalid(
            "a transfer names at least one region",
        ));
    }
    Ok(())
}

/// Checks a queue family with `queues` copies `regions` between a buffer
/// and an image: depth and stencil need graphics, and buffer offsets off
/// 4 bytes need graphics or compute.
pub(super) fn check_buffer_regions(
    queues: Queues,
    regions: &[vk::BufferImageCopy],
) -> Result<(), CommandError> {
    let deep = regions
        .iter()
        .any(|region| has_depth_or_stencil(region.image_subresource));
    if deep && !queues.intersects(GRAPHICS) {
        return Err(CommandError::WrongQueue(GRAPHICS));
    }
    let on_4_bytes = regions
        .iter()
        .all(|region| region.buffer_offset.is_multiple_of(4));
    if !on_4_bytes && !queues.intersects(SHADERS) {
        return Err(CommandError::Misaligned(
            "buffer offsets are multiples of 4 on queues without graphics or compute",
        ));
    }
    Ok(())
}

/// Checks a queue family with `queues` copies `regions` between images of
/// `samples`: without graphics, depth and stencil only copy to depth and
/// stencil, and only single-sampled.
pub(super) fn check_image_regions(
    queues: Queues,
    samples: vk::SampleCountFlags,
    regions: &[vk::ImageCopy2<'_>],
) -> Result<(), CommandError> {
    let needs_graphics = regions.iter().any(|region| {
        let src = has_depth_or_stencil(region.src_subresource);
        let dst = has_depth_or_stencil(region.dst_subresource);
        src != dst || (src && samples != vk::SampleCountFlags::TYPE_1)
    });
    if needs_graphics && !queues.intersects(GRAPHICS) {
        return Err(CommandError::WrongQueue(GRAPHICS));
    }
    Ok(())
}

fn has_depth_or_stencil(layers: vk::ImageSubresourceLayers) -> bool {
    layers
        .aspect_mask
        .intersects(Aspects::DEPTH | Aspects::STENCIL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPUTE: Queues = Queues::from_raw(Queues::COMPUTE.as_raw() | Queues::TRANSFER.as_raw());
    const TRANSFER: Queues = Queues::TRANSFER;

    fn layers(aspect: Aspects) -> vk::ImageSubresourceLayers {
        vk::ImageSubresourceLayers::default().aspect_mask(aspect)
    }

    /// The queues a check says a copy needs, if it refuses one.
    fn needed(checked: Result<(), CommandError>) -> Option<Queues> {
        match checked {
            Ok(()) => None,
            Err(CommandError::WrongQueue(needed)) => Some(needed),
            Err(other) => panic!("not refused for its queue: {other:?}"),
        }
    }

    #[test]
    fn buffer_copies_of_depth_or_stencil_need_graphics() {
        let cases = [
            (GRAPHICS, Aspects::DEPTH, None),
            (GRAPHICS, Aspects::STENCIL, None),
            (COMPUTE, Aspects::COLOR, None),
            (COMPUTE, Aspects::DEPTH, Some(GRAPHICS)),
            (COMPUTE, Aspects::STENCIL, Some(GRAPHICS)),
            (TRANSFER, Aspects::COLOR, None),
            (TRANSFER, Aspects::DEPTH, Some(GRAPHICS)),
            (TRANSFER, Aspects::STENCIL, Some(GRAPHICS)),
        ];
        for (queues, aspect, refusal) in cases {
            let region = vk::BufferImageCopy::default().image_subresource(layers(aspect));
            let checked = check_buffer_regions(queues, &[region]);
            assert_eq!(needed(checked), refusal, "{aspect:?} on {queues:?}");
        }
    }

    #[test]
    fn transfer_only_queues_copy_at_offsets_on_4_bytes() {
        let cases = [
            (GRAPHICS, 2, true),
            (COMPUTE, 2, true),
            (TRANSFER, 2, false),
            (TRANSFER, 8, true),
        ];
        for (queues, offset, allowed) in cases {
            let region = vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .image_subresource(layers(Aspects::COLOR));
            let checked = check_buffer_regions(queues, &[region]);
            assert_eq!(checked.is_ok(), allowed, "{offset} on {queues:?}");
        }
    }

    #[test]
    fn image_copies_need_graphics_to_mix_or_multisample_depth() {
        let (one, four) = (vk::SampleCountFlags::TYPE_1, vk::SampleCountFlags::TYPE_4);
        let (color, depth, stencil) = (Aspects::COLOR, Aspects::DEPTH, Aspects::STENCIL);
        let cases = [
            (GRAPHICS, four, color, depth, None),
            (TRANSFER, four, color, color, None),
            (TRANSFER, one, depth, depth, None),
            (COMPUTE, one, stencil, stencil, None),
            (COMPUTE, one, color, depth, Some(GRAPHICS)),
            (TRANSFER, one, stencil, color, Some(GRAPHICS)),
            (TRANSFER, four, depth, depth, Some(GRAPHICS)),
            (COMPUTE, four, stencil, stencil, Some(GRAPHICS)),
        ];
        for (queues, samples, src, dst, refusal) in cases {
            let region = vk::ImageCopy2::default()
                .src_subresource(layers(src))
                .dst_subresource(layers(dst));
            let checked = check_image_regions(queues, samples, &[region]);
            assert_eq!(
                needed(checked),
                refusal,
                "{src:?} to {dst:?}, {samples:?}, on {queues:?}"
            );
        }
    }
}
