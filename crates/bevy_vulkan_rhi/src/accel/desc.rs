//! What an acceleration structure build reads: geometries in buffers, and
//! the structure, mode and scratch memory of the build.

use alloc::sync::Arc;

use ash::vk;

use super::{AccelError, AccelerationStructure, Shape};
use crate::buffer::Buffer;
use crate::error::VulkanError;
use crate::micromap::AttachedMicromap;

/// Bytes of a buffer from `offset` on, read or written by address.
#[derive(Clone, Copy, Debug)]
pub struct BufferSlice<'a> {
    /// The buffer, made with `SHADER_DEVICE_ADDRESS` usage.
    pub buffer: &'a Arc<Buffer>,
    /// Where the bytes start.
    pub offset: u64,
}

impl<'a> BufferSlice<'a> {
    /// The whole of `buffer`.
    pub fn whole(buffer: &'a Arc<Buffer>) -> Self {
        Self { buffer, offset: 0 }
    }

    /// The device address the slice starts at, which isn't past the buffer.
    pub(crate) fn address(&self) -> Result<vk::DeviceAddress, VulkanError> {
        if self.offset > self.buffer.size() {
            return Err(AccelError::Invalid("a buffer slice starts by its buffer's end").into());
        }
        Ok(self.buffer.device_address()? + self.offset)
    }

    /// The bytes from the offset to the buffer's end.
    pub(crate) fn len(&self) -> u64 {
        self.buffer.size().saturating_sub(self.offset)
    }
}

/// Indexed triangles' index buffer and type.
#[derive(Clone, Copy, Debug)]
pub struct Indices<'a> {
    /// The indices.
    pub slice: BufferSlice<'a>,
    /// `UINT16` or `UINT32`.
    pub index_type: vk::IndexType,
}

/// Triangles, indexed or not.
#[derive(Clone, Copy, Debug)]
pub struct Triangles<'a> {
    /// The vertex positions.
    pub vertices: BufferSlice<'a>,
    /// The positions' format, such as `R32G32B32_SFLOAT`.
    pub format: vk::Format,
    /// Bytes from one position to the next.
    pub stride: u64,
    /// The highest vertex index used.
    pub max_vertex: u32,
    /// The indices, or `None` for consecutive vertices.
    pub indices: Option<Indices<'a>>,
    /// A row-major 3x4 transform, or `None` for the identity.
    pub transform: Option<BufferSlice<'a>>,
    /// How many triangles.
    pub count: u32,
    /// Opacity and any-hit flags.
    pub flags: vk::GeometryFlagsKHR,
    /// An opacity micromap the triangles take finer opacity from.
    pub micromap: Option<AttachedMicromap<'a>>,
}

/// One geometry of a build.
#[derive(Clone, Copy, Debug)]
pub enum Geometry<'a> {
    /// Triangles.
    Triangles(Triangles<'a>),
    /// Axis-aligned boxes, as six floats each.
    Aabbs {
        /// The boxes.
        boxes: BufferSlice<'a>,
        /// Bytes from one box to the next.
        stride: u64,
        /// How many boxes.
        count: u32,
        /// Opacity and any-hit flags.
        flags: vk::GeometryFlagsKHR,
    },
    /// Packed instances of bottom levels.
    Instances {
        /// The instances, from [`instance`](super::instance).
        instances: BufferSlice<'a>,
        /// How many instances.
        count: u32,
        /// Opacity and any-hit flags.
        flags: vk::GeometryFlagsKHR,
    },
}

impl Geometry<'_> {
    /// The geometry's kind and primitive count.
    pub fn shape(&self) -> Shape {
        match *self {
            Self::Triangles(triangles) => Shape::Triangles(triangles.count),
            Self::Aabbs { count, .. } => Shape::Aabbs(count),
            Self::Instances { count, .. } => Shape::Instances(count),
        }
    }

    /// The input slices the geometry reads.
    pub(crate) fn inputs(&self) -> impl Iterator<Item = BufferSlice<'_>> {
        let inputs = match *self {
            Self::Triangles(triangles) => [
                Some(triangles.vertices),
                triangles.indices.map(|indices| indices.slice),
                triangles.transform,
                triangles.micromap.and_then(|attached| attached.indices),
            ],
            Self::Aabbs { boxes, .. } => [Some(boxes), None, None, None],
            Self::Instances { instances, .. } => [Some(instances), None, None, None],
        };
        inputs.into_iter().flatten()
    }
}

/// Whether a build starts fresh or updates a built structure.
#[derive(Clone, Copy, Debug)]
pub enum BuildMode<'a> {
    /// Builds from nothing.
    Build,
    /// Updates `source`, built with `ALLOW_UPDATE`, into the destination;
    /// the two may be the same structure.
    Update {
        /// The structure updated.
        source: &'a Arc<AccelerationStructure>,
    },
}

impl<'a> BuildMode<'a> {
    /// The structure an update starts from; `None` for a fresh build.
    pub(crate) fn source(self) -> Option<&'a Arc<AccelerationStructure>> {
        match self {
            Self::Build => None,
            Self::Update { source } => Some(source),
        }
    }
}

/// One acceleration structure build.
#[derive(Clone, Copy, Debug)]
pub struct BuildDesc<'a> {
    /// The structure built.
    pub destination: &'a Arc<AccelerationStructure>,
    /// Fresh or an update.
    pub mode: BuildMode<'a>,
    /// Build flags, such as `PREFER_FAST_TRACE` or `ALLOW_COMPACTION`.
    pub flags: vk::BuildAccelerationStructureFlagsKHR,
    /// The geometries; one of instances for a top level.
    pub geometries: &'a [Geometry<'a>],
    /// Scratch memory, made with `STORAGE_BUFFER` usage.
    pub scratch: BufferSlice<'a>,
    /// For a top level, all the bottom levels its instances name, which it
    /// keeps alive until a later build without them has finished; empty for
    /// a bottom level. An update that names none keeps those of its source.
    pub bottom_levels: &'a [&'a Arc<AccelerationStructure>],
}
