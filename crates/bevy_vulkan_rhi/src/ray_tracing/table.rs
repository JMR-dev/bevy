//! A shader binding table in a host-written buffer, filled from a ray
//! tracing pipeline's group handles.

use alloc::sync::Arc;

use ash::vk;

use super::table_rules::check_table_groups;
use super::{ray_tracing_limits, SbtGroups, SbtLayout, SbtLimits, SbtRegionKind};
use crate::buffer::{Buffer, BufferDesc};
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryAllocator, MemoryUsage};
use crate::pipeline::Pipeline;

/// A pipeline's shader binding table, which keeps the pipeline alive.
#[derive(Debug)]
pub struct ShaderBindingTable {
    buffer: Arc<Buffer>,
    /// Bytes from the buffer's start to the table's aligned start.
    offset: u64,
    layout: SbtLayout,
    limits: SbtLimits,
    pipeline: Arc<Pipeline>,
}

impl ShaderBindingTable {
    /// A table of `groups` of `pipeline`, each record with room for
    /// `data` bytes after its handle. Each region takes only groups of its
    /// kind.
    pub fn new(
        allocator: &Arc<MemoryAllocator>,
        name: &str,
        pipeline: &Arc<Pipeline>,
        (groups, data): (&SbtGroups<'_>, u32),
    ) -> Result<Arc<Self>, VulkanError> {
        pipeline.require_on(allocator.device())?;
        let limits = ray_tracing_limits(allocator.device())?.sbt;
        check_table_groups(groups, pipeline.ray_tracing_groups())?;
        let layout = SbtLayout::new(&limits, groups, data)?;
        let handles = pipeline.group_handles(0, pipeline.group_count())?;
        let bytes = layout.fill(groups, &handles)?;
        let base = u64::from(limits.base_alignment);
        let desc = BufferDesc {
            name,
            size: layout.size + base,
            usage: vk::BufferUsageFlags::SHADER_BINDING_TABLE_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            memory: MemoryUsage::Upload,
            lifetime: Lifetime::General,
            priority: None,
        };
        let buffer = Buffer::new(allocator, &desc)?;
        let address = buffer.device_address()?;
        let offset = address.next_multiple_of(base) - address;
        buffer.map()?.write(offset, &bytes)?;
        Ok(Arc::new(Self {
            buffer,
            offset,
            layout,
            limits,
            pipeline: pipeline.clone(),
        }))
    }

    /// Writes `data` after the handle of record `index` of `kind`, while no
    /// submission uses the table.
    pub fn write_data(
        &self,
        kind: SbtRegionKind,
        index: u32,
        data: &[u8],
    ) -> Result<(), VulkanError> {
        let start = self.layout.data_offset(kind, index, data.len())?;
        self.buffer.map()?.write(self.offset + start, data)?;
        Ok(())
    }

    /// The regions a trace reads: ray generation, miss, hit and callable.
    pub fn regions(&self) -> Result<[vk::StridedDeviceAddressRegionKHR; 4], VulkanError> {
        let base = self.buffer.device_address()? + self.offset;
        Ok(self.layout.regions(base, &self.limits)?)
    }

    /// Where the records sit.
    pub fn layout(&self) -> &SbtLayout {
        &self.layout
    }

    /// The pipeline whose handles fill it.
    pub fn pipeline(&self) -> &Arc<Pipeline> {
        &self.pipeline
    }

    /// The buffer holding it. Whoever has it can map it and overwrite the
    /// handles, so it stays in this crate.
    ///
    /// ```compile_fail,E0624
    /// # fn overwrite(table: &bevy_vulkan_rhi::ray_tracing::ShaderBindingTable) {
    /// table.buffer().map();
    /// # }
    /// ```
    pub(crate) fn buffer(&self) -> &Arc<Buffer> {
        &self.buffer
    }
}
