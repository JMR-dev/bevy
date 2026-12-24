//! What a sparse bind names: ranges of sparse buffers and images, and the
//! memory pages bound to them or `None` to unbind.

use alloc::sync::Arc;

use ash::vk;

use crate::buffer::Buffer;
use crate::image::Image;
use crate::memory::MemoryBlock;

/// Pages of a block from [`SparseMemory::allocate`](super::SparseMemory::allocate),
/// starting `offset` bytes into it.
#[derive(Clone, Copy, Debug)]
pub struct PageMemory<'a> {
    /// The block.
    pub block: &'a Arc<MemoryBlock>,
    /// Where in the block the pages start; a whole number of pages.
    pub offset: u64,
}

/// A byte range of a sparse buffer, or of an image bound opaquely.
#[derive(Clone, Copy, Debug)]
pub struct RangeBind<'a> {
    /// Where the range starts; a whole number of pages.
    pub offset: u64,
    /// How long it is; whole pages, or up to the resource's end.
    pub size: u64,
    /// The memory to bind, or `None` to unbind.
    pub memory: Option<PageMemory<'a>>,
    /// Whether the range is in the mip tail of an image's metadata aspect. It
    /// can span layers only if their mip tails adjoin.
    pub metadata: bool,
}

impl<'a> RangeBind<'a> {
    /// Binds `size` bytes at `offset` to `memory`.
    pub fn new(offset: u64, size: u64, memory: PageMemory<'a>) -> Self {
        Self {
            offset,
            size,
            memory: Some(memory),
            metadata: false,
        }
    }

    /// Unbinds `size` bytes at `offset`.
    pub fn unbind(offset: u64, size: u64) -> Self {
        Self {
            offset,
            size,
            memory: None,
            metadata: false,
        }
    }
}

/// A region of one subresource of a sparse resident image, in whole
/// blocks or up to the mip level's edge.
#[derive(Clone, Copy, Debug)]
pub struct BlockBind<'a> {
    /// The aspect, mip level and array layer.
    pub subresource: vk::ImageSubresource,
    /// Where the region starts, on a block.
    pub offset: vk::Offset3D,
    /// The region's size.
    pub extent: vk::Extent3D,
    /// The memory to bind, or `None` to unbind.
    pub memory: Option<PageMemory<'a>>,
}

/// Everything one sparse bind operation binds.
#[derive(Clone, Copy, Debug, Default)]
pub struct SparseBinds<'a> {
    /// Ranges of sparse buffers.
    pub buffers: &'a [(&'a Arc<Buffer>, &'a [RangeBind<'a>])],
    /// Ranges of sparse images bound opaquely: images bound whole, and
    /// the mip tails and metadata of resident images.
    pub opaque: &'a [(&'a Arc<Image>, &'a [RangeBind<'a>])],
    /// Block regions of sparse resident images.
    pub images: &'a [(&'a Arc<Image>, &'a [BlockBind<'a>])],
}
