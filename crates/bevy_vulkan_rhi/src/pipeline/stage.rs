//! Shader stages: SPIR-V checks, specialization constants, create flags,
//! and the raw stage infos built from them. No Vulkan calls.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::CStr;

use ash::vk;

use super::{PipelineError, ShaderModule};

const SPIRV_MAGIC: u32 = 0x0723_0203;
/// Words in a SPIR-V module header.
const SPIRV_HEADER_WORDS: usize = 5;

/// Checks `words` start with a SPIR-V header. The driver and validation
/// layer check the rest; this catches the wrong file or a byte-swapped one.
pub fn check_spirv(words: &[u32]) -> Result<(), PipelineError> {
    if words.len() < SPIRV_HEADER_WORDS {
        return Err(PipelineError::InvalidSpirv("shorter than a SPIR-V header"));
    }
    if words[0] != SPIRV_MAGIC {
        return Err(PipelineError::InvalidSpirv("no SPIR-V magic number"));
    }
    Ok(())
}

/// SPIR-V bytes, as from a file, in little-endian words.
pub fn spirv_words(bytes: &[u8]) -> Result<Vec<u32>, PipelineError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(PipelineError::InvalidSpirv("not a whole number of words"));
    }
    let words = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    Ok(words)
}

/// Specialization constant values by constant ID.
#[derive(Clone, Debug, Default)]
pub struct Specialization {
    entries: Vec<vk::SpecializationMapEntry>,
    data: Vec<u8>,
}

impl Specialization {
    /// With `id` set to a `uint`.
    #[must_use]
    pub fn u32(self, id: u32, value: u32) -> Self {
        self.put(id, &value.to_ne_bytes())
    }

    /// With `id` set to an `int`.
    #[must_use]
    pub fn i32(self, id: u32, value: i32) -> Self {
        self.put(id, &value.to_ne_bytes())
    }

    /// With `id` set to a `float`.
    #[must_use]
    pub fn f32(self, id: u32, value: f32) -> Self {
        self.put(id, &value.to_ne_bytes())
    }

    /// With `id` set to a `bool`, which SPIR-V reads as a 32-bit value.
    #[must_use]
    pub fn bool(self, id: u32, value: bool) -> Self {
        let raw = if value { vk::TRUE } else { vk::FALSE };
        self.put(id, &raw.to_ne_bytes())
    }

    /// With `id` set to a 64-bit `uint64_t`.
    #[must_use]
    pub fn u64(self, id: u32, value: u64) -> Self {
        self.put(id, &value.to_ne_bytes())
    }

    /// With `id` set to a `double`.
    #[must_use]
    pub fn f64(self, id: u32, value: f64) -> Self {
        self.put(id, &value.to_ne_bytes())
    }

    /// The map entries, in the order constants were first set.
    pub fn entries(&self) -> &[vk::SpecializationMapEntry] {
        &self.entries
    }

    /// The packed values.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Sets `id`, rebuilding the packing so a replaced value may change size.
    fn put(self, id: u32, bytes: &[u8]) -> Self {
        let mut values: Vec<(u32, Vec<u8>)> = self
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.constant_id,
                    self.data[entry.offset as usize..][..entry.size].to_vec(),
                )
            })
            .collect();
        match values.iter_mut().find(|(existing, _)| *existing == id) {
            Some((_, value)) => *value = bytes.to_vec(),
            None => values.push((id, bytes.to_vec())),
        }
        let mut packed = Self::default();
        for (constant_id, value) in values {
            let offset = u32::try_from(packed.data.len()).unwrap_or(u32::MAX);
            packed.entries.push(vk::SpecializationMapEntry {
                constant_id,
                offset,
                size: value.len(),
            });
            packed.data.extend_from_slice(&value);
        }
        packed
    }
}

/// Splits 64-bit create flags into the legacy 32-bit flags, plus the full
/// flags to chain when any bit is past 32, which needs `VK_KHR_maintenance5`.
pub fn split_flags(
    flags: vk::PipelineCreateFlags2KHR,
    maintenance5: bool,
) -> Result<(vk::PipelineCreateFlags, Option<vk::PipelineCreateFlags2KHR>), PipelineError> {
    match u32::try_from(flags.as_raw()) {
        Ok(legacy) => Ok((vk::PipelineCreateFlags::from_raw(legacy), None)),
        Err(_) if maintenance5 => Ok((vk::PipelineCreateFlags::empty(), Some(flags))),
        Err(_) => Err(PipelineError::NeedsExtension("VK_KHR_maintenance5")),
    }
}

/// Where a stage's code comes from.
#[derive(Clone, Copy, Debug)]
pub enum ShaderCode<'a> {
    /// A shader module.
    Module(&'a Arc<ShaderModule>),
    /// SPIR-V words given straight to the pipeline, which needs
    /// `VK_KHR_maintenance5`.
    Words(&'a [u32]),
}

/// One shader stage of a pipeline.
#[derive(Clone, Copy, Debug)]
pub struct ShaderStage<'a> {
    /// The stage.
    pub stage: vk::ShaderStageFlags,
    /// The code.
    pub code: ShaderCode<'a>,
    /// The entry point's name.
    pub entry: &'a CStr,
    /// Specialization constants, if any.
    pub specialization: Option<&'a Specialization>,
}

impl<'a> ShaderStage<'a> {
    /// The `main` entry point of `module` for `stage`, unspecialized.
    pub fn new(stage: vk::ShaderStageFlags, module: &'a Arc<ShaderModule>) -> Self {
        Self {
            stage,
            code: ShaderCode::Module(module),
            entry: c"main",
            specialization: None,
        }
    }

    /// The `main` entry point of SPIR-V `words` given straight to the
    /// pipeline for `stage`, unspecialized; needs `VK_KHR_maintenance5`.
    pub fn inline(stage: vk::ShaderStageFlags, words: &'a [u32]) -> Self {
        Self {
            stage,
            code: ShaderCode::Words(words),
            entry: c"main",
            specialization: None,
        }
    }
}

/// Raw stage infos with everything they point to.
pub(super) struct RawStages<'a> {
    specializations: Vec<vk::SpecializationInfo<'a>>,
    inline_code: Vec<vk::ShaderModuleCreateInfo<'a>>,
    stages: &'a [ShaderStage<'a>],
}

impl<'a> RawStages<'a> {
    /// Checks `stages` and gathers what their infos point to.
    pub fn new(stages: &'a [ShaderStage<'a>], maintenance5: bool) -> Result<Self, PipelineError> {
        let mut specializations = Vec::new();
        let mut inline_code = Vec::new();
        for stage in stages {
            if let Some(constants) = stage.specialization {
                specializations.push(
                    vk::SpecializationInfo::default()
                        .map_entries(constants.entries())
                        .data(constants.data()),
                );
            }
            if let ShaderCode::Words(words) = stage.code {
                if !maintenance5 {
                    return Err(PipelineError::NeedsExtension("VK_KHR_maintenance5"));
                }
                check_spirv(words)?;
                inline_code.push(vk::ShaderModuleCreateInfo::default().code(words));
            }
        }
        Ok(Self {
            specializations,
            inline_code,
            stages,
        })
    }

    /// The stage infos.
    pub fn infos(&mut self) -> Vec<vk::PipelineShaderStageCreateInfo<'_>> {
        let mut specializations = self.specializations.iter();
        let mut inline_code = self.inline_code.iter_mut();
        let mut infos = Vec::with_capacity(self.stages.len());
        for stage in self.stages {
            let mut info = vk::PipelineShaderStageCreateInfo::default()
                .stage(stage.stage)
                .name(stage.entry);
            if stage.specialization.is_some()
                && let Some(constants) = specializations.next()
            {
                info = info.specialization_info(constants);
            }
            info = match stage.code {
                ShaderCode::Module(module) => info.module(module.raw()),
                ShaderCode::Words(_) => match inline_code.next() {
                    Some(code) => info.push_next(code),
                    None => unreachable!("one module info is gathered per inline stage"),
                },
            };
            infos.push(info);
        }
        infos
    }
}
