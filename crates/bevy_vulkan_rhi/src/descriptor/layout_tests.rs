//! Device tests for set layouts.

use alloc::sync::Arc;

use ash::vk;

use super::SetBacking;
use super::{BindingDesc, DescriptorAllocator, DescriptorError, SetLayoutCache, SetLayoutDesc};
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::image::format::format_features;
use crate::sampler::{
    BorderColor, Sampler, SamplerCache, SamplerDesc, YcbcrConversion, YcbcrConversionDesc,
};
use crate::test_fixture::assert_refused;
use crate::test_support::{skip, test_device, test_device_offering};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;

fn bindless() -> SetLayoutDesc {
    let flags = vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
        | vk::DescriptorBindingFlags::PARTIALLY_BOUND
        | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
    SetLayoutDesc {
        bindings: vec![
            BindingDesc::new(0, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE)
                .with_flags(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND),
            BindingDesc::new(1, vk::DescriptorType::SAMPLED_IMAGE, 1024, COMPUTE).with_flags(flags),
        ],
        backing: SetBacking::Pool,
    }
}

/// A request for descriptor indexing, inline uniform blocks and push
/// descriptors.
pub(super) fn bindless_request() -> DeviceRequest {
    let mut request = DeviceRequest {
        extensions: vec![ash::khr::push_descriptor::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan12Features| {
            f.descriptor_binding_partially_bound(true)
                .descriptor_binding_variable_descriptor_count(true)
                .descriptor_binding_sampled_image_update_after_bind(true)
                .descriptor_binding_storage_buffer_update_after_bind(true)
                .runtime_descriptor_array(true)
        });
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan13Features| f.inline_uniform_block(true));
    request
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn caches_set_layouts_by_value() {
    let Some(test) = test_device("caches_set_layouts_by_value") else {
        return;
    };
    let samplers = SamplerCache::new(&test.device);
    let sampler = samplers.get(&SamplerDesc::linear()).unwrap();
    let layouts = SetLayoutCache::new(&test.device);
    let buffers = BindingDesc::new(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1, COMPUTE);
    let fixed = BindingDesc::new(1, vk::DescriptorType::SAMPLER, 1, COMPUTE)
        .with_immutable_samplers(core::slice::from_ref(&sampler));
    let forward = SetLayoutDesc {
        bindings: vec![buffers.clone(), fixed.clone()],
        backing: SetBacking::Pool,
    };
    let backward = SetLayoutDesc {
        bindings: vec![fixed, buffers],
        backing: SetBacking::Pool,
    };
    let held_before = Arc::strong_count(&sampler);
    let first = layouts.get(&forward).unwrap();
    let second = layouts.get(&backward).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(layouts.len(), 1);
    assert!(
        Arc::strong_count(&sampler) > held_before,
        "the layout retains its immutable sampler"
    );
    let refused = layouts.get(&bindless());
    assert!(matches!(
        refused,
        Err(VulkanError::Descriptor(DescriptorError::FeatureNotEnabled(
            _
        )))
    ));
    drop((first, second, layouts, sampler, samplers));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn creates_bindless_inline_and_push_layouts() {
    let Some(test) = test_device_offering(
        "creates_bindless_inline_and_push_layouts",
        &bindless_request(),
    ) else {
        return;
    };
    let layouts = SetLayoutCache::new(&test.device);
    let bindless = layouts.get(&bindless()).unwrap();
    assert_eq!(
        bindless.max_variable_count(),
        1024,
        "sets hold at most what the binding declares"
    );
    let past_binding =
        DescriptorAllocator::new(&test.device).allocate_variable(&bindless, 1025, "past");
    assert!(
        matches!(
            past_binding,
            Err(VulkanError::Descriptor(DescriptorError::Limit {
                value: 1025,
                max: 1024,
                ..
            }))
        ),
        "{past_binding:?}"
    );
    let inline = SetLayoutDesc {
        bindings: vec![BindingDesc::new(
            0,
            vk::DescriptorType::INLINE_UNIFORM_BLOCK,
            64,
            COMPUTE,
        )],
        backing: SetBacking::Pool,
    };
    layouts.get(&inline).unwrap();
    let pushed = SetLayoutDesc {
        bindings: vec![BindingDesc::new(
            0,
            vk::DescriptorType::STORAGE_BUFFER,
            2,
            COMPUTE,
        )],
        backing: SetBacking::Push,
    };
    assert!(layouts.get(&pushed).unwrap().desc().backing == SetBacking::Push);
    assert_eq!(layouts.len(), 3);
    drop((bindless, layouts));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn variable_inline_blocks_are_multiples_of_4_bytes() {
    let test_name = "variable_inline_blocks_are_multiples_of_4_bytes";
    let Some(test) = test_device_offering(test_name, &bindless_request()) else {
        return;
    };
    let block = BindingDesc::new(0, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 16, COMPUTE)
        .with_flags(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT);
    let desc = SetLayoutDesc {
        bindings: vec![block],
        backing: SetBacking::Pool,
    };
    let layout = SetLayoutCache::new(&test.device).get(&desc).unwrap();
    let sets = DescriptorAllocator::new(&test.device);
    let refused = sets.allocate_variable(&layout, 6, "partial");
    let reason = "inline uniform block sizes are multiples of 4";
    assert_refused(refused, DescriptorError::Invalid(reason));
    drop(sets.allocate_variable(&layout, 8, "whole").unwrap());
    drop((sets, layout));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn acceleration_structure_bindings_need_their_feature() {
    let Some(test) = test_device("acceleration_structure_bindings_need_their_feature") else {
        return;
    };
    let kind = vk::DescriptorType::ACCELERATION_STRUCTURE_KHR;
    let layouts = SetLayoutCache::new(&test.device);
    let refused = layouts.get(&SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, kind, 1, COMPUTE)],
        backing: SetBacking::Pool,
    });
    let missing = DescriptorError::FeatureNotEnabled("accelerationStructure");
    assert_refused(refused, missing);
    drop(layouts);
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn refuses_immutable_samplers_with_custom_borders() {
    const TEST: &str = "refuses_immutable_samplers_with_custom_borders";
    let mut request = DeviceRequest {
        extensions: vec![ash::ext::custom_border_color::NAME],
        ..DeviceRequest::default()
    };
    request
        .features
        .enable(|f: vk::PhysicalDeviceCustomBorderColorFeaturesEXT| f.custom_border_colors(true));
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let samplers = SamplerCache::new(&test.device);
    let bordered = |border| {
        let desc = SamplerDesc {
            address_modes: [vk::SamplerAddressMode::CLAMP_TO_BORDER; 3],
            border,
            ..SamplerDesc::linear()
        };
        samplers.get(&desc).unwrap()
    };
    let custom = bordered(BorderColor::CustomFloat {
        color: [0.5; 4],
        format: vk::Format::R8G8B8A8_UNORM,
    });
    let standard = bordered(BorderColor::Standard(vk::BorderColor::FLOAT_OPAQUE_WHITE));
    let layouts = SetLayoutCache::new(&test.device);
    let refused = layouts.get(&immutable(vk::DescriptorType::SAMPLER, &[custom]));
    assert!(
        matches!(
            refused,
            Err(VulkanError::Descriptor(DescriptorError::Invalid(
                "immutable samplers can't have custom border colors"
            )))
        ),
        "{refused:?}"
    );
    layouts
        .get(&immutable(vk::DescriptorType::SAMPLER, &[standard]))
        .unwrap();
    drop((layouts, samplers));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn ycbcr_samplers_are_combined_with_their_images() {
    const TEST: &str = "ycbcr_samplers_are_combined_with_their_images";
    let mut request = DeviceRequest::default();
    request
        .features
        .enable(|f: vk::PhysicalDeviceVulkan11Features| f.sampler_ycbcr_conversion(true));
    let Some(test) = test_device_offering(TEST, &request) else {
        return;
    };
    let Some(conversion) = nv12_conversion(&test.device) else {
        skip(TEST, &"NV12 can't be sampled");
        return test.finish();
    };
    let samplers = SamplerCache::new(&test.device);
    let clamped = SamplerDesc {
        address_modes: [vk::SamplerAddressMode::CLAMP_TO_EDGE; 3],
        ..SamplerDesc::default()
    };
    let converting = samplers.get_ycbcr(&clamped, &conversion).unwrap();
    let plain = samplers.get(&clamped).unwrap();
    let combined = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let layouts = SetLayoutCache::new(&test.device);
    let desc = immutable(combined, core::slice::from_ref(&converting));
    let each = conversion.descriptor_count();
    assert!(
        (1..=3).contains(&each),
        "one for each plane at most: {each}"
    );
    assert_eq!(desc.pool_sizes(None).counts, vec![(combined, each)]);
    layouts.get(&desc).unwrap();
    let refusals = [
        (
            immutable(
                vk::DescriptorType::SAMPLER,
                core::slice::from_ref(&converting),
            ),
            "samplers with a YCbCr conversion need combined image samplers",
        ),
        (
            immutable(combined, &[converting, plain]),
            "a binding's samplers all have a YCbCr conversion or none do",
        ),
    ];
    for (desc, reason) in refusals {
        let refused = layouts.get(&desc);
        assert!(
            matches!(
                &refused,
                Err(VulkanError::Descriptor(DescriptorError::Invalid(why))) if *why == reason
            ),
            "{refused:?}"
        );
    }
    drop((layouts, samplers, conversion));
    test.finish();
}

/// A pooled layout of one binding whose samplers are `samplers`.
pub(super) fn immutable(kind: vk::DescriptorType, samplers: &[Arc<Sampler>]) -> SetLayoutDesc {
    let count = u32::try_from(samplers.len()).unwrap();
    SetLayoutDesc {
        bindings: vec![BindingDesc::new(0, kind, count, COMPUTE).with_immutable_samplers(samplers)],
        backing: SetBacking::Pool,
    }
}

/// A nearest-filtered NV12 conversion, or `None` when the device can't
/// sample NV12.
pub(super) fn nv12_conversion(device: &Arc<DeviceShared>) -> Option<Arc<YcbcrConversion>> {
    let format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
    let features = format_features(device, format).optimal;
    let locations = [
        (
            vk::FormatFeatureFlags2::MIDPOINT_CHROMA_SAMPLES,
            vk::ChromaLocation::MIDPOINT,
        ),
        (
            vk::FormatFeatureFlags2::COSITED_CHROMA_SAMPLES,
            vk::ChromaLocation::COSITED_EVEN,
        ),
    ];
    let (_, location) = locations
        .into_iter()
        .find(|(feature, _)| features.contains(*feature))?;
    let desc = YcbcrConversionDesc {
        x_chroma_offset: location,
        y_chroma_offset: location,
        chroma_filter: vk::Filter::NEAREST,
        ..YcbcrConversionDesc::new("nv12", format)
    };
    Some(YcbcrConversion::new(device, &desc).unwrap())
}
