//! Unit tests for set layout descriptions.

use ash::vk;

use super::*;

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;

fn binding(binding: u32, kind: vk::DescriptorType, count: u32) -> BindingDesc {
    BindingDesc::new(binding, kind, count, COMPUTE)
}

fn bindless_features() -> DescriptorFeatures {
    DescriptorFeatures {
        partially_bound: true,
        variable_count: true,
        update_unused_while_pending: true,
        update_after_bind: vec![
            vk::DescriptorType::SAMPLED_IMAGE,
            vk::DescriptorType::STORAGE_BUFFER,
        ],
        inline_uniform_block: true,
        max_inline_uniform_block_size: 256,
        max_push_descriptors: 32,
        ..DescriptorFeatures::default()
    }
}

fn layout(bindings: Vec<BindingDesc>) -> SetLayoutDesc {
    SetLayoutDesc {
        bindings,
        backing: SetBacking::Pool,
    }
}

#[test]
fn plain_layouts_need_no_features() {
    let desc = layout(vec![
        binding(1, vk::DescriptorType::STORAGE_BUFFER, 1),
        binding(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1),
    ]);
    assert_eq!(check(&desc, &DescriptorFeatures::default()), Ok(()));
    assert_eq!(
        desc.create_flags(),
        vk::DescriptorSetLayoutCreateFlags::empty()
    );
}

#[test]
fn binding_numbers_are_unique() {
    let desc = layout(vec![
        binding(3, vk::DescriptorType::SAMPLER, 1),
        binding(3, vk::DescriptorType::STORAGE_IMAGE, 1),
    ]);
    assert_eq!(
        check(&desc, &DescriptorFeatures::default()),
        Err(DescriptorError::DuplicateBinding(3))
    );
}

#[test]
fn layouts_hold_only_the_types_writes_do() {
    use vk::DescriptorType as T;
    let refused = Err(DescriptorError::Invalid(
        "layouts of this descriptor type aren't wrapped yet",
    ));
    let cases = [
        (T::ACCELERATION_STRUCTURE_KHR, Ok(())),
        (T::STORAGE_TEXEL_BUFFER, Ok(())),
        (T::MUTABLE_EXT, refused.clone()),
        (T::SAMPLE_WEIGHT_IMAGE_QCOM, refused.clone()),
        (T::from_raw(77), refused),
    ];
    for (kind, expected) in cases {
        for backing in [SetBacking::Pool, SetBacking::Push] {
            let desc = SetLayoutDesc {
                bindings: vec![binding(0, kind, 1)],
                backing,
            };
            assert_eq!(check(&desc, &bindless_features()), expected, "{desc:?}");
        }
    }
}

#[test]
fn bindings_name_stages_and_flags_vulkan_defines() {
    let storage = binding(0, vk::DescriptorType::STORAGE_BUFFER, 1);
    let staged = |stages, count| BindingDesc {
        stages,
        count,
        ..storage.clone()
    };
    let undefined = vk::ShaderStageFlags::from_raw(1 << 30);
    let flagged = BindingDesc {
        flags: vk::DescriptorBindingFlags::from_raw(1 << 30),
        ..storage.clone()
    };
    let stage = "the shader stages include one Vulkan doesn't define";
    let flag = "a binding's flags include one that isn't wrapped yet";
    let cases = [
        (staged(vk::ShaderStageFlags::ALL, 1), Ok(())),
        (staged(undefined, 0), Ok(())),
        (staged(undefined | COMPUTE, 1), Err(stage)),
        (flagged, Err(flag)),
    ];
    for (binding, expected) in cases {
        let checked = check(&layout(vec![binding.clone()]), &bindless_features());
        assert_eq!(
            checked,
            expected.map_err(DescriptorError::Invalid),
            "{binding:?}"
        );
    }
}

#[test]
fn binding_flags_need_their_features() {
    let partial = BindingDesc {
        flags: vk::DescriptorBindingFlags::PARTIALLY_BOUND,
        ..binding(0, vk::DescriptorType::SAMPLED_IMAGE, 8)
    };
    let none = DescriptorFeatures::default();
    assert_eq!(
        check(&layout(vec![partial]), &none),
        Err(DescriptorError::FeatureNotEnabled(
            "descriptorBindingPartiallyBound"
        ))
    );
    let after_bind = BindingDesc {
        flags: vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
        ..binding(0, vk::DescriptorType::UNIFORM_BUFFER, 1)
    };
    assert_eq!(
        check(&layout(vec![after_bind]), &bindless_features()),
        Err(DescriptorError::FeatureNotEnabled(
            "descriptorBinding*UpdateAfterBind for this descriptor type"
        ))
    );
}

#[test]
fn bindless_layouts_update_after_bind() {
    let images = BindingDesc {
        flags: vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
            | vk::DescriptorBindingFlags::PARTIALLY_BOUND
            | vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT,
        ..binding(1, vk::DescriptorType::SAMPLED_IMAGE, 1024)
    };
    let buffers = BindingDesc {
        flags: vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
        ..binding(0, vk::DescriptorType::STORAGE_BUFFER, 4)
    };
    let desc = layout(vec![images, buffers]);
    assert_eq!(check(&desc, &bindless_features()), Ok(()));
    assert_eq!(
        desc.create_flags(),
        vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL
    );
    assert_eq!(desc.variable_binding().map(|b| b.binding), Some(1));
}

#[test]
fn only_the_last_binding_has_a_variable_count() {
    let variable = |number| {
        binding(number, vk::DescriptorType::SAMPLED_IMAGE, 64)
            .with_flags(vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT)
    };
    let fixed = binding(1, vk::DescriptorType::SAMPLER, 1);
    let refused = Err(DescriptorError::Invalid(
        "only the highest binding can have a variable count",
    ));
    let cases = [
        (vec![variable(2), fixed.clone()], Ok(())),
        (vec![variable(0), fixed], refused.clone()),
        (vec![variable(0), variable(1)], refused.clone()),
        (vec![variable(1), variable(0)], refused),
    ];
    for (bindings, expected) in cases {
        let desc = layout(bindings);
        assert_eq!(check(&desc, &bindless_features()), expected, "{desc:?}");
    }
}

#[test]
fn dynamic_buffers_cannot_update_after_bind_or_be_pushed() {
    let dynamic = BindingDesc {
        flags: vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
        ..binding(0, vk::DescriptorType::STORAGE_BUFFER_DYNAMIC, 1)
    };
    let mut features = bindless_features();
    features
        .update_after_bind
        .push(vk::DescriptorType::STORAGE_BUFFER_DYNAMIC);
    assert!(matches!(
        check(&layout(vec![dynamic]), &features),
        Err(DescriptorError::Invalid(_))
    ));
    let pushed = SetLayoutDesc {
        bindings: vec![binding(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1)],
        backing: SetBacking::Push,
    };
    assert!(matches!(
        check(&pushed, &features),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn layouts_that_update_after_bind_hold_no_dynamic_buffers() {
    let images = binding(0, vk::DescriptorType::SAMPLED_IMAGE, 1)
        .with_flags(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND);
    let dynamic = binding(1, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1);
    let plain = binding(1, vk::DescriptorType::UNIFORM_BUFFER, 1);
    let features = bindless_features();
    assert_eq!(
        check(&layout(vec![images.clone(), dynamic]), &features),
        Err(DescriptorError::Invalid(
            "layouts that update after bind can't hold dynamic buffers"
        ))
    );
    assert_eq!(check(&layout(vec![images, plain]), &features), Ok(()));
}

#[test]
fn push_layouts_hold_no_inline_blocks_or_unused_updates() {
    let block = binding(0, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 16);
    let buffer = binding(0, vk::DescriptorType::STORAGE_BUFFER, 1);
    let unused = buffer
        .clone()
        .with_flags(vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING);
    let partial = buffer.with_flags(vk::DescriptorBindingFlags::PARTIALLY_BOUND);
    let cases = [
        (
            block,
            Err(DescriptorError::Invalid(
                "push descriptor layouts can't hold inline uniform blocks",
            )),
        ),
        (
            unused,
            Err(DescriptorError::Invalid(
                "push descriptor layouts can't update after bind or while pending, or vary in count",
            )),
        ),
        (partial, Ok(())),
    ];
    for (binding, expected) in cases {
        let pushed = SetLayoutDesc {
            bindings: vec![binding.clone()],
            backing: SetBacking::Push,
        };
        assert_eq!(
            check(&pushed, &bindless_features()),
            expected,
            "{binding:?}"
        );
        assert_eq!(
            check(&layout(vec![binding]), &bindless_features()),
            Ok(()),
            "pooled sets can hold it"
        );
    }
}

#[test]
fn only_fragment_shaders_read_input_attachments() {
    let refused = Err(DescriptorError::Invalid(
        "only fragment shaders read input attachments",
    ));
    let fragment = vk::ShaderStageFlags::FRAGMENT;
    let cases = [
        (fragment, 1, Ok(())),
        (vk::ShaderStageFlags::empty(), 1, Ok(())),
        (COMPUTE, 0, Ok(())),
        (COMPUTE, 1, refused.clone()),
        (fragment | vk::ShaderStageFlags::VERTEX, 1, refused.clone()),
        (vk::ShaderStageFlags::ALL, 1, refused),
    ];
    for (stages, count, expected) in cases {
        let input = BindingDesc::new(0, vk::DescriptorType::INPUT_ATTACHMENT, count, stages);
        assert_eq!(
            check(&layout(vec![input]), &DescriptorFeatures::default()),
            expected,
            "{count} in {stages:?}"
        );
    }
}

#[test]
fn push_layouts_fit_the_push_limit() {
    let pushed = SetLayoutDesc {
        bindings: vec![binding(0, vk::DescriptorType::STORAGE_BUFFER, 40)],
        backing: SetBacking::Push,
    };
    assert_eq!(
        check(&pushed, &DescriptorFeatures::default()),
        Err(DescriptorError::FeatureNotEnabled("VK_KHR_push_descriptor"))
    );
    assert_eq!(
        check(&pushed, &bindless_features()),
        Err(DescriptorError::Limit {
            what: "maxPushDescriptors",
            value: 40,
            max: 32
        })
    );
    let fits = SetLayoutDesc {
        bindings: vec![binding(0, vk::DescriptorType::STORAGE_BUFFER, 4)],
        backing: SetBacking::Push,
    };
    assert_eq!(check(&fits, &bindless_features()), Ok(()));
    assert_eq!(
        fits.create_flags(),
        vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR
    );
}

#[test]
fn inline_uniform_blocks_count_bytes() {
    let block = binding(0, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 64);
    assert_eq!(
        check(&layout(vec![block.clone()]), &DescriptorFeatures::default()),
        Err(DescriptorError::FeatureNotEnabled("inlineUniformBlock"))
    );
    assert_eq!(check(&layout(vec![block]), &bindless_features()), Ok(()));
    let odd = binding(0, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 6);
    assert!(matches!(
        check(&layout(vec![odd]), &bindless_features()),
        Err(DescriptorError::Invalid(_))
    ));
    let large = binding(0, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 512);
    assert_eq!(
        check(&layout(vec![large]), &bindless_features()),
        Err(DescriptorError::Limit {
            what: "maxInlineUniformBlockSize",
            value: 512,
            max: 256
        })
    );
}

#[test]
fn immutable_samplers_match_their_binding() {
    let wrong_type = BindingDesc {
        immutable_samplers: vec![vk::Sampler::null()],
        ..binding(0, vk::DescriptorType::SAMPLED_IMAGE, 1)
    };
    assert!(matches!(
        check(&layout(vec![wrong_type]), &DescriptorFeatures::default()),
        Err(DescriptorError::Invalid(_))
    ));
    let wrong_count = BindingDesc {
        immutable_samplers: vec![vk::Sampler::null()],
        ..binding(0, vk::DescriptorType::SAMPLER, 2)
    };
    assert!(matches!(
        check(&layout(vec![wrong_count]), &DescriptorFeatures::default()),
        Err(DescriptorError::Invalid(_))
    ));
}

#[test]
fn pool_sizes_merge_types_and_count_inline_blocks() {
    let desc = layout(vec![
        binding(0, vk::DescriptorType::STORAGE_BUFFER, 2),
        binding(1, vk::DescriptorType::SAMPLED_IMAGE, 3),
        binding(2, vk::DescriptorType::STORAGE_BUFFER, 1),
        binding(3, vk::DescriptorType::INLINE_UNIFORM_BLOCK, 32),
    ]);
    let sizes = desc.pool_sizes(None);
    assert_eq!(sizes.inline_blocks, 1);
    assert_eq!(
        sizes.counts,
        vec![
            (vk::DescriptorType::STORAGE_BUFFER, 3),
            (vk::DescriptorType::SAMPLED_IMAGE, 3),
            (vk::DescriptorType::INLINE_UNIFORM_BLOCK, 32),
        ]
    );
}

#[test]
fn variable_counts_replace_the_upper_bound_in_pool_sizes() {
    let images = BindingDesc {
        flags: vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT,
        ..binding(1, vk::DescriptorType::SAMPLED_IMAGE, 1024)
    };
    let desc = layout(vec![binding(0, vk::DescriptorType::SAMPLER, 1), images]);
    assert_eq!(
        desc.pool_sizes(Some(10)).counts,
        vec![
            (vk::DescriptorType::SAMPLER, 1),
            (vk::DescriptorType::SAMPLED_IMAGE, 10)
        ]
    );
}

/// A driver may read each plane of a video image through a descriptor.
#[test]
fn samplers_that_convert_can_take_several_descriptors_each() {
    let combined = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let converting = |number, count| BindingDesc {
        descriptors_each: 3,
        ..binding(number, combined, count)
    };
    let desc = layout(vec![converting(0, 2), binding(1, combined, 4)]);
    assert_eq!(desc.pool_sizes(None).counts, vec![(combined, 2 * 3 + 4)]);

    let variable = BindingDesc {
        flags: vk::DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT,
        ..converting(0, 8)
    };
    let desc = layout(vec![variable]);
    assert_eq!(desc.pool_sizes(Some(5)).counts, vec![(combined, 5 * 3)]);
}

#[test]
fn equal_layouts_share_a_key_whatever_the_binding_order() {
    let a = layout(vec![
        binding(0, vk::DescriptorType::SAMPLER, 1),
        binding(1, vk::DescriptorType::STORAGE_IMAGE, 1),
    ]);
    let b = layout(vec![
        binding(1, vk::DescriptorType::STORAGE_IMAGE, 1),
        binding(0, vk::DescriptorType::SAMPLER, 1),
    ]);
    assert_eq!(a.key(), b.key());
    let c = layout(vec![
        binding(0, vk::DescriptorType::SAMPLER, 1),
        binding(1, vk::DescriptorType::STORAGE_IMAGE, 2),
    ]);
    assert_ne!(a.key(), c.key());
}
