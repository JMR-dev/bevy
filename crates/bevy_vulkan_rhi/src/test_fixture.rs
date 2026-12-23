//! A small device-test fixture: an allocator, a graphics queue timeline,
//! buffers that start with given bytes and have GPU addresses, and
//! single-list runs that wait for completion.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Debug;

use ash::vk;

use crate::buffer::{Buffer, BufferDesc};
use crate::commands::{CommandPool, CommandRecorder, QueueTimeline};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::memory::{
    buffer_device_address_enabled, AllocatorConfig, Lifetime, MemoryAllocator, MemoryUsage,
};
use crate::pipeline::triangle_scene::{submit_and_wait, SIZE};
use crate::queue_selection::QueueRole;
use crate::render_pass::{Framebuffer, RenderPass, RenderPassDesc, SubpassDesc};
use crate::test_support::TestDevice;

pub(crate) struct Fixture {
    pub allocator: Arc<MemoryAllocator>,
    pub timeline: Arc<QueueTimeline>,
}

impl Fixture {
    pub fn new(test: &TestDevice) -> Self {
        Self::on(&test.device)
    }

    pub fn on(device: &Arc<DeviceShared>) -> Self {
        Self {
            allocator: MemoryAllocator::new(device, AllocatorConfig::default()).unwrap(),
            timeline: QueueTimeline::new(device, QueueRole::Graphics).unwrap(),
        }
    }

    /// A buffer of `bytes` that `memory` places, with an address when the
    /// device has those on.
    pub fn buffer(
        &self,
        bytes: &[u8],
        mut usage: vk::BufferUsageFlags,
        memory: MemoryUsage,
    ) -> Arc<Buffer> {
        if buffer_device_address_enabled(self.allocator.device()) {
            usage |= vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        }
        let desc = BufferDesc {
            name: "fixture",
            size: bytes.len() as u64,
            usage,
            memory,
            lifetime: Lifetime::General,
            priority: None,
        };
        let buffer = Buffer::new(&self.allocator, &desc).unwrap();
        buffer.map().unwrap().write(0, bytes).unwrap();
        buffer
    }

    /// Records `body` into one list and waits for it.
    pub fn run(&self, body: impl FnOnce(&mut CommandRecorder<'_>)) {
        let mut pool = CommandPool::new(&self.timeline, "fixture").unwrap();
        let mut recorder = pool.begin().unwrap();
        body(&mut recorder);
        submit_and_wait(&self.timeline, recorder.finish().unwrap());
    }
}

/// A framebuffer of a render pass with one subpass and no attachments.
pub(crate) fn empty_framebuffer(device: &Arc<DeviceShared>) -> Arc<Framebuffer> {
    empty_framebuffer_of_views(device, 0)
}

/// As [`empty_framebuffer`], its subpass rendering the views in
/// `view_mask`.
pub(crate) fn empty_framebuffer_of_views(
    device: &Arc<DeviceShared>,
    view_mask: u32,
) -> Arc<Framebuffer> {
    let subpass = SubpassDesc {
        view_mask,
        ..SubpassDesc::default()
    };
    let desc = RenderPassDesc {
        name: "empty",
        attachments: &[],
        subpasses: &[subpass],
        dependencies: &[],
        correlated_view_masks: &[],
    };
    let render_pass = RenderPass::new(device, &desc).unwrap();
    let extent = vk::Extent2D {
        width: SIZE,
        height: SIZE,
    };
    Framebuffer::new(&render_pass, "empty", &[], extent, 1).unwrap()
}

/// The buffer's GPU address.
pub(crate) fn address(buffer: &Buffer) -> vk::DeviceAddress {
    buffer.device_address().unwrap()
}

/// Every byte of a host-visible buffer.
pub(crate) fn read(buffer: &Buffer) -> Vec<u8> {
    let mut bytes = alloc::vec![0; usize::try_from(buffer.size()).unwrap()];
    buffer.map().unwrap().read(0, &mut bytes).unwrap();
    bytes
}

/// Asserts `result` is the refusal `expected`. Not every error compares, so
/// their debug forms do.
#[track_caller]
pub(crate) fn assert_refused<T: Debug>(
    result: Result<T, VulkanError>,
    expected: impl Into<VulkanError>,
) {
    let expected = expected.into();
    let same = |error: &VulkanError| format!("{error:?}") == format!("{expected:?}");
    assert!(
        matches!(&result, Err(error) if same(error)),
        "expected {expected:?}, got {result:?}"
    );
}
