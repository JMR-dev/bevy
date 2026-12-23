//! Preprocessing and executing NVIDIA's device-generated commands.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::indirect_rules::check_args;
use super::mesh_rules::{check_vertex_draw_stages, mesh_draw_stages};
use super::{CommandError, CommandRecorder};
use crate::buffer::Buffer;
use crate::device::extension_properties;
use crate::error::VulkanError;
use crate::generated_commands::{generated_fns, GeneratedCommands, IndirectCommandsLayout};
use crate::pipeline::Pipeline;

type Properties<'a> = vk::PhysicalDeviceDeviceGeneratedCommandsPropertiesNV<'a>;

impl CommandRecorder<'_> {
    /// Builds `commands` into their preprocess memory, outside rendering,
    /// for a later [`Self::execute_generated_commands`] with
    /// `preprocessed` set. The layout needs explicit preprocessing. Order
    /// the inputs' writes before it as
    /// [`crate::barrier::Access::CommandPreprocessRead`], and the
    /// execution after it as [`crate::barrier::Access::IndirectBuffer`].
    ///
    /// # Safety
    ///
    /// The inputs are written and hold valid tokens for every sequence,
    /// and the state the execution will use is bound as it will be then.
    pub unsafe fn preprocess_generated_commands(
        &mut self,
        commands: &GeneratedCommands<'_>,
    ) -> Result<(), VulkanError> {
        let fns = generated_fns(self.device_shared())?;
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("preprocessing generated commands").into());
        }
        require_explicit(commands)?;
        self.check_generated(commands)?;
        let streams = raw_streams(commands);
        let info = raw_info(commands, &streams);
        // SAFETY: the extension is on and the inputs checked; the caller
        // vouches for their contents.
        unsafe { (fns.cmd_preprocess_generated_commands_nv)(self.raw(), &info) };
        self.retain_generated(commands);
        Ok(())
    }

    /// Runs `commands`: graphics layouts inside rendering, as draws, and
    /// compute layouts outside it. With `preprocessed`, the commands were
    /// built by [`Self::preprocess_generated_commands`] from the same
    /// inputs. Order the inputs' writes before it as
    /// [`crate::barrier::Access::IndirectBuffer`].
    ///
    /// # Safety
    ///
    /// The commands' pipeline is the one bound, with every state its
    /// sequences read and, for mesh draws, a mesh shader of the token's
    /// extension, and the inputs hold valid tokens for every
    /// sequence; anything they name by address is alive and in bounds.
    pub unsafe fn execute_generated_commands(
        &mut self,
        commands: &GeneratedCommands<'_>,
        preprocessed: bool,
    ) -> Result<(), VulkanError> {
        let fns = generated_fns(self.device_shared())?;
        self.check_generated_scope(commands.layout)?;
        if preprocessed {
            require_explicit(commands)?;
        }
        self.check_generated(commands)?;
        let streams = raw_streams(commands);
        let info = raw_info(commands, &streams);
        // SAFETY: the extension is on, the inputs checked and the scope
        // right for the bind point; the caller vouches for the rest.
        unsafe {
            (fns.cmd_execute_generated_commands_nv)(
                self.raw(),
                vk::Bool32::from(preprocessed),
                &info,
            );
        }
        self.retain_generated(commands);
        Ok(())
    }

    /// Binds `pipeline` with shader group `group` drawing, as
    /// [`Self::bind_pipeline`] does; group 0 is its own stages.
    pub fn bind_pipeline_shader_group(
        &mut self,
        pipeline: &Arc<Pipeline>,
        group: u32,
    ) -> Result<(), VulkanError> {
        let bind_group = generated_fns(self.device_shared())?.cmd_bind_pipeline_shader_group_nv;
        if !has_shader_groups(pipeline) || group >= pipeline.group_count() {
            return Err(CommandError::Invalid(
                "the group is one of the graphics pipeline's shader groups",
            )
            .into());
        }
        self.bind_pipeline(pipeline)?;
        // SAFETY: the extension is on, and the pipeline, retained by the
        // bind above, has the group.
        unsafe {
            bind_group(
                self.raw(),
                vk::PipelineBindPoint::GRAPHICS,
                pipeline.raw(),
                group,
            );
        }
        Ok(())
    }

    /// Checks the list is where `layout`'s draws or dispatches may run,
    /// with what its draws need bound.
    fn check_generated_scope(&self, layout: &IndirectCommandsLayout) -> Result<(), CommandError> {
        if layout.bind_point() == vk::PipelineBindPoint::GRAPHICS {
            if layout.draws_meshes() {
                return self.require_mesh_rendering().map(|_task| ());
            }
            return self.require_rendering();
        }
        if self.rendering.is_some() {
            return Err(CommandError::InsideRendering("generated dispatches"));
        }
        Ok(())
    }

    fn check_generated(&self, commands: &GeneratedCommands<'_>) -> Result<(), VulkanError> {
        self.require_bind_point(commands.layout.bind_point())?;
        let properties = extension_properties::<Properties<'_>>(
            self.device_shared(),
            ash::nv::device_generated_commands::NAME,
        )
        .unwrap_or_default();
        let refusal = "the generated commands' layout is from another device";
        self.require_own(commands.layout.device(), refusal)?;
        for (buffer, _) in named_buffers(commands) {
            self.require_usage(
                buffer,
                vk::BufferUsageFlags::INDIRECT_BUFFER,
                "INDIRECT_BUFFER",
            )?;
        }
        check_pipeline(commands)?;
        check_drawn_stages(commands)?;
        check_streams(commands, &properties)?;
        check_preprocess(commands, &properties)?;
        check_sequence_buffers(commands, &properties)
    }

    fn retain_generated(&mut self, commands: &GeneratedCommands<'_>) {
        self.retain(commands.layout.clone());
        if let Some(pipeline) = commands.pipeline {
            self.retain(pipeline.clone());
        }
        for (buffer, _) in named_buffers(commands) {
            self.track_buffer(buffer);
        }
    }
}

/// Every buffer `commands` reads or writes, each with its offset.
fn named_buffers<'a>(
    commands: &'a GeneratedCommands<'_>,
) -> impl Iterator<Item = &'a (&'a Arc<Buffer>, u64)> {
    commands
        .streams
        .iter()
        .chain(core::iter::once(&commands.preprocess))
        .chain(commands.sequence_count.iter())
        .chain(commands.sequence_indices.iter())
}

/// Whether `pipeline` is a graphics pipeline made with shader groups.
fn has_shader_groups(pipeline: &Pipeline) -> bool {
    pipeline.bind_point() == vk::PipelineBindPoint::GRAPHICS
        && pipeline
            .flags()
            .contains(vk::PipelineCreateFlags2KHR::INDIRECT_BINDABLE_NV)
        && pipeline.group_count() > 1
}

fn require_explicit(commands: &GeneratedCommands<'_>) -> Result<(), CommandError> {
    if commands.layout.usage().contains(Usage::EXPLICIT_PREPROCESS) {
        Ok(())
    } else {
        Err(CommandError::Invalid(
            "preprocessing needs a layout made for explicit preprocessing",
        ))
    }
}

fn check_pipeline(commands: &GeneratedCommands<'_>) -> Result<(), CommandError> {
    let layout = commands.layout;
    if layout.binds_pipelines() == commands.pipeline.is_some() {
        return Err(CommandError::Invalid(
            "generated commands name the bound pipeline unless their layout binds pipelines",
        ));
    }
    let wrong_bind_point = commands
        .pipeline
        .is_some_and(|pipeline| pipeline.bind_point() != layout.bind_point());
    let missing_metadata = commands.pipeline.is_some_and(|pipeline| {
        pipeline.bind_point() == vk::PipelineBindPoint::COMPUTE
            && pipeline.indirect_metadata().is_none()
    });
    let missing_groups = layout.binds_shader_groups()
        && !commands
            .pipeline
            .is_some_and(|pipeline| has_shader_groups(pipeline));
    if missing_groups {
        return Err(CommandError::Invalid(
            "shader group tokens need a pipeline made with shader groups",
        ));
    }
    if missing_metadata {
        return Err(CommandError::Invalid(
            "generated dispatches need a pipeline made with metadata",
        ));
    }
    if wrong_bind_point {
        return Err(CommandError::Invalid(
            "the pipeline's bind point is the layout's",
        ));
    }
    Ok(())
}

/// Checks a graphics layout's pipeline has the shaders its action token
/// draws with.
fn check_drawn_stages(commands: &GeneratedCommands<'_>) -> Result<(), CommandError> {
    let layout = commands.layout;
    let Some(pipeline) = commands.pipeline else {
        return Ok(());
    };
    if layout.bind_point() != vk::PipelineBindPoint::GRAPHICS {
        return Ok(());
    }
    if layout.draws_meshes() {
        mesh_draw_stages(pipeline.stages()).map(|_task| ())
    } else {
        check_vertex_draw_stages(pipeline.stages())
    }
}

fn check_streams(
    commands: &GeneratedCommands<'_>,
    properties: &Properties<'_>,
) -> Result<(), VulkanError> {
    let layout = commands.layout;
    if commands.streams.len() != layout.strides().len() {
        return Err(CommandError::Invalid("generated commands give each layout stream").into());
    }
    if commands.sequences > properties.max_indirect_sequence_count {
        return Err(CommandError::OverLimit {
            what: "maxIndirectSequenceCount",
            value: commands.sequences,
            max: properties.max_indirect_sequence_count,
        }
        .into());
    }
    let alignment = properties.min_indirect_commands_buffer_offset_alignment;
    for (&(buffer, offset), &stride) in commands.streams.iter().zip(layout.strides()) {
        aligned(
            offset,
            alignment,
            "stream offsets meet minIndirectCommandsBufferOffsetAlignment",
        )?;
        // Indexed sequences may read any sequence; otherwise they read
        // the first `sequences`.
        if commands.sequence_indices.is_none() {
            let size = u64::from(stride) * u64::from(commands.sequences);
            check_args(offset, size, buffer.size())?;
        }
    }
    Ok(())
}

fn check_preprocess(
    commands: &GeneratedCommands<'_>,
    properties: &Properties<'_>,
) -> Result<(), VulkanError> {
    let (buffer, offset) = commands.preprocess;
    let alignment = properties.min_indirect_commands_buffer_offset_alignment;
    aligned(
        offset,
        alignment,
        "preprocess offsets meet minIndirectCommandsBufferOffsetAlignment",
    )?;
    check_args(offset, commands.preprocess_size, buffer.size())?;
    let pipeline = commands.pipeline.map(|pipeline| &**pipeline);
    let needed = commands
        .layout
        .memory_requirements(pipeline, commands.sequences)?
        .size;
    if commands.preprocess_size < needed {
        return Err(CommandError::Invalid(
            "the preprocess memory holds what the layout needs for the sequences",
        )
        .into());
    }
    Ok(())
}

fn check_sequence_buffers(
    commands: &GeneratedCommands<'_>,
    properties: &Properties<'_>,
) -> Result<(), VulkanError> {
    if let Some((buffer, offset)) = commands.sequence_count {
        let alignment = properties.min_sequences_count_buffer_offset_alignment;
        aligned(
            offset,
            alignment,
            "count offsets meet minSequencesCountBufferOffsetAlignment",
        )?;
        check_args(offset, 4, buffer.size())?;
    }
    let indexed = commands.layout.usage().contains(Usage::INDEXED_SEQUENCES);
    if indexed != commands.sequence_indices.is_some() {
        return Err(CommandError::Invalid(
            "layouts with indexed sequences, and only they, take sequence indices",
        )
        .into());
    }
    if let Some((buffer, offset)) = commands.sequence_indices {
        let alignment = properties.min_sequences_index_buffer_offset_alignment;
        aligned(
            offset,
            alignment,
            "index offsets meet minSequencesIndexBufferOffsetAlignment",
        )?;
        check_args(offset, 4 * u64::from(commands.sequences), buffer.size())?;
    }
    Ok(())
}

fn aligned(offset: u64, alignment: u32, what: &'static str) -> Result<(), CommandError> {
    if offset.is_multiple_of(u64::from(alignment.max(1))) {
        Ok(())
    } else {
        Err(CommandError::Misaligned(what))
    }
}

fn raw_streams(commands: &GeneratedCommands<'_>) -> Vec<vk::IndirectCommandsStreamNV> {
    commands
        .streams
        .iter()
        .map(|&(buffer, offset)| vk::IndirectCommandsStreamNV {
            buffer: buffer.raw(),
            offset,
        })
        .collect()
}

fn raw_info<'a>(
    commands: &GeneratedCommands<'_>,
    streams: &'a [vk::IndirectCommandsStreamNV],
) -> vk::GeneratedCommandsInfoNV<'a> {
    let (preprocess, preprocess_offset) = commands.preprocess;
    let (count, count_offset) = raw_slice(commands.sequence_count);
    let (indices, index_offset) = raw_slice(commands.sequence_indices);
    vk::GeneratedCommandsInfoNV::default()
        .pipeline_bind_point(commands.layout.bind_point())
        .pipeline(
            commands
                .pipeline
                .map_or(vk::Pipeline::null(), |p| Pipeline::raw(p)),
        )
        .indirect_commands_layout(commands.layout.raw())
        .streams(streams)
        .sequences_count(commands.sequences)
        .preprocess_buffer(preprocess.raw())
        .preprocess_offset(preprocess_offset)
        .preprocess_size(commands.preprocess_size)
        .sequences_count_buffer(count)
        .sequences_count_offset(count_offset)
        .sequences_index_buffer(indices)
        .sequences_index_offset(index_offset)
}

fn raw_slice(slice: Option<(&Arc<Buffer>, u64)>) -> (vk::Buffer, u64) {
    slice.map_or((vk::Buffer::null(), 0), |(buffer, offset)| {
        (buffer.raw(), offset)
    })
}
