//! Which shader stages and bind points Vulkan defines. No Vulkan calls.

use ash::vk;

use super::DescriptorError;

/// Checks `stages` is `ALL`, or stages ash knows.
pub(super) fn check_stages(stages: vk::ShaderStageFlags) -> Result<(), DescriptorError> {
    use vk::ShaderStageFlags as S;
    let known = S::ALL_GRAPHICS
        | S::COMPUTE
        | S::TASK_EXT
        | S::MESH_EXT
        | S::RAYGEN_KHR
        | S::ANY_HIT_KHR
        | S::CLOSEST_HIT_KHR
        | S::MISS_KHR
        | S::INTERSECTION_KHR
        | S::CALLABLE_KHR
        | S::SUBPASS_SHADING_HUAWEI
        | S::CLUSTER_CULLING_HUAWEI;
    if stages == S::ALL || known.contains(stages) {
        Ok(())
    } else {
        Err(DescriptorError::Invalid(
            "the shader stages include one Vulkan doesn't define",
        ))
    }
}

/// Checks pipelines can be bound at `bind_point`, on a device that has ray
/// tracing pipelines if `ray_tracing`.
pub(super) fn check_bind_point(
    bind_point: vk::PipelineBindPoint,
    ray_tracing: bool,
) -> Result<(), DescriptorError> {
    use vk::PipelineBindPoint as P;
    match bind_point {
        P::GRAPHICS | P::COMPUTE => Ok(()),
        P::RAY_TRACING_KHR if ray_tracing => Ok(()),
        P::RAY_TRACING_KHR => Err(DescriptorError::FeatureNotEnabled("rayTracingPipeline")),
        _ => Err(DescriptorError::Invalid(
            "no pipeline this crate makes has this bind point",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_are_all_or_ones_vulkan_defines() {
        use vk::ShaderStageFlags as S;
        for stages in [
            S::empty(),
            S::ALL,
            S::ALL_GRAPHICS | S::MESH_EXT,
            S::RAYGEN_KHR | S::CALLABLE_KHR | S::COMPUTE,
        ] {
            assert_eq!(check_stages(stages), Ok(()), "{stages:?}");
        }
        let refused = Err(DescriptorError::Invalid(
            "the shader stages include one Vulkan doesn't define",
        ));
        for stages in [S::from_raw(1 << 30), S::from_raw(1 << 31), !S::empty()] {
            assert_eq!(check_stages(stages), refused, "{stages:?}");
        }
    }

    #[test]
    fn bind_points_are_ones_pipelines_have() {
        use vk::PipelineBindPoint as P;
        let undefined = Err(DescriptorError::Invalid(
            "no pipeline this crate makes has this bind point",
        ));
        let off = Err(DescriptorError::FeatureNotEnabled("rayTracingPipeline"));
        let cases = [
            (P::GRAPHICS, false, Ok(())),
            (P::COMPUTE, false, Ok(())),
            (P::RAY_TRACING_KHR, true, Ok(())),
            (P::RAY_TRACING_KHR, false, off),
            (P::SUBPASS_SHADING_HUAWEI, true, undefined.clone()),
            (P::from_raw(77), true, undefined),
        ];
        for (bind_point, ray_tracing, expected) in cases {
            let checked = check_bind_point(bind_point, ray_tracing);
            assert_eq!(checked, expected, "{bind_point:?} {ray_tracing}");
        }
    }
}
