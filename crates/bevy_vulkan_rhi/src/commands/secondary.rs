//! Secondary command lists: recorded apart, executed from a primary list.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;

use super::dynamic_tracker::DynamicTracker;
use super::inheritance_rules::{check_inherited, Inherited};
use super::pool::CommandPool;
use super::queue_rules::{GRAPHICS, TRANSFERS};
use super::recorder::{CommandList, CommandRecorder};
use super::shader_object_commands::BoundShaders;
use super::CommandError;
use crate::error::VulkanError;
use crate::image::format::format_features;

/// Where a secondary list will be executed.
#[derive(Clone, Copy, Debug)]
pub enum SecondaryUsage<'a> {
    /// Outside dynamic rendering.
    Standalone,
    /// Inside dynamic rendering begun with
    /// `CONTENTS_SECONDARY_COMMAND_BUFFERS`, whose attachments have these
    /// formats and sample count.
    InsideRendering {
        /// Formats of the color attachments, in order.
        color_formats: &'a [vk::Format],
        /// Format of the depth attachment, or `UNDEFINED`.
        depth_format: vk::Format,
        /// Format of the stencil attachment, or `UNDEFINED`.
        stencil_format: vk::Format,
        /// Samples per pixel of every attachment.
        samples: vk::SampleCountFlags,
    },
}

/// What a list is, so submission and execution can refuse the wrong kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ListKind {
    /// Submitted to a queue.
    Primary,
    /// Executed outside rendering.
    Standalone,
    /// Executed inside rendering.
    InsideRendering,
}

impl ListKind {
    pub(super) fn level(self) -> vk::CommandBufferLevel {
        match self {
            Self::Primary => vk::CommandBufferLevel::PRIMARY,
            Self::Standalone | Self::InsideRendering => vk::CommandBufferLevel::SECONDARY,
        }
    }

    /// The flags of the rendering a list of this kind starts inside: it was
    /// begun by the primary list, which also ends it. The list records its
    /// own commands inline, so none of the primary's flags apply.
    pub(super) fn inherited_rendering(self) -> Option<vk::RenderingFlags> {
        match self {
            Self::InsideRendering => Some(vk::RenderingFlags::empty()),
            Self::Primary | Self::Standalone => None,
        }
    }
}

impl CommandPool {
    /// Starts recording a one-time-submit secondary list for `usage`, whose
    /// formats must be ones the device renders to, with at most
    /// `maxColorAttachments` for color. Lists for use inside rendering need a
    /// queue with graphics.
    pub fn begin_secondary(
        &mut self,
        usage: &SecondaryUsage<'_>,
    ) -> Result<CommandRecorder<'_>, VulkanError> {
        let mut rendering = vk::CommandBufferInheritanceRenderingInfo::default();
        let mut inheritance = vk::CommandBufferInheritanceInfo::default();
        let mut flags = vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT;
        let kind = match *usage {
            SecondaryUsage::Standalone => ListKind::Standalone,
            SecondaryUsage::InsideRendering {
                color_formats,
                depth_format,
                stencil_format,
                samples,
            } => {
                self.require_queue(GRAPHICS)?;
                let inherited = Inherited {
                    colors: color_formats,
                    depth: depth_format,
                    stencil: stencil_format,
                    samples,
                };
                let max_colors = self.device().limits().max_color_attachments;
                check_inherited(&inherited, max_colors, |format| {
                    self.potential_features(format)
                })?;
                rendering = rendering
                    .color_attachment_formats(color_formats)
                    .depth_attachment_format(depth_format)
                    .stencil_attachment_format(stencil_format)
                    .rasterization_samples(samples);
                inheritance = inheritance.push_next(&mut rendering);
                flags |= vk::CommandBufferUsageFlags::RENDER_PASS_CONTINUE;
                ListKind::InsideRendering
            }
        };
        let info = vk::CommandBufferBeginInfo::default()
            .flags(flags)
            .inheritance_info(&inheritance);
        self.begin_kind(kind, &info)
    }

    /// What `format` supports with one tiling or another.
    fn potential_features(&self, format: vk::Format) -> vk::FormatFeatureFlags2 {
        let features = format_features(self.device(), format);
        features.linear | features.optimal
    }
}

/// Checks a list may draw now, as [`check_inline`] does.
pub(super) fn check_inline_draws(
    rendering: Option<vk::RenderingFlags>,
) -> Result<(), CommandError> {
    check_inline(rendering, "draws")
}

/// Checks a list may record `commands` that render now: it is inside
/// `rendering`, begun with these flags, which don't leave them all to secondary
/// lists.
pub(super) fn check_inline(
    rendering: Option<vk::RenderingFlags>,
    commands: &'static str,
) -> Result<(), CommandError> {
    let Some(flags) = rendering else {
        return Err(CommandError::OutsideRendering(commands));
    };
    let secondary = flags.contains(vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS);
    if secondary && !flags.contains(vk::RenderingFlags::CONTENTS_INLINE_EXT) {
        return Err(CommandError::SecondaryContext(
            "rendering begun with CONTENTS_SECONDARY_COMMAND_BUFFERS takes its draws from secondary lists",
        ));
    }
    Ok(())
}

impl CommandRecorder<'_> {
    /// Executes secondary `lists` in order, keeping them and their resources
    /// alive until this list's submission finishes. Afterwards nothing this
    /// list bound or set before counts: bind pipelines, shader objects,
    /// descriptors and buffers and set push constants and dynamic state
    /// again. Rendering stays in progress. Queries, conditional rendering and
    /// transform feedback must have ended: secondary lists don't inherit
    /// them.
    ///
    /// # Safety
    /// Lists for use inside rendering must have been recorded with the
    /// current rendering's attachment formats and sample count, and their
    /// commands must be synchronized with this list's. The rendering must
    /// have no local read mappings but the defaults, which are all a
    /// secondary list inherits.
    ///
    /// Lists that write the same acceleration structure, this one included,
    /// must run in the order those writes were recorded, if it is copied or
    /// updated afterward: the checks, and what the result keeps alive, go by
    /// what was last recorded.
    pub unsafe fn execute_commands(&mut self, lists: Vec<CommandList>) -> Result<(), VulkanError> {
        self.outside_video_coding()?;
        self.require_queue(TRANSFERS)?;
        self.queries.check_finished()?;
        self.conditional.check_finished()?;
        self.feedback.check_finished()?;
        if lists.is_empty() {
            return Err(CommandError::Invalid("execute at least one list").into());
        }
        for list in &lists {
            self.check_executable(list)?;
        }
        let raws: Vec<_> = lists.iter().map(CommandList::raw).collect();
        // SAFETY: the lists are executable secondaries from this timeline,
        // in the right rendering context; the caller vouches for the rest.
        unsafe { self.device().cmd_execute_commands(self.raw(), &raws) };
        for list in lists {
            self.buffers.extend(list.buffers.iter().cloned());
            self.sets.extend(list.sets.iter().cloned());
            self.structure_writes
                .extend(list.structure_writes.iter().cloned());
            self.retain(Arc::new(list));
        }
        self.forget_state();
        Ok(())
    }

    /// Forgets the state draws and binds are checked against, which
    /// Vulkan leaves undefined once secondary lists run.
    fn forget_state(&mut self) {
        self.dynamic = DynamicTracker::default();
        self.shaders = BoundShaders::default();
        self.pipeline_stages = vk::ShaderStageFlags::empty();
        self.descriptor_heaps.clear();
        self.feedback_slots.clear();
    }

    fn check_executable(&self, list: &CommandList) -> Result<(), CommandError> {
        if self.kind != ListKind::Primary || list.kind == ListKind::Primary {
            return Err(CommandError::WrongLevel);
        }
        if list.timeline() != self.timeline() {
            return Err(CommandError::WrongTimeline);
        }
        match (list.kind, self.rendering) {
            (ListKind::Standalone, None) => Ok(()),
            (ListKind::InsideRendering, Some(flags)) => self.check_inheritable(flags),
            (ListKind::Standalone, Some(_)) => Err(CommandError::SecondaryContext(
                "a standalone list runs outside rendering",
            )),
            _ => Err(CommandError::SecondaryContext(
                "this list runs inside rendering, not outside it",
            )),
        }
    }

    /// Checks the rendering in progress, begun with `flags`, is what lists
    /// inherit: no other flags, and no multiview.
    fn check_inheritable(&self, flags: vk::RenderingFlags) -> Result<(), CommandError> {
        if flags != vk::RenderingFlags::CONTENTS_SECONDARY_COMMAND_BUFFERS {
            return Err(CommandError::SecondaryContext(
                "this list runs inside rendering with no flag but CONTENTS_SECONDARY_COMMAND_BUFFERS",
            ));
        }
        if self.begun.is_some_and(|begun| begun.view_mask != 0) {
            return Err(CommandError::SecondaryContext(
                "secondary lists don't run inside multiview rendering",
            ));
        }
        Ok(())
    }
}
