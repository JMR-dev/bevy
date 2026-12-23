//! Buffers and the memory bound to them.

#![expect(unsafe_code, reason = "creates, binds and destroys Vulkan buffers")]

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;
use gpu_allocator::AllocationError;

use crate::commands::{QueueTimeline, Submission};
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::memory::{
    buffer_device_address_enabled, AllocationRequest, HostAccess, HostMapping, Lifetime,
    MemoryAllocator, MemoryBlock, MemoryError, MemoryTarget, MemoryUsage, ResourceRequirements,
};
use crate::sparse::{Backing, SparseMemory};
use crate::video::profile::{codec_infos, profile_infos};
use crate::video::rules::check_plain_buffer;
use crate::video::VideoProfile;

/// One submission that uses a buffer.
#[derive(Debug)]
struct GpuUse {
    timeline: Weak<QueueTimeline>,
    submission: Submission,
}

/// How to create a [`Buffer`].
#[derive(Clone, Copy, Debug)]
pub struct BufferDesc<'a> {
    /// Debug name, for tools and validation messages.
    pub name: &'a str,
    /// Size in bytes: at least one, and at most `maxBufferSize`.
    pub size: u64,
    /// What the buffer is used for, one thing at least.
    pub usage: vk::BufferUsageFlags,
    /// Whether and how the CPU touches the memory.
    pub memory: MemoryUsage,
    /// How long the buffer is expected to live.
    pub lifetime: Lifetime,
    /// Memory priority from 0 to 1, a hint applied to dedicated allocations
    /// when `memoryPriority` is enabled.
    pub priority: Option<f32>,
}

/// A buffer and its memory: one block, or sparse pages. The buffer is
/// destroyed before its memory is freed.
#[derive(Debug)]
pub struct Buffer {
    raw: vk::Buffer,
    size: u64,
    usage: vk::BufferUsageFlags,
    memory: Backing,
    /// Submissions that use the buffer, possibly unfinished; host access waits
    /// for all of them.
    gpu_uses: Mutex<Vec<GpuUse>>,
}

impl Buffer {
    /// Creates a buffer, allocates memory for it and binds the two.
    /// [`Buffer::for_video`] makes the ones with video usages.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
    ) -> Result<Arc<Self>, VulkanError> {
        let none = vk::ExternalMemoryHandleTypeFlags::empty();
        Self::create(allocator, desc, none, &[], |request| {
            allocator.allocate(request)
        })
    }

    /// Creates a buffer whose memory may use the `external` handle types,
    /// for use with `video_profiles`, allocates its memory with
    /// `allocate` and binds the two.
    pub(crate) fn create(
        allocator: &Arc<MemoryAllocator>,
        desc: &BufferDesc<'_>,
        external: vk::ExternalMemoryHandleTypeFlags,
        video_profiles: &[VideoProfile],
        allocate: impl FnOnce(&AllocationRequest<'_>) -> Result<MemoryBlock, VulkanError>,
    ) -> Result<Arc<Self>, VulkanError> {
        let device = allocator.device();
        let flags = vk::BufferCreateFlags::empty();
        let raw = create_raw(
            device,
            desc.size,
            desc.usage,
            flags,
            external,
            video_profiles,
        )?;
        match bind_memory(allocator, raw, desc, allocate) {
            Ok(memory) => Ok(Self::from_parts(
                raw,
                (desc.size, desc.usage),
                Backing::Bound(memory),
            )),
            Err(error) => {
                // SAFETY: the buffer was never used; any memory was freed on the way out.
                unsafe { device.raw().destroy_buffer(raw, None) };
                Err(error)
            }
        }
    }

    /// Wraps a buffer made by [`create_raw`] and its `memory`.
    pub(crate) fn from_parts(
        raw: vk::Buffer,
        (size, usage): (u64, vk::BufferUsageFlags),
        memory: Backing,
    ) -> Arc<Self> {
        Arc::new(Self {
            raw,
            size,
            usage,
            memory,
            gpu_uses: Mutex::new(Vec::new()),
        })
    }

    /// The `VkBuffer`.
    pub fn raw(&self) -> vk::Buffer {
        self.raw
    }

    /// Size in bytes, as requested.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The usage flags the buffer was created with.
    pub fn usage(&self) -> vk::BufferUsageFlags {
        self.usage
    }

    /// The memory bound to the buffer, or `None` for a sparse buffer. Only
    /// [`Buffer::map`], which knows what the GPU is using, maps it:
    ///
    /// ```compile_fail,E0624
    /// # fn map_around(buffer: &bevy_vulkan_rhi::buffer::Buffer) {
    /// buffer.memory().unwrap().map();
    /// # }
    /// ```
    pub fn memory(&self) -> Option<&MemoryBlock> {
        self.memory.block()
    }

    /// The bound memory, refusing a sparse buffer.
    pub(crate) fn bound_memory(&self) -> Result<&MemoryBlock, VulkanError> {
        self.memory.bound()
    }

    /// A sparse buffer's pages, or `None` for a buffer bound whole.
    pub fn sparse(&self) -> Option<&SparseMemory> {
        self.memory.sparse()
    }

    /// The device the buffer belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        self.memory.device()
    }

    /// Maps the buffer's memory for host access. Refused while a submission
    /// that uses the buffer is running; submitting one is refused in turn
    /// while the mapping lives.
    pub fn map(&self) -> Result<HostMapping<'_>, VulkanError> {
        // Held until the block is mapped, so no submission claims the buffer
        // in between.
        let mut uses = self.lock_gpu_uses();
        forget_finished(&mut uses)?;
        if !uses.is_empty() {
            return Err(MemoryError::InUseByGpu.into());
        }
        self.memory.bound()?.map(HostAccess::Whole)
    }

    /// Records that `submission`, about to be made on `timeline`, uses the
    /// buffer. Refused while the host has it mapped.
    pub(crate) fn claim_for_gpu(
        &self,
        timeline: &Arc<QueueTimeline>,
        submission: Submission,
    ) -> Result<(), MemoryError> {
        let mut uses = self.lock_gpu_uses();
        if self
            .memory
            .block()
            .is_some_and(MemoryBlock::is_mapped_whole)
        {
            return Err(MemoryError::AlreadyMapped);
        }
        uses.push(GpuUse {
            timeline: Arc::downgrade(timeline),
            submission,
        });
        Ok(())
    }

    /// Takes back a claim for `submission`, which wasn't made after all.
    pub(crate) fn release_claim(&self, submission: Submission) {
        self.lock_gpu_uses()
            .retain(|used| used.submission != submission);
    }

    /// Records that `submission`, just made on `timeline`, is the last there
    /// to use the buffer.
    pub(crate) fn mark_in_flight(&self, timeline: &Arc<QueueTimeline>, submission: Submission) {
        let mut uses = self.lock_gpu_uses();
        uses.retain(|used| !used.timeline.ptr_eq(&Arc::downgrade(timeline)));
        uses.push(GpuUse {
            timeline: Arc::downgrade(timeline),
            submission,
        });
    }

    fn lock_gpu_uses(&self) -> MutexGuard<'_, Vec<GpuUse>> {
        // Entries are pushed and removed whole, so a poisoned lock still holds
        // a usable list.
        self.gpu_uses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The buffer's GPU address. Getting it is safe; what reads through it on
    /// the GPU is not, so the calls that take addresses are `unsafe`.
    pub fn device_address(&self) -> Result<vk::DeviceAddress, VulkanError> {
        if !self
            .usage
            .contains(vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS)
        {
            return Err(MemoryError::MissingUsage("SHADER_DEVICE_ADDRESS").into());
        }
        let info = vk::BufferDeviceAddressInfo::default().buffer(self.raw);
        let device = self.device();
        // SAFETY: the buffer has the usage, which `check_creation` refuses
        // unless the bufferDeviceAddress feature is on.
        Ok(unsafe { device.raw().get_buffer_device_address(&info) })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let device = self.device();
        // SAFETY: the last `Arc` is gone, so nothing records or runs with the
        // buffer; its memory is freed after this, when the field drops.
        unsafe { device.raw().destroy_buffer(self.raw, None) };
    }
}

/// Removes the uses whose submission has finished.
fn forget_finished(uses: &mut Vec<GpuUse>) -> Result<(), VulkanError> {
    let mut index = 0;
    while index < uses.len() {
        // A timeline waits for its submissions when dropped, so a gone
        // timeline has nothing running.
        let running = match uses[index].timeline.upgrade() {
            Some(timeline) => !timeline.is_complete(uses[index].submission)?,
            None => false,
        };
        if running {
            index += 1;
        } else {
            uses.swap_remove(index);
        }
    }
    Ok(())
}

/// Calls `use_info` with the create info for a buffer of `size` bytes for
/// `usage` and `video_profiles`, whose memory may use the `external`
/// handle types. The info points at structs that live only as long as
/// the call.
pub(crate) fn with_create_info<R>(
    size: u64,
    usage: vk::BufferUsageFlags,
    flags: vk::BufferCreateFlags,
    external: vk::ExternalMemoryHandleTypeFlags,
    video_profiles: &[VideoProfile],
    use_info: impl FnOnce(&vk::BufferCreateInfo<'_>) -> R,
) -> R {
    let mut external_info = vk::ExternalMemoryBufferCreateInfo::default().handle_types(external);
    let mut codecs = codec_infos(video_profiles);
    let profiles = profile_infos(video_profiles, &mut codecs);
    let mut profile_list = vk::VideoProfileListInfoKHR::default().profiles(&profiles);
    let mut info = vk::BufferCreateInfo::default()
        .flags(flags)
        .size(size)
        .usage(usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    if !external.is_empty() {
        info = info.push_next(&mut external_info);
    }
    if !video_profiles.is_empty() {
        info = info.push_next(&mut profile_list);
    }
    use_info(&info)
}

/// Checks a buffer of `size` bytes for `usage` and `video_profiles` is one
/// that `device` could make.
pub(crate) fn check_creation(
    device: &DeviceShared,
    size: u64,
    usage: vk::BufferUsageFlags,
    video_profiles: &[VideoProfile],
) -> Result<(), VulkanError> {
    if usage.is_empty() {
        return Err(MemoryError::MissingUsage("any usage").into());
    }
    if size == 0 {
        return Err(MemoryError::EmptyBuffer.into());
    }
    if size > device.max_buffer_size() {
        let invalid = AllocationError::InvalidAllocationCreateDesc;
        return Err(MemoryError::Allocator(invalid).into());
    }
    if video_profiles.is_empty() {
        check_plain_buffer(usage)?;
    }
    if usage.contains(vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS)
        && !buffer_device_address_enabled(device)
    {
        return Err(MemoryError::FeatureNotEnabled("bufferDeviceAddress").into());
    }
    Ok(())
}

/// Makes a buffer of `size` bytes with no memory bound yet,
/// whose memory may use the `external` handle types, for use with
/// `video_profiles`.
pub(crate) fn create_raw(
    device: &DeviceShared,
    size: u64,
    usage: vk::BufferUsageFlags,
    flags: vk::BufferCreateFlags,
    external: vk::ExternalMemoryHandleTypeFlags,
    video_profiles: &[VideoProfile],
) -> Result<vk::Buffer, VulkanError> {
    check_creation(device, size, usage, video_profiles)?;
    with_create_info(size, usage, flags, external, video_profiles, |info| {
        // SAFETY: the caller checked the external handle types and sparse
        // flags are supported for this usage.
        unsafe { device.raw().create_buffer(info, None) }.during("vkCreateBuffer")
    })
}

fn bind_memory(
    allocator: &Arc<MemoryAllocator>,
    buffer: vk::Buffer,
    desc: &BufferDesc<'_>,
    allocate: impl FnOnce(&AllocationRequest<'_>) -> Result<MemoryBlock, VulkanError>,
) -> Result<MemoryBlock, VulkanError> {
    let device = allocator.device();
    let info = vk::BufferMemoryRequirementsInfo2::default().buffer(buffer);
    let needs = ResourceRequirements::from_query(|out| {
        // SAFETY: the buffer belongs to this device.
        unsafe { device.raw().get_buffer_memory_requirements2(&info, out) };
    });
    let memory = allocate(&AllocationRequest {
        name: desc.name,
        requirements: needs.memory,
        dedicated: needs.dedicated,
        usage: desc.memory,
        lifetime: desc.lifetime,
        priority: desc.priority,
        target: MemoryTarget::Buffer(buffer),
        device_address: desc
            .usage
            .contains(vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS),
    })?;
    let bind = vk::BindBufferMemoryInfo::default()
        .buffer(buffer)
        .memory(memory.memory())
        .memory_offset(memory.offset());
    // SAFETY: the memory was allocated for this buffer's requirements.
    unsafe { device.raw().bind_buffer_memory2(&[bind]) }.during("vkBindBufferMemory2")?;
    // SAFETY: the buffer belongs to this device.
    unsafe { device.set_object_name(buffer, desc.name) }?;
    Ok(memory)
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;

    use ash::vk;

    use super::*;
    use crate::device_request::DeviceRequest;
    use crate::error::VulkanError;
    use crate::memory::{AllocatorConfig, Lifetime, MemoryAllocator, MemoryError, MemoryUsage};
    use crate::test_support::{
        offers, skip, test_device, test_device_offering, test_device_with, TestDevice,
    };

    const CORE_USAGES: [vk::BufferUsageFlags; 9] = [
        vk::BufferUsageFlags::TRANSFER_SRC,
        vk::BufferUsageFlags::TRANSFER_DST,
        vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER,
        vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER,
        vk::BufferUsageFlags::UNIFORM_BUFFER,
        vk::BufferUsageFlags::STORAGE_BUFFER,
        vk::BufferUsageFlags::INDEX_BUFFER,
        vk::BufferUsageFlags::VERTEX_BUFFER,
        vk::BufferUsageFlags::INDIRECT_BUFFER,
    ];

    fn small_allocator(test: &TestDevice) -> Arc<MemoryAllocator> {
        let config = AllocatorConfig {
            device_block_size: 4 << 20,
            host_block_size: 4 << 20,
            transient_block_size: 4 << 20,
            dedicated_threshold: 1 << 20,
        };
        MemoryAllocator::new(&test.device, config).expect("allocator")
    }

    fn desc(
        name: &str,
        size: u64,
        usage: vk::BufferUsageFlags,
        memory: MemoryUsage,
    ) -> BufferDesc<'_> {
        BufferDesc {
            name,
            size,
            usage,
            memory,
            lifetime: Lifetime::General,
            priority: None,
        }
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn creates_buffers_of_every_core_usage() {
        let Some(test) = test_device("creates_buffers_of_every_core_usage") else {
            return;
        };
        let allocator = small_allocator(&test);
        for usage in CORE_USAGES {
            for memory in [
                MemoryUsage::DeviceLocal,
                MemoryUsage::Upload,
                MemoryUsage::Readback,
            ] {
                let buffer = Buffer::new(&allocator, &desc("usage", 256, usage, memory));
                assert!(buffer.is_ok(), "{usage:?} {memory:?}: {buffer:?}");
            }
        }
        drop(allocator);
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn refuses_buffers_of_no_usage_or_an_impossible_size() {
        const TEST: &str = "refuses_buffers_of_no_usage_or_an_impossible_size";
        let Some(test) = test_device(TEST) else {
            return;
        };
        let allocator = small_allocator(&test);
        let make = |size, usage| {
            Buffer::new(
                &allocator,
                &desc("no", size, usage, MemoryUsage::DeviceLocal),
            )
        };
        let unused = make(64, vk::BufferUsageFlags::empty());
        assert!(
            matches!(
                unused,
                Err(VulkanError::Memory(MemoryError::MissingUsage("any usage")))
            ),
            "{unused:?}"
        );
        let empty = make(0, vk::BufferUsageFlags::TRANSFER_SRC);
        assert!(
            matches!(empty, Err(VulkanError::Memory(MemoryError::EmptyBuffer))),
            "{empty:?}"
        );
        let too_large = test.device.max_buffer_size().saturating_add(1);
        let huge = make(too_large, vk::BufferUsageFlags::TRANSFER_SRC);
        assert!(
            matches!(
                huge,
                Err(VulkanError::Memory(MemoryError::Allocator(
                    AllocationError::InvalidAllocationCreateDesc
                )))
            ),
            "{huge:?}"
        );
        drop(allocator);
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn writes_and_reads_mapped_memory() {
        let Some(test) = test_device("writes_and_reads_mapped_memory") else {
            return;
        };
        let allocator = small_allocator(&test);
        for memory in [MemoryUsage::Upload, MemoryUsage::Readback] {
            let usage = vk::BufferUsageFlags::TRANSFER_SRC;
            let buffer = Buffer::new(&allocator, &desc("mapped", 64, usage, memory)).unwrap();
            let mut mapping = buffer.map().expect("map");
            mapping.write(8, &[1, 2, 3, 4]).expect("write");
            let mut out = [0_u8; 4];
            mapping.read(8, &mut out).expect("read");
            assert_eq!(out, [1, 2, 3, 4]);
            mapping.flush(0, 64).expect("flush");
            mapping.invalidate(0, 64).expect("invalidate");
        }
        drop(allocator);
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn refuses_unsafe_host_access() {
        let Some(test) = test_device("refuses_unsafe_host_access") else {
            return;
        };
        let allocator = small_allocator(&test);
        let usage = vk::BufferUsageFlags::TRANSFER_SRC;
        let upload =
            Buffer::new(&allocator, &desc("upload", 16, usage, MemoryUsage::Upload)).unwrap();
        let mut mapping = upload.map().unwrap();
        assert!(matches!(
            upload.map(),
            Err(VulkanError::Memory(MemoryError::AlreadyMapped))
        ));
        assert!(matches!(
            mapping.write(12, &[0; 8]),
            Err(VulkanError::Memory(MemoryError::OutOfRange { .. }))
        ));
        drop(mapping);
        assert!(upload.map().is_ok());

        let local = Buffer::new(
            &allocator,
            &desc("local", 16, usage, MemoryUsage::DeviceLocal),
        )
        .unwrap();
        assert!(matches!(
            local.map(),
            Err(VulkanError::Memory(MemoryError::NotHostVisible))
        ));
        drop((upload, local, allocator));
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn large_and_transient_buffers_get_their_own_placement() {
        let Some(test) = test_device("large_and_transient_buffers_get_their_own_placement") else {
            return;
        };
        let allocator = small_allocator(&test);
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let large = Buffer::new(
            &allocator,
            &desc("large", 2 << 20, usage, MemoryUsage::DeviceLocal),
        )
        .unwrap();
        assert!(large.memory().unwrap().is_dedicated());
        let small = Buffer::new(
            &allocator,
            &desc("small", 1024, usage, MemoryUsage::DeviceLocal),
        )
        .unwrap();
        assert!(!small.memory().unwrap().is_dedicated());
        let mut staging = desc(
            "staging",
            1024,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryUsage::Upload,
        );
        staging.lifetime = Lifetime::Transient;
        assert!(Buffer::new(&allocator, &staging).is_ok());
        drop((large, small, allocator));
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn maps_raw_memory_through_map_memory2() {
        const TEST: &str = "maps_raw_memory_through_map_memory2";
        let mut request = DeviceRequest {
            extensions: vec![ash::ext::memory_priority::NAME, ash::khr::map_memory2::NAME],
            ..DeviceRequest::default()
        };
        request
            .features
            .enable(|f: vk::PhysicalDeviceMemoryPriorityFeaturesEXT| f.memory_priority(true));
        let Some(test) = test_device_offering(TEST, &request) else {
            return;
        };
        let allocator = small_allocator(&test);
        let usage = vk::BufferUsageFlags::TRANSFER_SRC;
        let mut wanted = desc("raw upload", (1 << 20) + 3, usage, MemoryUsage::Upload);
        wanted.priority = Some(0.25);
        let buffer = Buffer::new(&allocator, &wanted).unwrap();
        assert!(buffer.memory().unwrap().is_raw());
        let mut mapping = buffer.map().unwrap();
        let end = buffer.memory().unwrap().size() - 4;
        mapping.write(end, &[9, 8, 7, 6]).unwrap();
        mapping.flush(end, 4).unwrap();
        mapping.invalidate(0, end + 4).unwrap();
        let mut out = [0_u8; 4];
        mapping.read(end, &mut out).unwrap();
        assert_eq!(out, [9, 8, 7, 6]);
        drop(mapping);
        drop((buffer, allocator));
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn refuses_addressed_buffers_without_the_feature() {
        let Some(test) = test_device("refuses_addressed_buffers_without_the_feature") else {
            return;
        };
        let allocator = small_allocator(&test);
        let usage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let wanted = desc("addressed", 64, usage, MemoryUsage::DeviceLocal);
        let made = Buffer::new(&allocator, &wanted).map(drop);
        let asked = Buffer::requirements(&allocator, &wanted).map(drop);
        for refused in [made, asked] {
            assert!(
                matches!(
                    refused,
                    Err(VulkanError::Memory(MemoryError::FeatureNotEnabled(
                        "bufferDeviceAddress"
                    )))
                ),
                "{refused:?}"
            );
        }
        drop(allocator);
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn gets_device_addresses_and_priorities_when_enabled() {
        const TEST: &str = "gets_device_addresses_and_priorities_when_enabled";
        let mut request = DeviceRequest::default();
        request
            .features
            .enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
        let Some(priority) = offers(TEST, ash::ext::memory_priority::NAME) else {
            return;
        };
        if priority {
            request.extensions.push(ash::ext::memory_priority::NAME);
            request
                .features
                .enable(|f: vk::PhysicalDeviceMemoryPriorityFeaturesEXT| f.memory_priority(true));
        } else {
            skip(
                TEST,
                &"VK_EXT_memory_priority is unavailable; testing addresses only",
            );
        }
        let Some(test) = test_device_with(TEST, &request) else {
            return;
        };
        let allocator = small_allocator(&test);
        let usage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let mut wanted = desc("addressed", 2 << 20, usage, MemoryUsage::DeviceLocal);
        wanted.priority = Some(1.0);
        let addressed = Buffer::new(&allocator, &wanted).unwrap();
        assert_ne!(addressed.device_address().unwrap(), 0);
        assert_eq!(addressed.memory().unwrap().is_raw(), priority);

        let plain = Buffer::new(
            &allocator,
            &desc(
                "plain",
                64,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryUsage::DeviceLocal,
            ),
        )
        .unwrap();
        assert!(matches!(
            plain.device_address(),
            Err(VulkanError::Memory(MemoryError::MissingUsage(_)))
        ));
        drop((addressed, plain, allocator));
        test.finish();
    }

    #[test]
    #[ignore = "requires a Vulkan 1.3 device"]
    fn reports_heap_budgets() {
        const TEST: &str = "reports_heap_budgets";
        let Some(probe) = test_device(TEST) else {
            return;
        };
        let budget = probe
            .device
            .support()
            .extension_names()
            .contains(&ash::ext::memory_budget::NAME);
        let without = small_allocator(&probe).heap_budgets();
        assert!(!without.is_empty());
        assert!(without
            .iter()
            .all(|heap| heap.size > 0 && heap.budget.is_none()));
        probe.finish();
        if !budget {
            return skip(TEST, &"VK_EXT_memory_budget is unavailable");
        }
        let request = DeviceRequest {
            extensions: vec![ash::ext::memory_budget::NAME],
            ..DeviceRequest::default()
        };
        let Some(test) = test_device_with(TEST, &request) else {
            return;
        };
        let heaps = small_allocator(&test).heap_budgets();
        assert!(heaps.iter().all(|heap| heap.budget.is_some_and(|b| b > 0)));
        test.finish();
    }
}
