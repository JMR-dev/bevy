//! Making shader objects, alone or linked, reading their binaries, and
//! destroying them.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;
use ash::vk::ShaderCreateFlagsEXT as F;

use super::binary::ShaderBinary;
use super::rules::{
    check_create_flags, check_link, check_next_stage, missing_stage_feature, LinkEntry,
};
use crate::capabilities::capability::Feature;
use crate::descriptor::PipelineLayout;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};
use crate::pipeline::{check_spirv, PipelineError, Specialization};

/// Where a shader object's code comes from.
#[derive(Clone, Copy, Debug)]
pub enum ShaderObjectCode<'a> {
    /// SPIR-V words.
    Spirv(&'a [u32]),
    /// A binary from [`ShaderObject::binary`] on a compatible device.
    Binary(&'a ShaderBinary),
}

/// What a shader object is made from.
#[derive(Clone, Copy, Debug)]
pub struct ShaderObjectDesc<'a> {
    /// A debug name.
    pub name: &'a str,
    /// The shader's one stage.
    pub stage: vk::ShaderStageFlags,
    /// The stages that may follow it when bound.
    pub next_stage: vk::ShaderStageFlags,
    /// The code.
    pub code: ShaderObjectCode<'a>,
    /// The entry point's name.
    pub entry: &'a CStr,
    /// The set layouts and push constant ranges the shader uses; the
    /// shader retains it.
    pub layout: &'a Arc<PipelineLayout>,
    /// Specialization constants, if any.
    pub specialization: Option<&'a Specialization>,
    /// Create flags, each for its stages and feature. Linking is
    /// [`ShaderObject::linked`]'s to set.
    pub flags: vk::ShaderCreateFlagsEXT,
}

impl<'a> ShaderObjectDesc<'a> {
    /// The `main` entry point of `code` for `stage`, followed by nothing,
    /// unspecialized and without flags.
    pub fn new(
        name: &'a str,
        stage: vk::ShaderStageFlags,
        code: ShaderObjectCode<'a>,
        layout: &'a Arc<PipelineLayout>,
    ) -> Self {
        Self {
            name,
            stage,
            next_stage: vk::ShaderStageFlags::empty(),
            code,
            entry: c"main",
            layout,
            specialization: None,
            flags: vk::ShaderCreateFlagsEXT::empty(),
        }
    }

    /// The same, followed by `next_stage`.
    #[must_use]
    pub fn followed_by(self, next_stage: vk::ShaderStageFlags) -> Self {
        Self { next_stage, ..self }
    }
}

/// A shader object. Bind it with
/// [`crate::commands::CommandRecorder::bind_shaders`].
#[derive(Debug)]
pub struct ShaderObject {
    raw: vk::ShaderEXT,
    stage: vk::ShaderStageFlags,
    linked: bool,
    layout: Arc<PipelineLayout>,
    device: Arc<DeviceShared>,
}

impl ShaderObject {
    /// One shader, compiled alone. Needs `shaderObject`.
    ///
    /// # Safety
    ///
    /// The code must be valid for the device: SPIR-V as a compiler or
    /// `spirv-val` leaves it, or a binary's bytes as
    /// [`ShaderObject::binary`] gave them. Only the SPIR-V header is
    /// checked, and drivers trust the rest: malformed code can crash one
    /// or use up its memory.
    ///
    /// The description must also fit the code, as a stage must for
    /// [`crate::pipeline::Pipeline::compute`]: its entry point, constants
    /// and layout. A binary needs the ones it was made with.
    pub unsafe fn new(desc: &ShaderObjectDesc<'_>) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: the caller vouches for the code and its description.
        let mut made = unsafe { create(core::slice::from_ref(desc), F::empty()) }?;
        made.pop()
            .ok_or_else(|| PipelineError::Invalid("the driver returned no shader").into())
    }

    /// Shaders compiled together, which drivers may optimize across, in
    /// the order of `descs`. They are each a different graphics or mesh
    /// stage, and all SPIR-V or all binaries. Each names the next one's
    /// stage as its [`ShaderObjectDesc::next_stage`].
    ///
    /// # Safety
    ///
    /// As for [`ShaderObject::new`], for each. Each shader must read only
    /// what the one before it writes.
    pub unsafe fn linked(descs: &[ShaderObjectDesc<'_>]) -> Result<Vec<Arc<Self>>, VulkanError> {
        let entries: Vec<_> = descs
            .iter()
            .map(|desc| LinkEntry {
                stage: desc.stage,
                next_stage: desc.next_stage,
                flags: desc.flags,
                binary: matches!(desc.code, ShaderObjectCode::Binary(_)),
            })
            .collect();
        check_link(&entries)?;
        // SAFETY: the caller vouches for the code and the descriptions.
        unsafe { create(descs, F::LINK_STAGE) }
    }

    /// The raw handle.
    pub fn raw(&self) -> vk::ShaderEXT {
        self.raw
    }

    /// The shader's stage.
    pub fn stage(&self) -> vk::ShaderStageFlags {
        self.stage
    }

    /// Whether it was made linked with other shaders.
    pub fn is_linked(&self) -> bool {
        self.linked
    }

    /// The layout it was made with.
    pub fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }

    pub(crate) fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// What the driver compiled the shader into, to make it again later
    /// without compiling.
    pub fn binary(&self) -> Result<ShaderBinary, VulkanError> {
        let fns = shader_object_fns(&self.device)?;
        let get = fns.fp().get_shader_binary_data_ext;
        ShaderBinary::read_with(|size, data| {
            // SAFETY: the shader belongs to the device the functions were
            // loaded for, and `data` is null or points to `size` writable
            // bytes on a 16-byte boundary.
            unsafe { get(fns.device(), self.raw, size, data.cast()) }
        })
        .during("vkGetShaderBinaryDataEXT")
    }
}

impl Drop for ShaderObject {
    fn drop(&mut self) {
        // The functions are loaded: the shader was made through them.
        if let Some(fns) = self.device.extension_fns.shader_object.as_ref() {
            // SAFETY: the last `Arc` is gone, so no list still binds it.
            unsafe { fns.destroy_shader(self.raw, None) };
        }
    }
}

/// The shader object functions; needs `shaderObject`.
pub(crate) fn shader_object_fns(
    device: &DeviceShared,
) -> Result<&ash::ext::shader_object::Device, PipelineError> {
    if !device.has(Feature::SHADER_OBJECT) {
        return Err(PipelineError::FeatureNotEnabled(
            Feature::SHADER_OBJECT.name(),
        ));
    }
    device
        .extension_fns
        .shader_object
        .as_ref()
        .ok_or(PipelineError::NeedsExtension("VK_EXT_shader_object"))
}

/// Makes the shaders of `descs` in one call, with `link` added to each.
///
/// # Safety
///
/// As for [`ShaderObject::new`], for each.
unsafe fn create(
    descs: &[ShaderObjectDesc<'_>],
    link: F,
) -> Result<Vec<Arc<ShaderObject>>, VulkanError> {
    let first = descs
        .first()
        .ok_or(PipelineError::Invalid("no shaders to make"))?;
    let device = first.layout.device();
    let fns = shader_object_fns(device)?;
    for desc in descs {
        check_desc(device, desc)?;
    }
    let set_layouts: Vec<Vec<vk::DescriptorSetLayout>> = descs
        .iter()
        .map(|desc| desc.layout.set_layouts().iter().map(|l| l.raw()).collect())
        .collect();
    let constants: Vec<Option<vk::SpecializationInfo<'_>>> = descs
        .iter()
        .map(|desc| {
            desc.specialization.map(|constants| {
                vk::SpecializationInfo::default()
                    .map_entries(constants.entries())
                    .data(constants.data())
            })
        })
        .collect();
    let infos: Vec<_> = descs
        .iter()
        .zip(&set_layouts)
        .zip(&constants)
        .map(|((desc, sets), constants)| create_info(desc, sets, constants.as_ref(), link))
        .collect();
    // SAFETY: the infos and everything they point to outlive the call; the
    // layouts belong to this device, the descriptions were checked, and the
    // caller vouches for the code and that it fits them.
    let result = unsafe { fns.create_shaders(&infos, None) };
    let raws = take_all(fns, result)?;
    let made: Vec<_> = descs
        .iter()
        .zip(raws)
        .map(|(desc, raw)| {
            Arc::new(ShaderObject {
                raw,
                stage: desc.stage,
                linked: !link.is_empty(),
                layout: desc.layout.clone(),
                device: device.clone(),
            })
        })
        .collect();
    for (desc, shader) in descs.iter().zip(&made) {
        // SAFETY: the shader was just made on this device.
        unsafe { device.set_object_name(shader.raw, desc.name) }?;
    }
    Ok(made)
}

fn check_desc(
    device: &Arc<DeviceShared>,
    desc: &ShaderObjectDesc<'_>,
) -> Result<(), PipelineError> {
    let refusal = PipelineError::Invalid("shaders made together share a device");
    device.require_same(desc.layout.device(), refusal)?;
    let has = |needed| device.has(needed);
    check_next_stage(desc.stage, desc.next_stage)?;
    if let Some(feature) = missing_stage_feature(desc.stage | desc.next_stage, has) {
        return Err(PipelineError::FeatureNotEnabled(feature));
    }
    check_create_flags(desc.stage, desc.flags, has)?;
    match desc.code {
        ShaderObjectCode::Spirv(words) => check_spirv(words),
        ShaderObjectCode::Binary(binary) if binary.bytes().is_empty() => {
            Err(PipelineError::Invalid("the shader binary is empty"))
        }
        ShaderObjectCode::Binary(_) => Ok(()),
    }
}

fn create_info<'a>(
    desc: &ShaderObjectDesc<'a>,
    set_layouts: &'a [vk::DescriptorSetLayout],
    constants: Option<&'a vk::SpecializationInfo<'a>>,
    link: F,
) -> vk::ShaderCreateInfoEXT<'a> {
    let mut info = vk::ShaderCreateInfoEXT::default()
        .flags(desc.flags | link)
        .stage(desc.stage)
        .next_stage(desc.next_stage)
        .name(desc.entry)
        .set_layouts(set_layouts)
        .push_constant_ranges(desc.layout.push_constant_ranges());
    info = match desc.code {
        ShaderObjectCode::Spirv(words) => {
            let mut info = info.code_type(vk::ShaderCodeTypeEXT::SPIRV);
            // Vulkan takes SPIR-V as a byte size and a pointer to words;
            // `words` outlives the call.
            info.code_size = size_of_val(words);
            info.p_code = words.as_ptr().cast();
            info
        }
        ShaderObjectCode::Binary(binary) => info
            .code_type(vk::ShaderCodeTypeEXT::BINARY)
            .code(binary.bytes()),
    };
    if let Some(constants) = constants {
        info = info.specialization_info(constants);
    }
    info
}

/// The shaders a create call made, or its error once every shader it did
/// make is destroyed.
fn take_all(
    fns: &ash::ext::shader_object::Device,
    result: Result<Vec<vk::ShaderEXT>, (Vec<vk::ShaderEXT>, vk::Result)>,
) -> Result<Vec<vk::ShaderEXT>, VulkanError> {
    match result {
        Ok(shaders) if shaders.contains(&vk::ShaderEXT::null()) => {
            destroy_made(fns, shaders);
            Err(PipelineError::Invalid("the driver returned a null shader").into())
        }
        Ok(shaders) => Ok(shaders),
        Err((shaders, code)) => {
            destroy_made(fns, shaders);
            if code == vk::Result::INCOMPATIBLE_SHADER_BINARY_EXT {
                return Err(PipelineError::IncompatibleBinary.into());
            }
            Err(code).during("vkCreateShadersEXT")
        }
    }
}

/// Destroys the non-null shaders of a create call being given up on.
fn destroy_made(fns: &ash::ext::shader_object::Device, shaders: Vec<vk::ShaderEXT>) {
    for shader in shaders.into_iter().filter(|s| *s != vk::ShaderEXT::null()) {
        // SAFETY: the shaders were never returned to a caller, so nothing
        // has used them.
        unsafe { fns.destroy_shader(shader, None) };
    }
}
