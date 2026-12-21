//! Device tests for pipeline executable properties and shader module
//! identifiers.

use ash::vk;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::compute_tests::{scale_layout, COMPUTE, SCALE};
use super::{
    spirv_words, ComputePipelineDesc, Pipeline, PipelineCache, PipelineError, ShaderCode,
    ShaderModule, ShaderModuleIdentifier, ShaderStage,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::test_support::{support_for, test_device, test_device_with};

fn refused_for(result: Result<impl core::fmt::Debug, VulkanError>, feature: &str) -> bool {
    matches!(
        result,
        Err(VulkanError::Pipeline(PipelineError::FeatureNotEnabled(name))) if name == feature
    )
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn reports_what_a_pipeline_compiled_into() {
    let name = "reports_what_a_pipeline_compiled_into";
    let extension = ash::khr::pipeline_executable_properties::NAME;
    if support_for(name, &[extension], &["pipelineExecutableInfo"]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request.features.enable(
        |f: vk::PhysicalDevicePipelineExecutablePropertiesFeaturesKHR| {
            f.pipeline_executable_info(true)
        },
    );
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let words = spirv_words(SCALE).unwrap();
    let module = ShaderModule::new(&test.device, "scale", &words).unwrap();
    let stage = ShaderStage::new(COMPUTE, &module);
    let captured = Pipeline::compute(&ComputePipelineDesc {
        flags: F::CAPTURE_STATISTICS | F::CAPTURE_INTERNAL_REPRESENTATIONS,
        ..ComputePipelineDesc::new("captured", &layout, stage)
    })
    .unwrap();
    let executables = captured.executables().unwrap();
    assert!(!executables.is_empty());
    assert!(executables.iter().all(|e| e.stages.contains(COMPUTE)));
    assert!(executables.iter().all(|e| !e.name.is_empty()));
    let statistics = captured.executable_statistics(0).unwrap();
    assert!(
        statistics.iter().all(|s| s.value.is_some()),
        "{statistics:?}"
    );
    let representations = captured.executable_internal_representations(0).unwrap();
    for representation in &representations {
        assert!(!representation.data.is_empty(), "{}", representation.name);
        if representation.is_text {
            assert_eq!(representation.data.last(), Some(&0));
        }
    }
    let past_the_end = u32::try_from(executables.len()).unwrap();
    assert!(matches!(
        captured.executable_statistics(past_the_end),
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    let plain = Pipeline::compute(&ComputePipelineDesc::new("plain", &layout, stage)).unwrap();
    assert!(!plain.executables().unwrap().is_empty());
    assert!(matches!(
        plain.executable_statistics(0),
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop((plain, captured, module, layout, layouts));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn names_shader_modules_by_identifier() {
    let name = "names_shader_modules_by_identifier";
    let extension = ash::ext::shader_module_identifier::NAME;
    let features = ["shaderModuleIdentifier", "pipelineCreationCacheControl"];
    if support_for(name, &[extension], &features).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    request
        .features
        .enable(|f: vk::PhysicalDeviceShaderModuleIdentifierFeaturesEXT| {
            f.shader_module_identifier(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.pipeline_creation_cache_control(true));
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    assert!(ShaderModuleIdentifier::algorithm(&test.device).is_some());
    let (layouts, layout) = scale_layout(&test);
    let words = spirv_words(SCALE).unwrap();
    let module = ShaderModule::new(&test.device, "scale", &words).unwrap();
    let identifier = module.identifier().unwrap();
    assert_eq!(
        ShaderModuleIdentifier::of_spirv(&test.device, &words).unwrap(),
        identifier
    );
    let cache = PipelineCache::new(&test.device, "warm", &[]).unwrap();
    let stage = ShaderStage::new(COMPUTE, &module);
    let warm = ComputePipelineDesc::new("warm", &layout, stage).with_cache(&cache);
    let compiled = Pipeline::compute(&warm).unwrap();
    let by_identifier = ShaderStage {
        code: ShaderCode::Identifier(&identifier),
        ..stage
    };
    let named = ComputePipelineDesc {
        flags: F::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
        ..ComputePipelineDesc::new("named", &layout, by_identifier).with_cache(&cache)
    };
    // A cache hit is allowed but not promised.
    let found = Pipeline::compute(&named);
    assert!(
        matches!(
            found,
            Ok(_) | Err(VulkanError::Pipeline(PipelineError::CompileRequired))
        ),
        "{found:?}"
    );
    let unflagged = Pipeline::compute(&ComputePipelineDesc {
        flags: F::empty(),
        ..named
    });
    assert!(matches!(
        unflagged,
        Err(VulkanError::Pipeline(PipelineError::Invalid(_)))
    ));
    drop((found, compiled, cache, module, layout, layouts));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_pipeline_introspection_the_device_lacks() {
    let Some(test) = test_device("refuses_pipeline_introspection_the_device_lacks") else {
        return;
    };
    let (layouts, layout) = scale_layout(&test);
    let words = spirv_words(SCALE).unwrap();
    let module = ShaderModule::new(&test.device, "scale", &words).unwrap();
    let stage = ShaderStage::new(COMPUTE, &module);
    let plain = Pipeline::compute(&ComputePipelineDesc::new("plain", &layout, stage)).unwrap();
    assert!(refused_for(plain.executables(), "pipelineExecutableInfo"));
    assert!(refused_for(module.identifier(), "shaderModuleIdentifier"));
    assert!(refused_for(
        ShaderModuleIdentifier::of_spirv(&test.device, &words),
        "shaderModuleIdentifier"
    ));
    let capturing = Pipeline::compute(&ComputePipelineDesc {
        flags: F::CAPTURE_STATISTICS,
        ..ComputePipelineDesc::new("capturing", &layout, stage)
    });
    assert!(refused_for(capturing, "pipelineExecutableInfo"));
    let identifier = ShaderModuleIdentifier::from_bytes(&[1; 16]).unwrap();
    let by_identifier = ShaderStage {
        code: ShaderCode::Identifier(&identifier),
        ..stage
    };
    let named = Pipeline::compute(&ComputePipelineDesc {
        flags: F::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
        ..ComputePipelineDesc::new("named", &layout, by_identifier)
    });
    assert!(refused_for(named, "pipelineCreationCacheControl"));
    drop((plain, module, layout, layouts));
    test.finish();
}
