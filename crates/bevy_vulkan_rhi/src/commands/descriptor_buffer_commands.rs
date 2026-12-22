//! Recording descriptor heap binds and set offsets for
//! `VK_EXT_descriptor_buffer`.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::descriptor_commands::layouts_from;
use super::queue_rules::SHADERS;
use super::recorder::CommandRecorder;
use super::CommandError;
use crate::descriptor::buffer::{DescriptorBufferSet, DescriptorHeap};
use crate::descriptor::{same_layout, DescriptorError, PipelineLayout, SetBacking};
use crate::error::VulkanError;

impl CommandRecorder<'_> {
    /// Binds `heaps`, replacing those bound before. Set offsets name the
    /// heaps bound when they are recorded.
    pub fn bind_descriptor_heaps(
        &mut self,
        heaps: &[&Arc<DescriptorHeap>],
    ) -> Result<(), VulkanError> {
        self.require_queue(SHADERS)?;
        let functions = self.descriptor_buffer_fns()?;
        for heap in heaps {
            self.require_own_buffer(heap.buffer())?;
        }
        let first = heaps
            .first()
            .ok_or(DescriptorError::Invalid("bind at least one heap"))?;
        let kinds: Vec<_> = heaps.iter().map(|heap| heap.kind()).collect();
        first.limits().check_binds(&kinds)?;
        let infos: Vec<_> = heaps
            .iter()
            .map(|heap| {
                vk::DescriptorBufferBindingInfoEXT::default()
                    .address(heap.address())
                    .usage(heap.kind().usage())
            })
            .collect();
        // SAFETY: the extension and feature are on, the heaps' usages match
        // their kinds, and the count was checked against the limits.
        unsafe { functions.cmd_bind_descriptor_buffers(self.raw(), &infos) };
        self.descriptor_heaps = heaps.iter().map(|heap| Arc::clone(heap)).collect();
        for heap in heaps {
            self.retain((*heap).clone());
        }
        Ok(())
    }

    /// Points `layout`'s sets from `first_set` at `sets`, whose heaps must
    /// be bound.
    pub fn set_descriptor_buffer_offsets(
        &mut self,
        bind_point: vk::PipelineBindPoint,
        layout: &Arc<PipelineLayout>,
        first_set: u32,
        sets: &[&Arc<DescriptorBufferSet>],
    ) -> Result<(), VulkanError> {
        self.require_bind_point(bind_point)?;
        let functions = self.descriptor_buffer_fns()?;
        layout.require_on(self.device_shared())?;
        let expected = layouts_from(layout, first_set, sets.len())?;
        if sets
            .iter()
            .zip(expected)
            .any(|(set, expected)| !same_layout(set.layout(), expected))
        {
            return Err(DescriptorError::Invalid(
                "a set's layout doesn't match the pipeline layout",
            )
            .into());
        }
        let indices = sets
            .iter()
            .map(|set| self.heap_index(set.heap()))
            .collect::<Result<Vec<_>, _>>()?;
        let offsets: Vec<_> = sets.iter().map(|set| set.offset()).collect();
        // SAFETY: each index names a bound heap holding the set at its
        // offset, and the sets match the layout.
        unsafe {
            functions.cmd_set_descriptor_buffer_offsets(
                self.raw(),
                bind_point,
                layout.raw(),
                first_set,
                &indices,
                &offsets,
            );
        }
        self.retain(layout.clone());
        for set in sets {
            for buffer in set.buffers() {
                self.track_buffer(&buffer);
            }
            self.retain((*set).clone());
        }
        Ok(())
    }

    /// Binds the samplers embedded in `layout`'s set `set`.
    pub fn bind_embedded_samplers(
        &mut self,
        bind_point: vk::PipelineBindPoint,
        layout: &Arc<PipelineLayout>,
        set: u32,
    ) -> Result<(), VulkanError> {
        self.require_bind_point(bind_point)?;
        let functions = self.descriptor_buffer_fns()?;
        layout.require_on(self.device_shared())?;
        let embedded = layout
            .set_layouts()
            .get(set as usize)
            .is_some_and(|l| l.desc().backing == SetBacking::EmbeddedSamplers);
        if !embedded {
            return Err(DescriptorError::Invalid(
                "the set isn't an embedded sampler set of the layout",
            )
            .into());
        }
        // SAFETY: the set holds embedded samplers, so it needs no heap.
        unsafe {
            functions.cmd_bind_descriptor_buffer_embedded_samplers(
                self.raw(),
                bind_point,
                layout.raw(),
                set,
            );
        }
        self.retain(layout.clone());
        Ok(())
    }

    fn heap_index(&self, heap: &Arc<DescriptorHeap>) -> Result<u32, DescriptorError> {
        self.descriptor_heaps
            .iter()
            .position(|bound| Arc::ptr_eq(bound, heap))
            .and_then(|index| u32::try_from(index).ok())
            .ok_or(DescriptorError::Invalid("bind the set's heap first"))
    }

    fn descriptor_buffer_fns(&self) -> Result<&ash::ext::descriptor_buffer::Device, CommandError> {
        self.device_shared()
            .descriptor_buffer()
            .ok_or(CommandError::NeedsExtension("VK_EXT_descriptor_buffer"))
    }
}
