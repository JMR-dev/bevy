//! Unit tests for where barriers may be recorded.

use ash::vk;

use super::barrier_rules::{barrier_flags, BarrierPlace, BarrierScope, LocalReads};
use super::CommandError;
use crate::barrier::{memory_masks, Access, BarrierMasks, Shader};

const NONE: vk::DependencyFlags = vk::DependencyFlags::empty();
const BY_REGION: vk::DependencyFlags = vk::DependencyFlags::BY_REGION;
const MEMORY: BarrierScope = BarrierScope::Memory;
const BUFFER: BarrierScope = BarrierScope::Buffer;
const IMAGE: BarrierScope = BarrierScope::Image {
    changes_layout: false,
};
const LAYOUT_CHANGE: BarrierScope = BarrierScope::Image {
    changes_layout: true,
};

fn masks(before: Access, after: Access) -> BarrierMasks {
    memory_masks(&[before], &[after]).unwrap().unwrap()
}

/// A fragment shader's write before a fragment shader's read.
fn fragment_work() -> BarrierMasks {
    masks(
        Access::ShaderStorageWrite(Shader::Fragment),
        Access::ShaderStorageRead(Shader::Fragment),
    )
}

fn dynamic(views: u32, reads: LocalReads) -> BarrierPlace {
    BarrierPlace::DynamicRendering { views, reads }
}

/// Asserts the barrier is refused with `CommandError::Invalid(reason)`.
fn assert_invalid(place: BarrierPlace, scope: BarrierScope, masks: &BarrierMasks, reason: &str) {
    let refused = barrier_flags(place, scope, masks);
    assert!(
        matches!(refused, Err(CommandError::Invalid(why)) if why == reason),
        "{place:?} {scope:?}: {refused:?}"
    );
}

#[test]
fn any_barrier_goes_outside_rendering() {
    let place = BarrierPlace::OutsideRendering;
    let transfer = masks(Access::TransferWrite, Access::VertexBuffer);
    for scope in [MEMORY, BUFFER, IMAGE, LAYOUT_CHANGE] {
        assert_eq!(barrier_flags(place, scope, &transfer).unwrap(), NONE);
    }
}

#[test]
fn render_passes_take_no_barriers() {
    for scope in [MEMORY, BUFFER, IMAGE] {
        assert_invalid(
            BarrierPlace::RenderPass,
            scope,
            &fragment_work(),
            "a render pass orders its work with subpass dependencies, not barriers",
        );
    }
}

#[test]
fn local_reads_let_fragment_work_be_ordered_by_region() {
    let on = LocalReads::On;
    let by_view = BY_REGION | vk::DependencyFlags::VIEW_LOCAL;
    for scope in [MEMORY, BUFFER, IMAGE] {
        for (views, flags) in [(0, BY_REGION), (1, BY_REGION), (2, by_view)] {
            let found = barrier_flags(dynamic(views, on), scope, &fragment_work());
            assert_eq!(found.unwrap(), flags, "{scope:?} with {views} views");
        }
    }
    let attachments = masks(Access::ColorAttachmentWrite, Access::ColorAttachmentRead);
    let found = barrier_flags(dynamic(0, on), MEMORY, &attachments);
    assert_eq!(found.unwrap(), BY_REGION);
}

#[test]
fn barriers_inside_rendering_keep_to_the_framebuffer_and_layouts() {
    let on = dynamic(0, LocalReads::On);
    let stages = "a barrier inside rendering orders only fragment shaders and attachments";
    let fragment = Access::ShaderStorageWrite(Shader::Fragment);
    for (before, after) in [
        (Access::TransferWrite, Access::VertexBuffer),
        (fragment, Access::HostRead),
        (Access::General, Access::ShaderStorageRead(Shader::Fragment)),
    ] {
        assert_invalid(on, MEMORY, &masks(before, after), stages);
    }
    assert_invalid(
        on,
        LAYOUT_CHANGE,
        &fragment_work(),
        "an image keeps its layout inside rendering",
    );
}

/// They must be in a layout for local reads, which no attachment access names.
#[test]
fn attachments_take_no_image_barriers_inside_rendering() {
    let on = dynamic(0, LocalReads::On);
    let reason = "inside rendering, order accesses to attachments with a memory barrier";
    for (before, after) in [
        (Access::ColorAttachmentWrite, Access::ColorAttachmentRead),
        (
            Access::DepthStencilAttachmentWrite,
            Access::DepthStencilAttachmentRead,
        ),
    ] {
        assert_invalid(on, IMAGE, &masks(before, after), reason);
        assert!(barrier_flags(on, MEMORY, &masks(before, after)).is_ok());
    }
}

#[test]
fn without_local_reads_rendering_takes_no_barriers() {
    let attachments = masks(Access::ColorAttachmentWrite, Access::ColorAttachmentRead);
    let cases = [
        (LocalReads::Off, MEMORY, attachments),
        (LocalReads::Off, BUFFER, fragment_work()),
        (LocalReads::TileImages, MEMORY, fragment_work()),
        (LocalReads::TileImages, BUFFER, attachments),
        (LocalReads::TileImages, IMAGE, attachments),
    ];
    for (reads, scope, masks) in cases {
        let refused = barrier_flags(dynamic(0, reads), scope, &masks);
        assert!(
            matches!(
                refused,
                Err(CommandError::InsideRendering(
                    "barriers other than for local reads"
                ))
            ),
            "{reads:?} {scope:?}: {refused:?}"
        );
    }
    let tiles = dynamic(0, LocalReads::TileImages);
    assert_eq!(
        barrier_flags(tiles, MEMORY, &attachments).unwrap(),
        BY_REGION
    );
}
