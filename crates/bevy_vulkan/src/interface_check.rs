//! Checks that shaders fit the layout and state of their pipeline, and each
//! other. Drivers trust that they do, and can crash when they don't.

use ash::vk;
use bevy_vulkan_rhi::descriptor::SetLayoutDesc;
use bevy_vulkan_rhi::device::DeviceShared;
use bevy_vulkan_rhi::image::format::{integers, Integers};
use bevy_vulkan_rhi::pipeline::ColorTarget;
use naga::{ScalarKind, ShaderStage};

use crate::shader_interface::{EntryInterface, ShaderResource, Varying};

/// How a shader doesn't fit its pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InterfaceError {
    /// The layout doesn't have a descriptor the shader uses.
    #[error("the {stage:?} shader's group {group}, binding {binding} {problem}")]
    Resource {
        /// The shader's stage.
        stage: ShaderStage,
        /// The descriptor set.
        group: u32,
        /// The binding in the set.
        binding: u32,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// The shader uses more immediates than the layout has.
    #[error("the {stage:?} shader uses {used} bytes of immediates; the layout has {given}")]
    Immediates {
        /// The shader's stage.
        stage: ShaderStage,
        /// Bytes the shader uses.
        used: u32,
        /// Bytes the layout has.
        given: u32,
    },
    /// A value the shader reads or writes doesn't fit what is on the other
    /// side.
    #[error("the {stage:?} shader's {direction} at location {location} {problem}")]
    Location {
        /// The shader's stage.
        stage: ShaderStage,
        /// Whether it's an input or an output.
        direction: &'static str,
        /// The location.
        location: u32,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// The compute shader's workgroup is over a device limit.
    #[error("the workgroup's {what} is {value}, over the device's {max}")]
    Workgroup {
        /// What is over the limit.
        what: &'static str,
        /// The shader's value.
        value: u64,
        /// The device's limit.
        max: u64,
    },
}

/// The descriptors and immediates every stage of a pipeline shares.
#[derive(Clone, Copy, Debug)]
pub struct SharedLayout<'a> {
    /// The set layouts, by group.
    pub sets: &'a [SetLayoutDesc],
    /// Bytes of immediates, which every stage sees.
    pub immediate_size: u32,
}

/// The render state that feeds and drains a pipeline's shaders.
#[derive(Clone, Copy, Debug)]
pub struct RenderState<'a> {
    /// What the vertex buffers hold, by location.
    pub attributes: &'a [vk::VertexInputAttributeDescription],
    /// The color targets, by location.
    pub colors: &'a [ColorTarget],
    /// Whether coverage comes from the first color's alpha.
    pub alpha_to_coverage: bool,
}

/// What a device allows between stages.
#[derive(Clone, Copy, Debug)]
pub struct DeviceRules<'a> {
    /// Its limits.
    pub limits: &'a vk::PhysicalDeviceLimits,
    /// Whether a shader can read fewer components of a vector than the
    /// stage before wrote, which takes `maintenance4`.
    pub narrower_inputs: bool,
}

impl<'a> DeviceRules<'a> {
    /// What `device` allows.
    pub fn of(device: &'a DeviceShared) -> Self {
        Self {
            limits: device.limits(),
            narrower_inputs: device.enabled_features().is_on("maintenance4"),
        }
    }
}

/// Checks a compute shader fits `layout` and the device's `limits`.
pub fn check_compute(
    shader: &EntryInterface,
    layout: SharedLayout<'_>,
    limits: &vk::PhysicalDeviceLimits,
) -> Result<(), InterfaceError> {
    check_layout(ShaderStage::Compute, shader, layout)?;
    check_workgroup(shader, limits)
}

/// Checks a vertex shader, and a fragment shader if there is one, fit
/// `layout`, `state`, each other and the `device`.
pub fn check_render(
    vertex: &EntryInterface,
    fragment: Option<&EntryInterface>,
    layout: SharedLayout<'_>,
    state: &RenderState<'_>,
    device: &DeviceRules<'_>,
) -> Result<(), InterfaceError> {
    check_layout(ShaderStage::Vertex, vertex, layout)?;
    check_attributes(vertex, state.attributes)?;
    let written = device.limits.max_vertex_output_components / 4;
    check_locations(Side::output(ShaderStage::Vertex), &vertex.outputs, written)?;
    let Some(fragment) = fragment else {
        return Ok(());
    };
    check_layout(ShaderStage::Fragment, fragment, layout)?;
    let read = device.limits.max_fragment_input_components / 4;
    check_locations(Side::input(ShaderStage::Fragment), &fragment.inputs, read)?;
    check_passed(vertex, fragment, device.narrower_inputs)?;
    let targets = device.limits.max_fragment_output_attachments;
    let side = Side::output(ShaderStage::Fragment);
    check_locations(side, &fragment.outputs, targets)?;
    check_targets(fragment, state)
}

fn check_layout(
    stage: ShaderStage,
    shader: &EntryInterface,
    layout: SharedLayout<'_>,
) -> Result<(), InterfaceError> {
    for resource in &shader.resources {
        check_resource(stage, resource, layout.sets).map_err(|problem| {
            InterfaceError::Resource {
                stage,
                group: resource.group,
                binding: resource.binding,
                problem,
            }
        })?;
    }
    if shader.push_constant_size > layout.immediate_size {
        return Err(InterfaceError::Immediates {
            stage,
            used: shader.push_constant_size,
            given: layout.immediate_size,
        });
    }
    Ok(())
}

fn check_resource(
    stage: ShaderStage,
    resource: &ShaderResource,
    sets: &[SetLayoutDesc],
) -> Result<(), &'static str> {
    let binding = sets
        .get(resource.group as usize)
        .and_then(|set| {
            set.bindings
                .iter()
                .find(|binding| binding.binding == resource.binding)
        })
        .ok_or("isn't in the layout")?;
    if !sees(binding.stages, stage) {
        return Err("isn't visible to the stage");
    }
    if without_offset(binding.kind) != resource.kind {
        return Err("is another type of descriptor in the layout");
    }
    // An array without a size takes the layout's.
    if resource.count.is_some_and(|count| count > binding.count) {
        return Err("is an array longer than the layout's");
    }
    Ok(())
}

/// Whether `stages` has `stage`; never for stages Bevy's descriptors lack.
fn sees(stages: vk::ShaderStageFlags, stage: ShaderStage) -> bool {
    match stage {
        ShaderStage::Vertex => stages.contains(vk::ShaderStageFlags::VERTEX),
        ShaderStage::Fragment => stages.contains(vk::ShaderStageFlags::FRAGMENT),
        ShaderStage::Compute => stages.contains(vk::ShaderStageFlags::COMPUTE),
        _ => false,
    }
}

/// `kind` as shaders declare it: they don't tell dynamic buffers apart.
fn without_offset(kind: vk::DescriptorType) -> vk::DescriptorType {
    match kind {
        vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC => vk::DescriptorType::UNIFORM_BUFFER,
        vk::DescriptorType::STORAGE_BUFFER_DYNAMIC => vk::DescriptorType::STORAGE_BUFFER,
        _ => kind,
    }
}

fn check_workgroup(
    shader: &EntryInterface,
    limits: &vk::PhysicalDeviceLimits,
) -> Result<(), InterfaceError> {
    let [x, y, z] = shader.workgroup_size.map(u64::from);
    let [max_x, max_y, max_z] = limits.max_compute_work_group_size.map(u64::from);
    let invocations = x.saturating_mul(y).saturating_mul(z);
    let rules = [
        ("width", x, max_x),
        ("height", y, max_y),
        ("depth", z, max_z),
        (
            "number of invocations",
            invocations,
            u64::from(limits.max_compute_work_group_invocations),
        ),
        (
            "memory in bytes",
            shader.workgroup_memory,
            u64::from(limits.max_compute_shared_memory_size),
        ),
    ];
    match rules.into_iter().find(|&(_, value, max)| value > max) {
        Some((what, value, max)) => Err(InterfaceError::Workgroup { what, value, max }),
        None => Ok(()),
    }
}

/// A shader's inputs or outputs, for naming them in errors.
#[derive(Clone, Copy)]
struct Side {
    stage: ShaderStage,
    direction: &'static str,
}

impl Side {
    fn input(stage: ShaderStage) -> Self {
        let direction = "input";
        Self { stage, direction }
    }

    fn output(stage: ShaderStage) -> Self {
        let direction = "output";
        Self { stage, direction }
    }

    fn refuse(self, location: u32, problem: &'static str) -> InterfaceError {
        InterfaceError::Location {
            stage: self.stage,
            direction: self.direction,
            location,
            problem,
        }
    }
}

/// Checks `varyings` take only the first `max` locations.
fn check_locations(side: Side, varyings: &[Varying], max: u32) -> Result<(), InterfaceError> {
    for varying in varyings {
        // A location holds 16 bytes, so two or fewer 64-bit components.
        let wide = varying.scalar.width == 8 && varying.components > 2;
        let end = varying.location.saturating_add(if wide { 2 } else { 1 });
        if end > max {
            return Err(side.refuse(varying.location, "is past the device's last one"));
        }
    }
    Ok(())
}

/// Checks the vertex buffers hold every value `vertex` reads.
fn check_attributes(
    vertex: &EntryInterface,
    attributes: &[vk::VertexInputAttributeDescription],
) -> Result<(), InterfaceError> {
    let side = Side::input(ShaderStage::Vertex);
    for input in &vertex.inputs {
        let attribute = attributes
            .iter()
            .find(|attribute| attribute.location == input.location)
            .ok_or_else(|| side.refuse(input.location, "isn't in the vertex buffers"))?;
        if !reads(input, attribute.format) {
            let problem = "is another type of number in the vertex buffers";
            return Err(side.refuse(input.location, problem));
        }
    }
    Ok(())
}

/// Whether a vertex shader can read `format` as `input`. Missing components
/// get defaults, except 64-bit ones.
fn reads(input: &Varying, format: vk::Format) -> bool {
    let same_width = match doubles(format) {
        Some(components) => input.scalar.width == 8 && input.components <= components,
        None => input.scalar.width < 8,
    };
    same_width && same_numbers(input.scalar.kind, format)
}

/// How many components a format of 64-bit numbers has; `None` for others.
fn doubles(format: vk::Format) -> Option<u32> {
    match format {
        vk::Format::R64_SFLOAT => Some(1),
        vk::Format::R64G64_SFLOAT => Some(2),
        vk::Format::R64G64B64_SFLOAT => Some(3),
        vk::Format::R64G64B64A64_SFLOAT => Some(4),
        _ => None,
    }
}

/// Whether `format`'s texels or attributes are `kind` in shaders.
fn same_numbers(kind: ScalarKind, format: vk::Format) -> bool {
    let expected = match integers(format) {
        Integers::None => ScalarKind::Float,
        Integers::Signed => ScalarKind::Sint,
        Integers::Unsigned => ScalarKind::Uint,
    };
    kind == expected
}

/// Checks `vertex` writes every value `fragment` reads, as the same type.
fn check_passed(
    vertex: &EntryInterface,
    fragment: &EntryInterface,
    narrower_inputs: bool,
) -> Result<(), InterfaceError> {
    let side = Side::input(ShaderStage::Fragment);
    for input in &fragment.inputs {
        let output = vertex
            .outputs
            .iter()
            .find(|output| output.location == input.location)
            .ok_or_else(|| side.refuse(input.location, "isn't written by the vertex shader"))?;
        let narrower = narrower_inputs && (2..output.components).contains(&input.components);
        let fits = narrower || output.components == input.components;
        if output.scalar != input.scalar || !fits {
            let problem = "is another type in the vertex shader";
            return Err(side.refuse(input.location, problem));
        }
    }
    Ok(())
}

/// Checks each color target holds the numbers `fragment` writes to it, and
/// that alpha to coverage has an alpha to read.
fn check_targets(fragment: &EntryInterface, state: &RenderState<'_>) -> Result<(), InterfaceError> {
    let side = Side::output(ShaderStage::Fragment);
    for output in &fragment.outputs {
        // Values without a target are dropped.
        let format = state
            .colors
            .get(output.location as usize)
            .map_or(vk::Format::UNDEFINED, |color| color.format);
        if format != vk::Format::UNDEFINED && !same_numbers(output.scalar.kind, format) {
            let problem = "is another type of number in the color target";
            return Err(side.refuse(output.location, problem));
        }
    }
    let writes_alpha = fragment.outputs.iter().any(|output| {
        output.location == 0 && output.components == 4 && output.blend_source != Some(1)
    });
    if state.alpha_to_coverage && !writes_alpha {
        return Err(side.refuse(0, "has no alpha for alpha to coverage"));
    }
    Ok(())
}
