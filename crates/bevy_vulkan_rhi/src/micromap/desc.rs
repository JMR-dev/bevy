//! What a micromap build reads and writes, and what attaching a micromap
//! to a structure's triangles names.

use alloc::sync::Arc;

use ash::vk;

use super::{Micromap, MicromapTriangle};
use crate::accel::BufferSlice;

/// One micromap build.
#[derive(Clone, Copy, Debug)]
pub struct MicromapBuildDesc<'a> {
    /// The micromap built.
    pub destination: &'a Arc<Micromap>,
    /// Build flags, such as `PREFER_FAST_TRACE` or `ALLOW_COMPACTION`.
    pub flags: vk::BuildMicromapFlagsEXT,
    /// The triangles, as `triangle_array` holds them packed.
    pub triangles: &'a [MicromapTriangle],
    /// The opacity data the triangles' offsets point into; 256-byte
    /// aligned, with `MICROMAP_BUILD_INPUT_READ_ONLY` usage.
    pub data: BufferSlice<'a>,
    /// The packed triangles, from [`triangle_bytes`](super::triangle_bytes);
    /// aligned and used like `data`.
    pub triangle_array: BufferSlice<'a>,
    /// Scratch memory, made with `STORAGE_BUFFER` usage.
    pub scratch: BufferSlice<'a>,
}

/// A built micromap attached to a structure's triangles, each taking its
/// opacity from the micromap triangle its index names.
#[derive(Clone, Copy, Debug)]
pub struct AttachedMicromap<'a> {
    /// The micromap, built before the structure.
    pub micromap: &'a Arc<Micromap>,
    /// One index per structure triangle, from
    /// [`index_bytes`](super::index_bytes), read as `UINT32`; `None` maps
    /// triangle `i` to micromap triangle `base_triangle + i`.
    pub indices: Option<BufferSlice<'a>>,
    /// Added to every index.
    pub base_triangle: u32,
    /// How many structure triangles name each micromap format and level,
    /// from [`attached_usage_counts`](super::attached_usage_counts).
    pub usage_counts: &'a [vk::MicromapUsageEXT],
}
