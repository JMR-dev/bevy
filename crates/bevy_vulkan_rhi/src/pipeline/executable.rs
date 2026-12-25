//! What a driver compiled a pipeline into (`VK_KHR_pipeline_executable_properties`):
//! its executables, their statistics and internal representations.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{c_char, CStr};

use ash::vk;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::{Pipeline, PipelineError};
use crate::capabilities::capability::Feature;
use crate::error::{VkResultExt, VulkanError};

/// One executable the driver compiled a pipeline into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineExecutable {
    /// The stages it runs.
    pub stages: vk::ShaderStageFlags,
    /// The driver's short name for it.
    pub name: String,
    /// The driver's description.
    pub description: String,
    /// The subgroup size it runs with.
    pub subgroup_size: u32,
}

/// A statistic's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatisticValue {
    /// A flag.
    Bool(bool),
    /// A signed count.
    I64(i64),
    /// An unsigned count.
    U64(u64),
    /// A measure.
    F64(f64),
}

/// A statistic about one executable, such as its register count.
#[derive(Clone, Debug, PartialEq)]
pub struct ExecutableStatistic {
    /// The driver's name for it.
    pub name: String,
    /// The driver's description.
    pub description: String,
    /// The value; `None` for a format newer than this crate.
    pub value: Option<StatisticValue>,
}

/// The driver's text or binary form of one executable at some stage of
/// compiling it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalRepresentation {
    /// The driver's name for it.
    pub name: String,
    /// The driver's description.
    pub description: String,
    /// Whether `data` is text, ending in a nul.
    pub is_text: bool,
    /// The representation.
    pub data: Vec<u8>,
}

impl Pipeline {
    /// The executables the driver compiled the pipeline into. Needs
    /// `pipelineExecutableInfo`.
    pub fn executables(&self) -> Result<Vec<PipelineExecutable>, VulkanError> {
        let functions = self.executable_fns()?;
        let info = vk::PipelineInfoKHR::default().pipeline(self.raw());
        // SAFETY: the feature is on, and the pipeline belongs to the device.
        let raw = unsafe { functions.get_pipeline_executable_properties(&info) }
            .during("vkGetPipelineExecutablePropertiesKHR")?;
        Ok(raw
            .iter()
            .map(|executable| PipelineExecutable {
                stages: executable.stages,
                name: text(&executable.name),
                description: text(&executable.description),
                subgroup_size: executable.subgroup_size,
            })
            .collect())
    }

    /// The statistics of executable `index`. The pipeline must have been
    /// made with `CAPTURE_STATISTICS`.
    pub fn executable_statistics(
        &self,
        index: u32,
    ) -> Result<Vec<ExecutableStatistic>, VulkanError> {
        let info = self.executable_info(index, F::CAPTURE_STATISTICS)?;
        let functions = self.executable_fns()?;
        // SAFETY: the feature is on, the pipeline was made to capture
        // statistics, and `index` names one of its executables.
        let raw = unsafe { functions.get_pipeline_executable_statistics(&info) }
            .during("vkGetPipelineExecutableStatisticsKHR")?;
        Ok(raw
            .iter()
            .map(|statistic| ExecutableStatistic {
                name: text(&statistic.name),
                description: text(&statistic.description),
                value: statistic_value(statistic.format, statistic.value),
            })
            .collect())
    }

    /// The internal representations of executable `index`. The pipeline
    /// must have been made with `CAPTURE_INTERNAL_REPRESENTATIONS`.
    pub fn executable_internal_representations(
        &self,
        index: u32,
    ) -> Result<Vec<InternalRepresentation>, VulkanError> {
        let info = self.executable_info(index, F::CAPTURE_INTERNAL_REPRESENTATIONS)?;
        let functions = self.executable_fns()?;
        let call = "vkGetPipelineExecutableInternalRepresentationsKHR";
        // SAFETY: the feature is on, the pipeline was made to capture
        // representations, and `index` names one of its executables.
        let mut raw = unsafe { functions.get_pipeline_executable_internal_representations(&info) }
            .during(call)?;
        let mut buffers: Vec<Vec<u8>> = raw.iter().map(|each| vec![0; each.data_size]).collect();
        for (each, buffer) in raw.iter_mut().zip(&mut buffers) {
            each.p_data = buffer.as_mut_ptr().cast();
        }
        let mut count = u32::try_from(raw.len()).unwrap_or(u32::MAX);
        let get = functions
            .fp()
            .get_pipeline_executable_internal_representations_khr;
        // SAFETY: as above; each entry points at a buffer of the size the
        // driver asked for, and `buffers` outlives the call.
        unsafe {
            get(
                self.layout().device().raw().handle(),
                &info,
                &mut count,
                raw.as_mut_ptr(),
            )
        }
        .result()
        .during(call)?;
        Ok(raw
            .iter()
            .zip(buffers)
            .map(|(each, mut data)| {
                data.truncate(each.data_size);
                InternalRepresentation {
                    name: text(&each.name),
                    description: text(&each.description),
                    is_text: each.is_text == vk::TRUE,
                    data,
                }
            })
            .collect())
    }

    /// The info naming executable `index`, once the pipeline was made with
    /// `capture` and `index` is in range.
    fn executable_info(
        &self,
        index: u32,
        capture: F,
    ) -> Result<vk::PipelineExecutableInfoKHR<'static>, VulkanError> {
        if !self.flags().contains(capture) {
            return Err(PipelineError::Invalid(
                "the pipeline wasn't made to capture what was asked for",
            )
            .into());
        }
        let count = self.executables()?.len();
        if usize::try_from(index).map_or(true, |index| index >= count) {
            return Err(PipelineError::Invalid("no executable has that index").into());
        }
        Ok(vk::PipelineExecutableInfoKHR::default()
            .pipeline(self.raw())
            .executable_index(index))
    }

    fn executable_fns(
        &self,
    ) -> Result<&ash::khr::pipeline_executable_properties::Device, PipelineError> {
        let device = self.layout().device();
        if !device.has(Feature::PIPELINE_EXECUTABLE_INFO) {
            return Err(PipelineError::FeatureNotEnabled(
                Feature::PIPELINE_EXECUTABLE_INFO.name(),
            ));
        }
        device
            .extension_fns
            .pipeline_executable_properties
            .as_ref()
            .ok_or(PipelineError::NeedsExtension(
                "VK_KHR_pipeline_executable_properties",
            ))
    }
}

/// A statistic's value read by its format; `None` for a format newer than
/// this crate.
pub(super) fn statistic_value(
    format: vk::PipelineExecutableStatisticFormatKHR,
    value: vk::PipelineExecutableStatisticValueKHR,
) -> Option<StatisticValue> {
    use vk::PipelineExecutableStatisticFormatKHR as Format;
    // SAFETY: each arm reads the member its format names, which is the one
    // the driver wrote.
    unsafe {
        match format {
            Format::BOOL32 => Some(StatisticValue::Bool(value.b32 == vk::TRUE)),
            Format::INT64 => Some(StatisticValue::I64(value.i64)),
            Format::UINT64 => Some(StatisticValue::U64(value.u64)),
            Format::FLOAT64 => Some(StatisticValue::F64(value.f64)),
            _ => None,
        }
    }
}

/// A fixed-size driver string, up to its nul.
fn text(raw: &[c_char]) -> String {
    let bytes: Vec<u8> = raw.iter().map(|&c| c.to_ne_bytes()[0]).collect();
    CStr::from_bytes_until_nul(&bytes)
        .map(|text| text.to_string_lossy().into_owned())
        .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).into_owned())
}
