//! Render passes and framebuffers, the pre-1.3 way to render: subpasses
//! with their attachments and dependencies, made through
//! `vkCreateRenderPass2`. Dynamic rendering is the main path; these serve
//! code and tools that need subpasses.

#[cfg(test)]
mod attachment_device_tests;
mod attachment_rules;
#[cfg(test)]
mod attachment_rules_tests;
mod desc;
#[cfg(test)]
mod device_tests;
mod object;
mod raw;
mod rules;
#[cfg(test)]
mod rules_tests;

pub use self::desc::{
    AttachmentDesc, AttachmentReference, RenderPassDesc, SubpassDependency, SubpassDesc,
};
pub use self::object::{Framebuffer, RenderPass};
pub(crate) use self::rules::{check_subpass_target, SubpassProgress};
pub use self::rules::{FramebufferLimits, RenderPassError};
