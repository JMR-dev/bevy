//! Device memory: suballocation through gpu-allocator, and a raw path for
//! allocations it can't make.

#[expect(
    unsafe_code,
    reason = "reads what gpu-allocator knows of its allocations"
)]
mod block;
#[expect(unsafe_code, reason = "queries heap sizes and budgets")]
mod budget;
#[cfg(test)]
mod device_tests;
#[expect(unsafe_code, reason = "copies to and from mapped memory")]
mod mapping;
mod placement;
#[expect(unsafe_code, reason = "allocates, maps and frees device memory")]
mod raw;
#[expect(unsafe_code, reason = "queries resources' memory requirements")]
mod requirements;
mod retry;

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;
use gpu_allocator::vulkan::{
    AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc,
};
use gpu_allocator::{AllocationSizes, AllocatorDebugSettings};

use self::block::check_priority_range;
pub(crate) use self::block::HostAccess;
pub use self::block::MemoryBlock;
pub use self::budget::HeapBudget;
pub use self::mapping::HostMapping;
pub use self::placement::{
    atom_range, choose_placement, find_memory_type, DedicatedRequirements, MemoryUsage, Placement,
    PlacementInput,
};
pub(crate) use self::raw::{RawExternal, RawOptions};
pub use self::requirements::ResourceRequirements;
use crate::device::DeviceShared;
use crate::error::VulkanError;

/// Block sizes and the dedicated-allocation threshold.
#[derive(Clone, Copy, Debug)]
pub struct AllocatorConfig {
    /// Size of device-local blocks in the general allocator.
    pub device_block_size: u64,
    /// Size of host-visible blocks in the general allocator.
    pub host_block_size: u64,
    /// Size of all blocks in the transient allocator.
    pub transient_block_size: u64,
    /// Allocations at or above this size get memory of their own.
    pub dedicated_threshold: u64,
}

impl Default for AllocatorConfig {
    fn default() -> Self {
        Self {
            device_block_size: 256 << 20,
            host_block_size: 64 << 20,
            transient_block_size: 16 << 20,
            dedicated_threshold: 64 << 20,
        }
    }
}

/// How long an allocation is expected to live. Short-lived allocations get
/// their own blocks so they don't fragment the long-lived ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lifetime {
    /// Lives for many frames.
    #[default]
    General,
    /// Lives for a frame or so, like staging data.
    Transient,
}

/// Memory-related failures that aren't a failed Vulkan call.
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    /// gpu-allocator couldn't allocate.
    #[error("gpu-allocator: {0}")]
    Allocator(#[from] gpu_allocator::AllocationError),
    /// A buffer of no bytes was asked for.
    #[error("a buffer holds at least one byte")]
    EmptyBuffer,
    /// No memory type allowed by the resource has the required flags.
    #[error("no memory type with {0:?} fits the resource")]
    NoMemoryType(vk::MemoryPropertyFlags),
    /// The memory is mapped through a live [`HostMapping`], so it can't be
    /// mapped again or used by a new submission.
    #[error("the memory is already mapped")]
    AlreadyMapped,
    /// The memory isn't host visible.
    #[error("the memory is not host visible")]
    NotHostVisible,
    /// A host access fell outside the mapped range.
    #[error("bytes {offset}..{offset}+{len} are outside the {size}-byte mapping")]
    OutOfRange {
        /// Start of the access.
        offset: u64,
        /// Length of the access.
        len: u64,
        /// Size of the mapping.
        size: u64,
    },
    /// The resource lacks a usage flag the call needs.
    #[error("the resource was not created with {0}")]
    MissingUsage(&'static str),
    /// The device wasn't created with a feature the resource needs.
    #[error("this needs {0} enabled")]
    FeatureNotEnabled(&'static str),
    /// A memory priority outside 0 to 1.
    #[error("memory priority {0} is not between 0 and 1")]
    InvalidPriority(f32),
    /// The block shares its `VkDeviceMemory` with other resources.
    #[error("the memory is shared with other resources")]
    SharedMemory,
    /// A submission that uses the memory hasn't finished.
    #[error("a submission that uses the memory has not finished")]
    InUseByGpu,
}

/// The resource an allocation is for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum MemoryTarget {
    /// A buffer; its memory is linear.
    Buffer(vk::Buffer),
    /// An optimally tiled image.
    Image(vk::Image),
    /// Pages for sparse resources, never dedicated to one of them; linear
    /// when the pages are for buffers.
    Sparse { linear: bool },
    /// A video session's memory binding, which a session binds itself.
    VideoSession,
}

impl MemoryTarget {
    /// Whether the memory holds linear data: buffers, or pages for them.
    fn is_linear(self) -> bool {
        match self {
            Self::Buffer(_) => true,
            Self::Image(_) | Self::VideoSession => false,
            Self::Sparse { linear } => linear,
        }
    }
}

/// What to allocate memory for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AllocationRequest<'a> {
    pub name: &'a str,
    pub requirements: vk::MemoryRequirements,
    pub dedicated: DedicatedRequirements,
    pub usage: MemoryUsage,
    pub lifetime: Lifetime,
    pub priority: Option<f32>,
    /// The resource the memory is for, for dedicated allocations.
    pub target: MemoryTarget,
    pub device_address: bool,
}

impl AllocationRequest<'_> {
    /// Refuses a priority out of range, even where it would be ignored.
    fn check_priority(&self) -> Result<(), MemoryError> {
        self.priority.map_or(Ok(()), check_priority_range)
    }
}

/// Allocates device memory for one device.
pub struct MemoryAllocator {
    general: Mutex<Allocator>,
    transient: Mutex<Allocator>,
    config: AllocatorConfig,
    memory_types: Vec<vk::MemoryPropertyFlags>,
    non_coherent_atom: u64,
    priority_enabled: bool,
    /// Last, so the allocators free their blocks before the device can go.
    device: Arc<DeviceShared>,
}

impl MemoryAllocator {
    /// Creates the general and transient allocators for `device`.
    #[expect(unsafe_code, reason = "queries the physical device's memory")]
    pub fn new(
        device: &Arc<DeviceShared>,
        config: AllocatorConfig,
    ) -> Result<Arc<Self>, VulkanError> {
        let general = create_allocator(
            device,
            AllocationSizes::new(config.device_block_size, config.host_block_size),
        )?;
        let transient = create_allocator(
            device,
            AllocationSizes::new(config.transient_block_size, config.transient_block_size),
        )?;
        let instance = &device.instance.instance;
        // SAFETY: the physical device belongs to this instance.
        let (memory, limits) = unsafe {
            (
                instance.get_physical_device_memory_properties(device.physical_device),
                instance
                    .get_physical_device_properties(device.physical_device)
                    .limits,
            )
        };
        let memory_types = memory
            .memory_types_as_slice()
            .iter()
            .map(|t| t.property_flags)
            .collect();
        Ok(Arc::new(Self {
            general: Mutex::new(general),
            transient: Mutex::new(transient),
            config,
            memory_types,
            non_coherent_atom: limits.non_coherent_atom_size,
            priority_enabled: memory_priority_enabled(device),
            device: device.clone(),
        }))
    }

    /// The device this allocator serves.
    pub fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// Allocates memory where [`choose_placement`] puts it. When memory runs
    /// out, releases finished submissions on every queue timeline and tries
    /// once more.
    pub(crate) fn allocate(
        self: &Arc<Self>,
        request: &AllocationRequest<'_>,
    ) -> Result<MemoryBlock, VulkanError> {
        request.check_priority()?;
        retry::retry_after_release(
            || self.allocate_once(request),
            || {
                self.device.release_finished();
                true
            },
        )
    }

    /// Allocates memory of its own for `request`'s resource, exporting or
    /// importing an external handle as `external` says. A priority is
    /// chained only when the device enabled memory priorities. Retries once
    /// after releasing finished work, as [`Self::allocate`] does, unless the
    /// first try used up the descriptor to import.
    pub(crate) fn allocate_external(
        self: &Arc<Self>,
        request: &AllocationRequest<'_>,
        external: RawExternal<'_>,
    ) -> Result<MemoryBlock, VulkanError> {
        request.check_priority()?;
        let options = RawOptions {
            priority: request.priority.filter(|_| self.priority_enabled),
            external,
        };
        retry::retry_after_release(
            || {
                let raw = raw::allocate(self, request, &options)?;
                Ok(MemoryBlock::raw(self.clone(), raw, request))
            },
            || {
                let retry = !external.is_spent();
                if retry {
                    self.device.release_finished();
                }
                retry
            },
        )
    }

    /// One allocation attempt. The allocator lock lasts one statement, so
    /// releasing memory after a failure can take it again.
    fn allocate_once(
        self: &Arc<Self>,
        request: &AllocationRequest<'_>,
    ) -> Result<MemoryBlock, VulkanError> {
        let placement = choose_placement(&PlacementInput {
            usage: request.usage,
            size: request.requirements.size,
            dedicated: request.dedicated,
            priority: request.priority,
            priority_enabled: self.priority_enabled,
            dedicated_threshold: self.config.dedicated_threshold,
        });
        let scheme = match placement {
            Placement::RawDedicated { priority } => {
                let options = RawOptions {
                    priority,
                    external: RawExternal::None,
                };
                let raw = raw::allocate(self, request, &options)?;
                return Ok(MemoryBlock::raw(self.clone(), raw, request));
            }
            Placement::Dedicated => match request.target {
                MemoryTarget::Buffer(buffer) => AllocationScheme::DedicatedBuffer(buffer),
                MemoryTarget::Image(image) => AllocationScheme::DedicatedImage(image),
                MemoryTarget::Sparse { .. } | MemoryTarget::VideoSession => {
                    AllocationScheme::GpuAllocatorManaged
                }
            },
            Placement::Suballocated => AllocationScheme::GpuAllocatorManaged,
        };
        let mut requirements = request.requirements;
        if request.usage.is_host_visible() {
            // Whole atoms, so a flush rounded to them stays in the memory.
            requirements.size = requirements.size.next_multiple_of(self.non_coherent_atom);
        }
        let allocation = self
            .allocator(request.lifetime)
            .allocate(&AllocationCreateDesc {
                name: request.name,
                requirements,
                location: request.usage.location(),
                linear: request.target.is_linear(),
                allocation_scheme: scheme,
            })
            .map_err(MemoryError::from)?;
        Ok(MemoryBlock::managed(self.clone(), allocation, request))
    }

    fn allocator(&self, lifetime: Lifetime) -> MutexGuard<'_, Allocator> {
        let allocator = match lifetime {
            Lifetime::General => &self.general,
            Lifetime::Transient => &self.transient,
        };
        // A panic mid-call leaves gpu-allocator's bookkeeping as it was before
        // the call or after it; both are usable.
        allocator.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl core::fmt::Debug for MemoryAllocator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MemoryAllocator")
            .field("config", &self.config)
            .field("device", &self.device.name)
            .finish_non_exhaustive()
    }
}

fn create_allocator(
    device: &DeviceShared,
    sizes: AllocationSizes,
) -> Result<Allocator, VulkanError> {
    let allocator = Allocator::new(&AllocatorCreateDesc {
        instance: device.instance.instance.clone(),
        device: device.device.clone(),
        physical_device: device.physical_device,
        debug_settings: AllocatorDebugSettings::default(),
        buffer_device_address: buffer_device_address_enabled(device),
        allocation_sizes: sizes,
    })
    .map_err(MemoryError::from)?;
    Ok(allocator)
}

/// Whether buffers and their memory can have GPU addresses.
pub(crate) fn buffer_device_address_enabled(device: &DeviceShared) -> bool {
    let features = device.enabled_features();
    let core = features
        .get::<vk::PhysicalDeviceVulkan12Features>()
        .is_some_and(|f| f.buffer_device_address == vk::TRUE);
    let separate = features
        .get::<vk::PhysicalDeviceBufferDeviceAddressFeatures>()
        .is_some_and(|f| f.buffer_device_address == vk::TRUE);
    core || separate
}

fn memory_priority_enabled(device: &DeviceShared) -> bool {
    device
        .enabled_features()
        .get::<vk::PhysicalDeviceMemoryPriorityFeaturesEXT>()
        .is_some_and(|f| f.memory_priority == vk::TRUE)
}
