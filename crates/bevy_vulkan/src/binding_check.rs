//! Checks that what shaders declare of their bindings fits Bevy's layouts, which
//! say more than Vulkan's: the dimension and kind of textures, the format and
//! access of storage, and how large buffers are at least. Vulkan leaves it
//! undefined what happens if the descriptors bound later aren't what a shader
//! declares.

use bevy_material::descriptor::BindGroupLayoutDescriptor;
use naga::{ImageClass, ScalarKind, ShaderStage, StorageAccess};
use wgpu_naga_bridge::map_storage_format_to_naga;
use wgpu_types as wgt;

use crate::interface_check::InterfaceError;
use crate::shader_interface::{EntryInterface, ResourceType, ShaderResource};

/// Checks each binding that the `stage` with this interface uses against its entry
/// in `groups`, as wgpu does. [`crate::interface_check`] checks that it has one,
/// of the right type.
pub fn check_bindings(
    stage: ShaderStage,
    shader: &EntryInterface,
    groups: &[BindGroupLayoutDescriptor],
) -> Result<(), InterfaceError> {
    for resource in &shader.resources {
        let entry = groups.get(resource.group as usize).and_then(|group| {
            let mut entries = group.entries.iter();
            entries.find(|entry| entry.binding == resource.binding)
        });
        let checked = entry.map_or(Ok(()), |entry| check_binding(resource, &entry.ty));
        checked.map_err(|problem| InterfaceError::Resource {
            stage,
            group: resource.group,
            binding: resource.binding,
            problem,
        })?;
    }
    Ok(())
}

/// Checks `resource` fits `layout`. What are different types of descriptor
/// passes.
fn check_binding(resource: &ShaderResource, layout: &wgt::BindingType) -> Result<(), &'static str> {
    match (resource.ty, layout) {
        (
            ResourceType::Buffer { size, written },
            wgt::BindingType::Buffer {
                ty,
                min_binding_size,
                ..
            },
        ) => check_buffer(
            size,
            written,
            *ty,
            min_binding_size.map_or(u64::MAX, u64::from),
        ),
        (ResourceType::Sampler { comparison }, wgt::BindingType::Sampler(kind)) => {
            let compares = *kind == wgt::SamplerBindingType::Comparison;
            holds(
                comparison == compares,
                "compares in only one of the shader and the layout",
            )
        }
        (
            ResourceType::Texture { dimension, class },
            wgt::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled,
            },
        ) => {
            check_dimension(dimension, *view_dimension)?;
            holds(
                class == sampled_class(*sample_type, *multisampled),
                "holds other samples in the layout",
            )
        }
        (
            ResourceType::Texture { dimension, class },
            wgt::BindingType::StorageTexture {
                access,
                format,
                view_dimension,
            },
        ) => {
            check_dimension(dimension, *view_dimension)?;
            check_storage(class, *access, *format)
        }
        _ => Ok(()),
    }
}

fn holds(fits: bool, problem: &'static str) -> Result<(), &'static str> {
    if fits {
        Ok(())
    } else {
        Err(problem)
    }
}

/// Checks a buffer of `size` bytes that is `written` if so declared. Without a
/// `smallest` size in the layout, it is the most there is.
fn check_buffer(
    size: u64,
    written: bool,
    layout: wgt::BufferBindingType,
    smallest: u64,
) -> Result<(), &'static str> {
    let read_only = layout == wgt::BufferBindingType::Storage { read_only: true };
    holds(!(written && read_only), "is read-only in the layout")?;
    holds(
        size <= smallest,
        "is larger than the layout's smallest size",
    )
}

fn check_dimension(
    shader: Option<wgt::TextureViewDimension>,
    layout: wgt::TextureViewDimension,
) -> Result<(), &'static str> {
    holds(
        shader == Some(layout),
        "has another dimension in the layout",
    )
}

/// The class of a texture with these samples.
fn sampled_class(samples: wgt::TextureSampleType, multi: bool) -> ImageClass {
    let kind = match samples {
        wgt::TextureSampleType::Depth => return ImageClass::Depth { multi },
        wgt::TextureSampleType::Float { .. } => ScalarKind::Float,
        wgt::TextureSampleType::Sint => ScalarKind::Sint,
        wgt::TextureSampleType::Uint => ScalarKind::Uint,
    };
    ImageClass::Sampled { kind, multi }
}

/// Checks a storage texture of `class` has the layout's `format`, and only the
/// access it allows.
fn check_storage(
    class: ImageClass,
    access: wgt::StorageTextureAccess,
    format: wgt::TextureFormat,
) -> Result<(), &'static str> {
    let ImageClass::Storage {
        format: declared,
        access: used,
    } = class
    else {
        return Ok(());
    };
    holds(
        map_storage_format_to_naga(format) == Some(declared),
        "has another format in the layout",
    )?;
    let load_store = StorageAccess::LOAD | StorageAccess::STORE;
    let allowed = match access {
        wgt::StorageTextureAccess::ReadOnly => StorageAccess::LOAD,
        wgt::StorageTextureAccess::WriteOnly => StorageAccess::STORE,
        wgt::StorageTextureAccess::ReadWrite => load_store,
        wgt::StorageTextureAccess::Atomic => load_store | StorageAccess::ATOMIC,
    };
    holds(
        allowed.contains(used),
        "is accessed in a way the layout doesn't allow",
    )
}
