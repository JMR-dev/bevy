//! A buffer's or image's memory: one block bound when it is made, or
//! sparse pages bound later on a queue.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::{Mutex, PoisonError};

use ash::vk;

use super::space::ReservedSpace;
use super::{SparseError, SparseKind, SparseUse};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::memory::{
    AllocationRequest, DedicatedRequirements, Lifetime, MemoryAllocator, MemoryBlock, MemoryTarget,
    MemoryUsage,
};

/// Where a resource's memory comes from.
#[derive(Debug)]
pub(crate) enum Backing {
    /// One block, bound when the resource was made.
    Bound(MemoryBlock),
    /// Pages bound on a queue, any number of times.
    Sparse(SparseMemory),
}

impl Backing {
    /// The device the resource belongs to.
    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        match self {
            Self::Bound(block) => block.device(),
            Self::Sparse(sparse) => &sparse.device,
        }
    }

    /// The bound block, or `None` for a sparse resource.
    pub(crate) fn block(&self) -> Option<&MemoryBlock> {
        match self {
            Self::Bound(block) => Some(block),
            Self::Sparse(_) => None,
        }
    }

    /// The bound block, refusing a sparse resource.
    pub(crate) fn bound(&self) -> Result<&MemoryBlock, VulkanError> {
        self.block().ok_or_else(|| {
            SparseError::Invalid("a sparse resource has no memory of its own").into()
        })
    }

    /// The sparse pages' state, or `None` for a resource bound whole.
    pub(crate) fn sparse(&self) -> Option<&SparseMemory> {
        match self {
            Self::Bound(_) => None,
            Self::Sparse(sparse) => Some(sparse),
        }
    }
}

/// What a sparse resource's pages need, and the memory bound to it so far.
#[derive(Debug)]
pub struct SparseMemory {
    use_: SparseUse,
    requirements: vk::MemoryRequirements,
    image: Vec<vk::SparseImageMemoryRequirements>,
    /// Whether the pages are for a buffer.
    pub(super) linear: bool,
    /// Every block ever bound, kept until the resource is destroyed, since
    /// a bind on the queue can't tell when an older one stops being used.
    kept: Mutex<Vec<Arc<MemoryBlock>>>,
    /// Given back after the resource is destroyed.
    _space: ReservedSpace,
    device: Arc<DeviceShared>,
}

impl SparseMemory {
    pub(crate) fn new(
        device: &Arc<DeviceShared>,
        (kind, use_): (SparseKind, SparseUse),
        (requirements, space): (vk::MemoryRequirements, ReservedSpace),
        image: Vec<vk::SparseImageMemoryRequirements>,
    ) -> Self {
        Self {
            use_,
            requirements,
            linear: kind == SparseKind::Buffer,
            image,
            kept: Mutex::new(Vec::new()),
            _space: space,
            device: device.clone(),
        }
    }

    /// How the resource uses sparse memory.
    pub fn sparse_use(&self) -> SparseUse {
        self.use_
    }

    /// The bytes one page binds, and what memory offsets align to.
    pub fn page_size(&self) -> u64 {
        self.requirements.alignment
    }

    /// The bytes the whole resource binds.
    pub fn size(&self) -> u64 {
        self.requirements.size
    }

    /// For an image, each aspect's block shape and mip tail.
    pub fn image_requirements(&self) -> &[vk::SparseImageMemoryRequirements] {
        &self.image
    }

    /// Allocates `pages` pages of device-local memory the resource can bind.
    pub fn allocate(
        &self,
        allocator: &Arc<MemoryAllocator>,
        name: &str,
        pages: u64,
    ) -> Result<Arc<MemoryBlock>, VulkanError> {
        if pages == 0 {
            return Err(SparseError::Invalid("an allocation of no pages").into());
        }
        let requirements = vk::MemoryRequirements {
            size: pages.saturating_mul(self.page_size()),
            ..self.requirements
        };
        let block = allocator.allocate(&AllocationRequest {
            name,
            requirements,
            dedicated: DedicatedRequirements::default(),
            usage: MemoryUsage::DeviceLocal,
            lifetime: Lifetime::General,
            priority: None,
            target: MemoryTarget::Sparse {
                linear: self.linear,
            },
            device_address: false,
        })?;
        Ok(Arc::new(block))
    }

    /// Keeps `block` until the resource is destroyed.
    pub(crate) fn keep(&self, block: &Arc<MemoryBlock>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if !kept.iter().any(|known| Arc::ptr_eq(known, block)) {
            kept.push(block.clone());
        }
    }
}
