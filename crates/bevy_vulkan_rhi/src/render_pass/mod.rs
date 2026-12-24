//! Render passes and framebuffers, the pre-1.3 way to render: subpasses
//! with their attachments and dependencies, made through
//! `vkCreateRenderPass2`. Dynamic rendering is the main path; these serve
//! code and tools that need subpasses.

#[cfg(test)]
mod attachment_device_tests;
mod attachment_rules;
#[cfg(test)]
mod attachment_rules_tests;
mod dependency_rules;
#[cfg(test)]
mod dependency_rules_tests;
mod desc;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits render passes")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "begins render passes on framebuffers")]
mod framebuffer_device_tests;
mod framebuffer_rules;
#[cfg(test)]
mod framebuffer_rules_tests;
#[expect(unsafe_code, reason = "creates and destroys passes and framebuffers")]
mod object;
#[cfg(test)]
mod pipeline_device_tests;
#[expect(unsafe_code, reason = "creates render passes from chained structs")]
mod raw;
mod rules;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod sample_device_tests;
mod sample_rules;
#[cfg(test)]
mod sample_rules_tests;
mod shape;
#[cfg(test)]
mod shape_tests;
mod use_rules;
#[cfg(test)]
mod use_rules_tests;

pub use self::desc::{
    AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc,
};
pub(crate) use self::framebuffer_rules::check_render_area;
pub use self::framebuffer_rules::FramebufferLimits;
pub use self::object::{Framebuffer, RenderPass};
pub use self::rules::RenderPassError;
pub(crate) use self::rules::{check_subpass_target, SubpassProgress};
pub(crate) use self::sample_rules::{
    check_listed_mix, check_pipeline_samples, PipelineSamples, SampleMixing, SubpassSamples,
};
