//! Unit tests for the features create flags need, statistic values, and
//! stages that name their code by a shader module identifier.

use ash::vk;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::executable::{statistic_value, StatisticValue};
use super::object::flag_features;
use super::stage::check_identifier_stages;
use super::{PipelineError, ShaderCode, ShaderModuleIdentifier, ShaderStage};

#[test]
fn names_the_features_create_flags_need() {
    assert!(flag_features(F::empty()).is_empty());
    assert_eq!(
        flag_features(F::FAIL_ON_PIPELINE_COMPILE_REQUIRED),
        ["pipelineCreationCacheControl"]
    );
    assert_eq!(
        flag_features(F::CAPTURE_STATISTICS | F::EARLY_RETURN_ON_FAILURE),
        ["pipelineCreationCacheControl", "pipelineExecutableInfo"]
    );
    assert_eq!(
        flag_features(F::CAPTURE_INTERNAL_REPRESENTATIONS),
        ["pipelineExecutableInfo"]
    );
}

#[test]
fn names_the_features_ray_tracing_flags_need() {
    assert_eq!(
        flag_features(F::RAY_TRACING_SKIP_TRIANGLES),
        ["rayTraversalPrimitiveCulling"]
    );
    assert_eq!(
        flag_features(F::RAY_TRACING_SKIP_AABBS),
        ["rayTraversalPrimitiveCulling"]
    );
    assert_eq!(
        flag_features(F::RAY_TRACING_SHADER_GROUP_HANDLE_CAPTURE_REPLAY),
        ["rayTracingPipelineShaderGroupHandleCaptureReplay"]
    );
    assert_eq!(
        flag_features(F::RAY_TRACING_OPACITY_MICROMAP_EXT),
        ["micromap"]
    );
    assert!(flag_features(F::RAY_TRACING_NO_NULL_MISS_SHADERS).is_empty());
}

#[test]
fn reads_statistic_values_by_their_format() {
    use vk::PipelineExecutableStatisticFormatKHR as Format;
    use vk::PipelineExecutableStatisticValueKHR as Value;
    assert_eq!(
        statistic_value(Format::BOOL32, Value { b32: vk::TRUE }),
        Some(StatisticValue::Bool(true))
    );
    assert_eq!(
        statistic_value(Format::INT64, Value { i64: -3 }),
        Some(StatisticValue::I64(-3))
    );
    assert_eq!(
        statistic_value(Format::UINT64, Value { u64: 7 }),
        Some(StatisticValue::U64(7))
    );
    assert_eq!(
        statistic_value(Format::FLOAT64, Value { f64: 0.5 }),
        Some(StatisticValue::F64(0.5))
    );
    assert_eq!(statistic_value(Format::from_raw(9), Value { u64: 1 }), None);
}

#[test]
fn identifier_stages_need_the_fail_on_compile_flag() {
    let identifier = ShaderModuleIdentifier::from_bytes(&[1, 2, 3]).unwrap();
    let stage = ShaderStage {
        stage: vk::ShaderStageFlags::COMPUTE,
        code: ShaderCode::Identifier(&identifier),
        entry: c"main",
        specialization: None,
    };
    assert!(check_identifier_stages(&[], F::empty()).is_ok());
    assert!(check_identifier_stages(&[stage], F::FAIL_ON_PIPELINE_COMPILE_REQUIRED).is_ok());
    assert_eq!(
        check_identifier_stages(&[stage], F::empty()),
        Err(PipelineError::Invalid(
            "stages named by identifier need FAIL_ON_PIPELINE_COMPILE_REQUIRED"
        ))
    );
}

#[test]
fn identifiers_hold_up_to_the_largest_size() {
    let largest = [7; vk::MAX_SHADER_MODULE_IDENTIFIER_SIZE_EXT];
    assert_eq!(
        ShaderModuleIdentifier::from_bytes(&largest)
            .unwrap()
            .bytes(),
        largest
    );
    assert!(ShaderModuleIdentifier::from_bytes(&[]).is_none());
    assert!(ShaderModuleIdentifier::from_bytes(&[0; 33]).is_none());
}
