//! Unit tests for clears of the attachments rendered to.

use ash::vk;
use ash::vk::ImageAspectFlags as Aspects;

use super::clear_rules::check_clears;
use super::CommandError;

fn attachment(aspect_mask: Aspects, color_attachment: u32) -> vk::ClearAttachment {
    vk::ClearAttachment {
        aspect_mask,
        color_attachment,
        ..Default::default()
    }
}

fn rect(width: u32, height: u32, base_array_layer: u32, layer_count: u32) -> vk::ClearRect {
    vk::ClearRect {
        rect: vk::Rect2D::default().extent(vk::Extent2D { width, height }),
        base_array_layer,
        layer_count,
    }
}

#[test]
fn clears_name_attachments_and_rectangles_that_exist() {
    let color = attachment(Aspects::COLOR, 1);
    let depth = attachment(Aspects::DEPTH, vk::ATTACHMENT_UNUSED);
    let one = rect(1, 1, 0, 1);
    let layers = rect(4, 4, 1, 2);
    let nothing = "a clear names an attachment and a rectangle";
    let missing = "a clear names a color attachment of the rendering";
    let empty = "a cleared rectangle isn't empty";
    let views = "clears with multiview name the first layer, which is all views";
    let check = |attachments: &[_], rects: &[_], colors, multiview, refusal: Option<_>| {
        let said = match check_clears(attachments, rects, colors, multiview) {
            Err(CommandError::Invalid(reason)) => Some(reason),
            checked => checked.map(|()| None).unwrap(),
        };
        assert_eq!(said, refusal, "{attachments:?} {rects:?}");
    };
    check(&[color, depth], &[one, layers], Some(2), false, None);
    check(&[color], &[one], None, true, None);
    check(&[depth], &[one], Some(0), false, None);
    check(&[], &[one], Some(2), false, Some(nothing));
    check(&[color], &[], Some(2), false, Some(nothing));
    check(&[color], &[one], Some(1), false, Some(missing));
    for size in [rect(0, 1, 0, 1), rect(1, 0, 0, 1), rect(1, 1, 0, 0)] {
        check(&[color], &[one, size], Some(2), false, Some(empty));
    }
    for layer in [rect(1, 1, 1, 1), rect(1, 1, 0, 2)] {
        check(&[color], &[one, layer], Some(2), true, Some(views));
    }
}
