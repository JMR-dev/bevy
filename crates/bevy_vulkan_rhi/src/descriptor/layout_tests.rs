//! Device tests for set layouts.

use alloc::sync::Arc;

use ash::vk;

use super::SetBacking;
use super::{BindingDesc, DescriptorAllocator, DescriptorError, SetLayoutCache, SetLayoutDesc};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::sampler::{SamplerCache, SamplerDesc};
use crate::test_support::{test_device, test_device_offering};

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
