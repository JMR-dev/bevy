//! Shader groups: which stages a ray tracing pipeline calls together, and
//! the checks that each names stages of its kind. Pure: no Vulkan calls.

use ash::vk;

use super::RayTracingError;

type S = vk::ShaderStageFlags;

/// Every stage a ray tracing pipeline may hold.
const RAY_TRACING_STAGES: S = S::from_raw(
    S::RAYGEN_KHR.as_raw()
        | S::MISS_KHR.as_raw()
        | S::CALLABLE_KHR.as_raw()
        | S::CLOSEST_HIT_KHR.as_raw()
        | S::ANY_HIT_KHR.as_raw()
        | S::INTERSECTION_KHR.as_raw(),
);
/// The stages a general group may name.
const GENERAL_STAGES: S =
    S::from_raw(S::RAYGEN_KHR.as_raw() | S::MISS_KHR.as_raw() | S::CALLABLE_KHR.as_raw());

/// One shader group, naming stages by their index in the pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderGroup {
    /// A ray generation, miss or callable stage on its own.
    General(u32),
    /// What runs when a ray hits a triangle.
    Triangles {
        /// The closest hit stage, if any.
        closest_hit: Option<u32>,
        /// The any hit stage, if any.
        any_hit: Option<u32>,
    },
    /// What runs when a ray enters a box, which the intersection stage
    /// tests.
    Procedural {
        /// The intersection stage.
        intersection: u32,
        /// The closest hit stage, if any.
        closest_hit: Option<u32>,
        /// The any hit stage, if any.
        any_hit: Option<u32>,
    },
}

impl ShaderGroup {
    /// The group's create info.
    pub(crate) fn raw(self) -> vk::RayTracingShaderGroupCreateInfoKHR<'static> {
        use vk::RayTracingShaderGroupTypeKHR as T;
        let unused = vk::SHADER_UNUSED_KHR;
        let (ty, general, closest, any, intersection) = match self {
            Self::General(stage) => (T::GENERAL, Some(stage), None, None, None),
            Self::Triangles {
                closest_hit,
                any_hit,
            } => (T::TRIANGLES_HIT_GROUP, None, closest_hit, any_hit, None),
            Self::Procedural {
                intersection,
                closest_hit,
                any_hit,
            } => (
                T::PROCEDURAL_HIT_GROUP,
                None,
                closest_hit,
                any_hit,
                Some(intersection),
            ),
        };
        vk::RayTracingShaderGroupCreateInfoKHR::default()
            .ty(ty)
            .general_shader(general.unwrap_or(unused))
            .closest_hit_shader(closest.unwrap_or(unused))
            .any_hit_shader(any.unwrap_or(unused))
            .intersection_shader(intersection.unwrap_or(unused))
    }

    /// A hit group's closest hit and any hit stages; `None` for a general
    /// group.
    fn hits(self) -> Option<(Option<u32>, Option<u32>)> {
        match self {
            Self::General(_) => None,
            Self::Triangles {
                closest_hit,
                any_hit,
            }
            | Self::Procedural {
                closest_hit,
                any_hit,
                ..
            } => Some((closest_hit, any_hit)),
        }
    }

    /// Whether the group has a `shader`.
    pub(crate) fn has(self, shader: vk::ShaderGroupShaderKHR) -> bool {
        use vk::ShaderGroupShaderKHR as Shader;
        let raw = self.raw();
        let stage = match shader {
            Shader::GENERAL => raw.general_shader,
            Shader::CLOSEST_HIT => raw.closest_hit_shader,
            Shader::ANY_HIT => raw.any_hit_shader,
            Shader::INTERSECTION => raw.intersection_shader,
            _ => vk::SHADER_UNUSED_KHR,
        };
        stage != vk::SHADER_UNUSED_KHR
    }

    /// Each stage the group names, with the stages it may be.
    fn members(self) -> [(Option<u32>, S, &'static str); 3] {
        match self {
            Self::General(stage) => [
                (Some(stage), GENERAL_STAGES, "a general group's stage"),
                (None, S::empty(), ""),
                (None, S::empty(), ""),
            ],
            Self::Triangles {
                closest_hit,
                any_hit,
            } => [
                (
                    closest_hit,
                    S::CLOSEST_HIT_KHR,
                    "a hit group's closest hit stage",
                ),
                (any_hit, S::ANY_HIT_KHR, "a hit group's any hit stage"),
                (None, S::empty(), ""),
            ],
            Self::Procedural {
                intersection,
                closest_hit,
                any_hit,
            } => [
                (
                    Some(intersection),
                    S::INTERSECTION_KHR,
                    "a hit group's intersection stage",
                ),
                (
                    closest_hit,
                    S::CLOSEST_HIT_KHR,
                    "a hit group's closest hit stage",
                ),
                (any_hit, S::ANY_HIT_KHR, "a hit group's any hit stage"),
            ],
        }
    }
}

/// Checks `groups` name stages of their kind in `stages`, and that a
/// pipeline that isn't a library can start rays.
pub fn check_groups(
    stages: &[S],
    groups: &[ShaderGroup],
    library: bool,
) -> Result<(), RayTracingError> {
    let one_kind = |stage: &S| stage.as_raw().count_ones() == 1;
    if !stages
        .iter()
        .all(|stage| one_kind(stage) && RAY_TRACING_STAGES.contains(*stage))
    {
        return Err(RayTracingError::Invalid(
            "each stage is one of the ray tracing stages",
        ));
    }
    if !library && !stages.contains(&S::RAYGEN_KHR) {
        return Err(RayTracingError::Invalid(
            "a pipeline needs a ray generation stage",
        ));
    }
    for group in groups {
        for (index, allowed, what) in group.members() {
            let Some(index) = index else {
                continue;
            };
            let stage = stages.get(index as usize).ok_or(RayTracingError::Invalid(
                "a group names a stage past the list",
            ))?;
            if !allowed.contains(*stage) {
                return Err(RayTracingError::Invalid(what));
            }
        }
    }
    Ok(())
}

/// Checks every hit group has the shaders `flags` promise the driver.
pub(crate) fn check_promised_hits(
    groups: &[ShaderGroup],
    flags: vk::PipelineCreateFlags2KHR,
) -> Result<(), RayTracingError> {
    use vk::PipelineCreateFlags2KHR as F;
    let any_promised = flags.contains(F::RAY_TRACING_NO_NULL_ANY_HIT_SHADERS);
    let closest_promised = flags.contains(F::RAY_TRACING_NO_NULL_CLOSEST_HIT_SHADERS);
    for (closest_hit, any_hit) in groups.iter().filter_map(|group| group.hits()) {
        if any_promised && any_hit.is_none() {
            return Err(RayTracingError::Invalid(
                "a flag promises every hit group an any hit shader",
            ));
        }
        if closest_promised && closest_hit.is_none() {
            return Err(RayTracingError::Invalid(
                "a flag promises every hit group a closest hit shader",
            ));
        }
    }
    Ok(())
}

/// Checks a pipeline's recursion depth against the device's limit.
pub fn check_recursion(depth: u32, max: u32) -> Result<(), RayTracingError> {
    if depth > max {
        return Err(RayTracingError::Limit {
            what: "the recursion depth",
            value: u64::from(depth),
            max: u64::from(max),
        });
    }
    Ok(())
}
