//! Binding shader objects, and the stages bound, checked at draws.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::ShaderStageFlags as Stage;

use super::mesh_rules::check_vertex_draw_stages;
use super::{CommandError, CommandRecorder};
use crate::device::DeviceShared;
use crate::error::VulkanError;
use crate::pipeline::PipelineError;
use crate::shader_object::rules::{
    check_bound_stages, check_draw_stages, check_next_stage, draw_states, missing_stage_feature,
    required_stages,
};
use crate::shader_object::{shader_object_fns, ShaderObject};

/// The stages shader objects are bound to in one list.
#[derive(Debug, Default)]
pub(super) struct BoundShaders {
    /// Stages bound, null or not.
    bound: Stage,
    /// Stages bound to a shader.
    shown: Stage,
}

impl BoundShaders {
    fn bind(&mut self, stage: Stage, shown: bool) {
        self.bound |= stage;
        if shown {
            self.shown |= stage;
        } else {
            self.shown &= !stage;
        }
    }

    /// A pipeline at `bind_point` replaces the shaders bound there. Other
    /// bind points, such as ray tracing's, have no shader object stages.
    pub(super) fn unbind(&mut self, bind_point: vk::PipelineBindPoint) {
        let stages = match bind_point {
            vk::PipelineBindPoint::COMPUTE => Stage::COMPUTE,
            vk::PipelineBindPoint::GRAPHICS => !Stage::COMPUTE,
            _ => Stage::empty(),
        };
        self.bound &= !stages;
        self.shown &= !stages;
    }

    fn graphics_bound(&self) -> bool {
        self.bound.intersects(!Stage::COMPUTE)
    }
}

impl CommandRecorder<'_> {
    /// Binds each shader to its stage, or unbinds a stage given `None`,
    /// and keeps the shaders alive until the list's submission completes.
    /// Draws with shader objects need every stage the device enables
    /// bound, null or not, and the state the bound stages read set.
    /// Refused in a video coding scope.
    pub fn bind_shaders(
        &mut self,
        shaders: &[(Stage, Option<&Arc<ShaderObject>>)],
    ) -> Result<(), VulkanError> {
        self.outside_video_coding()?;
        let device = self.device_shared();
        let fns = shader_object_fns(device)?;
        check_binds(device, shaders)?;
        let stages: Vec<_> = shaders.iter().map(|&(stage, _)| stage).collect();
        for &stage in &stages {
            self.require_stages(stage)?;
        }
        let raw: Vec<_> = shaders
            .iter()
            .map(|(_, shader)| shader.map_or(vk::ShaderEXT::null(), |s| s.raw()))
            .collect();
        // SAFETY: each shader is alive, of its stage and on this device;
        // binding has no ordering requirements.
        unsafe { fns.cmd_bind_shaders(self.raw(), &stages, &raw) };
        for &(stage, shader) in shaders {
            self.shaders.bind(stage, shader.is_some());
            if let Some(shader) = shader {
                self.retain(shader.clone());
            }
        }
        if self.shaders.graphics_bound() {
            let features = self.device_shared().enabled_features();
            let needed = draw_states(self.shaders.shown, |name| features.is_on(name));
            self.dynamic.bind_shaders(&needed);
        }
        Ok(())
    }

    /// Checks the shader objects bound, or else the pipeline bound, may
    /// draw vertices.
    pub(super) fn check_shader_stages(&self) -> Result<(), CommandError> {
        if !self.shaders.graphics_bound() {
            return check_vertex_draw_stages(self.pipeline_stages);
        }
        check_draw_stages(
            self.shaders.bound,
            self.shaders.shown,
            self.required_stages(),
        )
        .map_err(CommandError::Invalid)
    }

    /// The stages a draw would run: the shader objects' bound to a shader,
    /// once every stage the device has is bound, or else the pipeline's.
    pub(super) fn drawn_stages(&self) -> Result<Stage, CommandError> {
        if !self.shaders.graphics_bound() {
            return Ok(self.pipeline_stages);
        }
        check_bound_stages(self.shaders.bound, self.required_stages())
            .map_err(CommandError::Invalid)?;
        Ok(self.shaders.shown)
    }

    /// The stages a draw with shader objects needs bound, null or not.
    fn required_stages(&self) -> Stage {
        let features = self.device_shared().enabled_features();
        required_stages(|name| features.is_on(name))
    }
}

/// Checks a stage is named, each is named once, is one a shader object may
/// have, and has its feature on, and each shader is of its stage and on
/// `device`.
fn check_binds(
    device: &DeviceShared,
    shaders: &[(Stage, Option<&Arc<ShaderObject>>)],
) -> Result<(), PipelineError> {
    if shaders.is_empty() {
        return Err(PipelineError::Invalid("bind at least one stage"));
    }
    let mut seen = Stage::empty();
    for &(stage, shader) in shaders {
        check_next_stage(stage, Stage::empty())?;
        if seen.intersects(stage) {
            return Err(PipelineError::Invalid("each stage is bound once per call"));
        }
        seen |= stage;
        if let Some(shader) = shader {
            if shader.stage() != stage {
                return Err(PipelineError::Invalid("a shader binds to its own stage"));
            }
            let refusal = PipelineError::Invalid("the shader is from another device");
            device.require_same(shader.device(), refusal)?;
        }
    }
    let features = device.enabled_features();
    match missing_stage_feature(seen, |name| features.is_on(name)) {
        Some(feature) => Err(PipelineError::FeatureNotEnabled(feature)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What stays bound of a compute, a null vertex and a fragment shader
    /// after a pipeline binds at `bind_point`.
    fn left_after(bind_point: vk::PipelineBindPoint) -> (Stage, Stage) {
        let mut shaders = BoundShaders::default();
        shaders.bind(Stage::COMPUTE, true);
        shaders.bind(Stage::VERTEX, false);
        shaders.bind(Stage::FRAGMENT, true);
        shaders.unbind(bind_point);
        (shaders.bound, shaders.shown)
    }

    #[test]
    fn a_pipeline_unbinds_only_the_shaders_of_its_bind_point() {
        let graphics = Stage::VERTEX | Stage::FRAGMENT;
        assert_eq!(
            left_after(vk::PipelineBindPoint::GRAPHICS),
            (Stage::COMPUTE, Stage::COMPUTE)
        );
        assert_eq!(
            left_after(vk::PipelineBindPoint::COMPUTE),
            (graphics, Stage::FRAGMENT)
        );
        assert_eq!(
            left_after(vk::PipelineBindPoint::RAY_TRACING_KHR),
            (graphics | Stage::COMPUTE, Stage::FRAGMENT | Stage::COMPUTE),
            "no shader object has a ray tracing stage"
        );
    }
}
