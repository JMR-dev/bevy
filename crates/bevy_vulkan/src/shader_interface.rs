//! What a shader entry point needs from the rest of its pipeline, read from
//! naga's module before it becomes SPIR-V.

use alloc::vec::Vec;

use ash::vk;
use naga::valid::{FunctionInfo, ModuleInfo};
use naga::{AddressSpace, ImageClass, ImageDimension, StorageAccess, TypeInner};
use wgpu_types::TextureViewDimension;

use crate::type_sizes::end_of_type;
use crate::workgroup_memory::workgroup_memory;

/// What one entry point uses, takes and gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryInterface {
    /// The descriptors it uses.
    pub resources: Vec<ShaderResource>,
    /// Bytes of push constants it uses: where the last one ends.
    pub push_constant_size: u32,
    /// What it reads by location.
    pub inputs: Vec<Varying>,
    /// What it writes by location.
    pub outputs: Vec<Varying>,
    /// Its workgroup's size; zeros outside compute.
    pub workgroup_size: [u32; 3],
    /// Bytes of workgroup memory its module declares, with padding. Variables
    /// it doesn't use count too, in the SPIR-V 1.3 written here.
    pub workgroup_memory: u64,
}

/// A descriptor binding a shader uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderResource {
    /// The descriptor set.
    pub group: u32,
    /// The binding in the set.
    pub binding: u32,
    /// The kind of descriptor; buffers never count as dynamic.
    pub kind: vk::DescriptorType,
    /// How many descriptors it declares, or `None` for an array without a
    /// size.
    pub count: Option<u32>,
    /// What each is declared as.
    pub ty: ResourceType,
}

/// What a shader declares of a descriptor beyond its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceType {
    /// A uniform or storage buffer.
    Buffer {
        /// Bytes it has at least, with one element of an array without a size.
        size: u64,
        /// Whether the shader may write to it.
        written: bool,
    },
    /// A sampler.
    Sampler {
        /// Whether it compares.
        comparison: bool,
    },
    /// A sampled or storage texture.
    Texture {
        /// The dimension of its views; `None` for one that views can't have.
        dimension: Option<TextureViewDimension>,
        /// What it holds.
        class: ImageClass,
    },
    /// An acceleration structure.
    Other,
}

/// A value a shader reads or writes at a location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Varying {
    /// The location.
    pub location: u32,
    /// What each component is.
    pub scalar: naga::Scalar,
    /// How many components it has.
    pub components: u32,
    /// The blend source it feeds, in shaders with two.
    pub blend_source: Option<u32>,
}

impl EntryInterface {
    /// The interface of `module`'s entry point `index`, which `info`
    /// validated.
    pub fn of(module: &naga::Module, info: &ModuleInfo, index: usize) -> Self {
        let entry = &module.entry_points[index];
        let uses = info.get_entry_point(index);
        let inputs = entry.function.arguments.iter();
        let outputs = entry.function.result.iter();
        Self {
            resources: resources(module, uses),
            push_constant_size: push_constant_size(module, uses),
            inputs: inputs
                .flat_map(|input| varyings(module, input.binding.as_ref(), input.ty))
                .collect(),
            outputs: outputs
                .flat_map(|output| varyings(module, output.binding.as_ref(), output.ty))
                .collect(),
            workgroup_size: entry.workgroup_size,
            workgroup_memory: workgroup_memory(module),
        }
    }
}

/// The global variables a function and those it calls use.
fn used<'a>(
    module: &'a naga::Module,
    uses: &'a FunctionInfo,
) -> impl Iterator<Item = &'a naga::GlobalVariable> {
    module
        .global_variables
        .iter()
        .filter(|&(handle, _)| !uses[handle].is_empty())
        .map(|(_, variable)| variable)
}

fn resources(module: &naga::Module, uses: &FunctionInfo) -> Vec<ShaderResource> {
    used(module, uses)
        .filter_map(|variable| {
            let binding = variable.binding?;
            let (ty, count) = match module.types[variable.ty].inner {
                TypeInner::BindingArray { base, size } => (base, array_length(size)),
                _ => (variable.ty, Some(1)),
            };
            Some(ShaderResource {
                group: binding.group,
                binding: binding.binding,
                kind: descriptor_type(variable.space, &module.types[ty].inner),
                count,
                ty: resource_type(module, variable.space, ty),
            })
        })
        .collect()
}

/// An array's length, or `None` when it has no size of its own.
fn array_length(size: naga::ArraySize) -> Option<u32> {
    match size {
        naga::ArraySize::Constant(length) => Some(length.get()),
        // naga writes no SPIR-V for a size that is still an override.
        naga::ArraySize::Pending(_) | naga::ArraySize::Dynamic => None,
    }
}

fn descriptor_type(space: AddressSpace, ty: &TypeInner) -> vk::DescriptorType {
    match (space, ty) {
        (AddressSpace::Uniform, _) => vk::DescriptorType::UNIFORM_BUFFER,
        (_, TypeInner::Sampler { .. }) => vk::DescriptorType::SAMPLER,
        (
            _,
            TypeInner::Image {
                class: ImageClass::Storage { .. },
                ..
            },
        ) => vk::DescriptorType::STORAGE_IMAGE,
        (_, TypeInner::Image { .. }) => vk::DescriptorType::SAMPLED_IMAGE,
        (_, TypeInner::AccelerationStructure { .. }) => {
            vk::DescriptorType::ACCELERATION_STRUCTURE_KHR
        }
        _ => vk::DescriptorType::STORAGE_BUFFER,
    }
}

/// What a variable of type `ty` in `space` is declared as.
fn resource_type(
    module: &naga::Module,
    space: AddressSpace,
    ty: naga::Handle<naga::Type>,
) -> ResourceType {
    match module.types[ty].inner {
        TypeInner::Sampler { comparison } => ResourceType::Sampler { comparison },
        TypeInner::Image {
            dim,
            arrayed,
            class,
        } => ResourceType::Texture {
            dimension: view_dimension(dim, arrayed),
            class,
        },
        TypeInner::AccelerationStructure { .. } => ResourceType::Other,
        _ => ResourceType::Buffer {
            size: end_of_type(module, ty),
            written: matches!(
                space,
                AddressSpace::Storage { access } if access.contains(StorageAccess::STORE)
            ),
        },
    }
}

/// The dimension of views of such an image, if there can be any.
fn view_dimension(dimension: ImageDimension, arrayed: bool) -> Option<TextureViewDimension> {
    match (dimension, arrayed) {
        (ImageDimension::D1, false) => Some(TextureViewDimension::D1),
        (ImageDimension::D2, false) => Some(TextureViewDimension::D2),
        (ImageDimension::D2, true) => Some(TextureViewDimension::D2Array),
        (ImageDimension::D3, false) => Some(TextureViewDimension::D3),
        (ImageDimension::Cube, false) => Some(TextureViewDimension::Cube),
        (ImageDimension::Cube, true) => Some(TextureViewDimension::CubeArray),
        (ImageDimension::D1 | ImageDimension::D3, true) => None,
    }
}

/// Where push constants end; an end past 32 bits counts as the most.
fn push_constant_size(module: &naga::Module, uses: &FunctionInfo) -> u32 {
    let end = used(module, uses)
        .filter(|variable| variable.space == AddressSpace::Immediate)
        .map(|variable| end_of_type(module, variable.ty))
        .max()
        .unwrap_or(0);
    u32::try_from(end).unwrap_or(u32::MAX)
}

/// The values at locations in an argument or result of type `ty`: itself
/// if bound to one, or a struct's members that are.
fn varyings(
    module: &naga::Module,
    binding: Option<&naga::Binding>,
    ty: naga::Handle<naga::Type>,
) -> Vec<Varying> {
    match &module.types[ty].inner {
        TypeInner::Struct { members, .. } => members
            .iter()
            .filter_map(|member| varying(module, member.binding.as_ref(), member.ty))
            .collect(),
        _ => varying(module, binding, ty).into_iter().collect(),
    }
}

fn varying(
    module: &naga::Module,
    binding: Option<&naga::Binding>,
    ty: naga::Handle<naga::Type>,
) -> Option<Varying> {
    let Some(&naga::Binding::Location {
        location,
        blend_src,
        ..
    }) = binding
    else {
        return None;
    };
    // naga lets only scalars and vectors have locations.
    let (scalar, components) = match module.types[ty].inner {
        TypeInner::Scalar(scalar) => (scalar, 1),
        TypeInner::Vector { size, scalar } => (scalar, size as u32),
        _ => return None,
    };
    Some(Varying {
        location,
        scalar,
        components,
        blend_source: blend_src,
    })
}
