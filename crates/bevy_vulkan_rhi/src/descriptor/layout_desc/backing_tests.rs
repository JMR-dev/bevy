//! Unit tests for layouts whose sets live in descriptor buffers or are
//! embedded samplers.

use ash::vk;

use super::*;

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;

fn buffer_features() -> DescriptorFeatures {
    DescriptorFeatures {
        descriptor_buffer: true,
        max_embedded_samplers: 4,
        ..DescriptorFeatures::default()
    }
}

fn desc(backing: SetBacking, bindings: Vec<BindingDesc>) -> SetLayoutDesc {
    SetLayoutDesc { bindings, backing }
}

fn embedded(binding: u32) -> BindingDesc {
    BindingDesc {
        immutable_samplers: vec![vk::Sampler::null()],
        ..BindingDesc::new(binding, vk::DescriptorType::SAMPLER, 1, COMPUTE)
    }
}

fn storage(binding: u32) -> BindingDesc {
    BindingDesc::new(binding, vk::DescriptorType::STORAGE_BUFFER, 1, COMPUTE)
}

#[test]
fn buffer_backed_layouts_need_the_feature_and_set_its_flag() {
    let layout = desc(SetBacking::Buffer, vec![storage(0), storage(1)]);
    assert_eq!(check(&layout, &buffer_features()), Ok(()));
    assert_eq!(
        layout.create_flags(),
        vk::DescriptorSetLayoutCreateFlags::DESCRIPTOR_BUFFER_EXT
    );
    assert_eq!(
        check(&layout, &DescriptorFeatures::default()),
        Err(DescriptorError::FeatureNotEnabled("descriptorBuffer"))
    );
}

#[test]
fn buffer_backed_layouts_refuse_what_descriptor_buffers_cannot_hold() {
    let dynamic = BindingDesc::new(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1, COMPUTE);
    let after_bind = storage(0).with_flags(vk::DescriptorBindingFlags::UPDATE_AFTER_BIND);
    let mut features = buffer_features();
    features.update_after_bind = vec![vk::DescriptorType::STORAGE_BUFFER];
    for binding in [dynamic, after_bind] {
        let layout = desc(SetBacking::Buffer, vec![binding]);
        assert!(matches!(
            check(&layout, &features),
            Err(DescriptorError::Invalid(_))
        ));
    }
}

#[test]
fn embedded_samplers_are_single_immutable_samplers() {
    let one = embedded(0);
    let layout = desc(SetBacking::EmbeddedSamplers, vec![one.clone()]);
    assert_eq!(check(&layout, &buffer_features()), Ok(()));
    assert_eq!(
        layout.create_flags(),
        vk::DescriptorSetLayoutCreateFlags::DESCRIPTOR_BUFFER_EXT
            | vk::DescriptorSetLayoutCreateFlags::EMBEDDED_IMMUTABLE_SAMPLERS_EXT
    );

    let mutable = BindingDesc::new(1, vk::DescriptorType::SAMPLER, 1, COMPUTE);
    let image = storage(1);
    for other in [mutable, image] {
        let layout = desc(SetBacking::EmbeddedSamplers, vec![one.clone(), other]);
        assert!(matches!(
            check(&layout, &buffer_features()),
            Err(DescriptorError::Invalid(_))
        ));
    }
}

#[test]
fn embedded_samplers_are_capped() {
    let bindings = (0..5).map(embedded).collect();
    let layout = desc(SetBacking::EmbeddedSamplers, bindings);
    assert_eq!(
        check(&layout, &buffer_features()),
        Err(DescriptorError::Limit {
            what: "maxEmbeddedImmutableSamplers",
            value: 5,
            max: 4
        })
    );
}

#[test]
fn pipeline_layouts_keep_descriptor_buffers_apart_from_other_sets() {
    use SetBacking::{Buffer, EmbeddedSamplers, Pool, Push};
    let allowed: [&[SetBacking]; 4] = [
        &[Pool, Push, Pool],
        &[Buffer, EmbeddedSamplers, Buffer],
        &[EmbeddedSamplers],
        &[],
    ];
    for backings in allowed {
        assert_eq!(check_pipeline_backings(backings), Ok(()), "{backings:?}");
    }
    let refused: [&[SetBacking]; 3] = [&[Pool, Buffer], &[Push, EmbeddedSamplers], &[Push, Push]];
    for backings in refused {
        assert!(
            matches!(
                check_pipeline_backings(backings),
                Err(DescriptorError::Invalid(_))
            ),
            "{backings:?}"
        );
    }
}
