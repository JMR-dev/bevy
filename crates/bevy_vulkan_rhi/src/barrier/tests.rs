//! Unit tests for barrier derivation.

use ash::vk;

use super::*;

const FRAGMENT: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::FRAGMENT_SHADER;
const COMPUTE: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::COMPUTE_SHADER;

#[test]
fn read_after_write_makes_the_write_visible() {
    let masks = memory_masks(&[Access::TransferWrite], &[Access::VertexBuffer])
        .unwrap()
        .unwrap();
    assert_eq!(masks.src_stage, vk::PipelineStageFlags2::ALL_TRANSFER);
    assert_eq!(masks.src_access, vk::AccessFlags2::TRANSFER_WRITE);
    assert_eq!(
        masks.dst_stage,
        vk::PipelineStageFlags2::VERTEX_ATTRIBUTE_INPUT
    );
    assert_eq!(masks.dst_access, vk::AccessFlags2::VERTEX_ATTRIBUTE_READ);
}

#[test]
fn a_color_write_can_also_load_and_blend() {
    let masks = memory_masks(&[Access::TransferWrite], &[Access::ColorAttachmentWrite])
        .unwrap()
        .unwrap();
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
    );
}

#[test]
fn write_after_read_needs_only_an_execution_dependency() {
    let masks = memory_masks(
        &[Access::ShaderSampledRead(Shader::Fragment)],
        &[Access::TransferWrite],
    )
    .unwrap()
    .unwrap();
    assert_eq!(masks.src_stage, FRAGMENT);
    assert_eq!(masks.src_access, vk::AccessFlags2::NONE);
    assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::ALL_TRANSFER);
    assert_eq!(masks.dst_access, vk::AccessFlags2::NONE);
}

#[test]
fn several_readers_merge_their_stages() {
    let after = [
        Access::ShaderStorageRead(Shader::Compute),
        Access::IndirectBuffer,
    ];
    let masks = memory_masks(&[Access::ShaderStorageWrite(Shader::Compute)], &after)
        .unwrap()
        .unwrap();
    assert_eq!(
        masks.dst_stage,
        COMPUTE | vk::PipelineStageFlags2::DRAW_INDIRECT
    );
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::INDIRECT_COMMAND_READ
    );
}

#[test]
fn nothing_before_waits_for_nothing() {
    let masks = memory_masks(&[], &[Access::TransferWrite]).unwrap();
    assert_eq!(masks, None);
    let image = image_masks(&[], &[Access::TransferWrite], Contents::Discard)
        .unwrap()
        .unwrap();
    assert_eq!(image.masks.src_stage, vk::PipelineStageFlags2::NONE);
    assert_eq!(image.old_layout, vk::ImageLayout::UNDEFINED);
    assert_eq!(image.new_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
}

#[test]
fn a_write_must_be_the_only_access() {
    let mixed = [Access::TransferWrite, Access::VertexBuffer];
    assert_eq!(
        memory_masks(&mixed, &[Access::VertexBuffer]),
        Err(BarrierError::WriteWithOtherAccesses)
    );
    assert_eq!(
        memory_masks(&[Access::VertexBuffer], &mixed),
        Err(BarrierError::WriteWithOtherAccesses)
    );
}

#[test]
fn layout_changes_make_the_transition_visible() {
    let before = [Access::ColorAttachmentWrite];
    let after = [Access::ShaderSampledRead(Shader::Fragment)];
    let image = image_masks(&before, &after, Contents::Keep)
        .unwrap()
        .unwrap();
    assert_eq!(image.old_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
    assert_eq!(image.new_layout, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    assert_eq!(
        image.masks.src_access,
        vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
    );
    assert_eq!(
        image.masks.dst_access,
        vk::AccessFlags2::SHADER_SAMPLED_READ
    );
}

#[test]
fn a_layout_change_after_reads_still_makes_its_write_visible() {
    let before = [Access::ShaderSampledRead(Shader::Fragment)];
    let after = [Access::TransferWrite];
    let image = image_masks(&before, &after, Contents::Keep)
        .unwrap()
        .unwrap();
    assert_eq!(image.masks.src_access, vk::AccessFlags2::NONE);
    assert_eq!(image.masks.dst_access, vk::AccessFlags2::TRANSFER_WRITE);
    assert_eq!(image.old_layout, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
}

#[test]
fn reads_by_the_same_readers_need_no_image_barrier() {
    let fragment = Access::ShaderSampledRead(Shader::Fragment);
    let compute = Access::ShaderSampledRead(Shader::Compute);
    for (before, after) in [
        (vec![fragment], vec![fragment]),
        (vec![fragment, compute], vec![compute]),
    ] {
        assert_eq!(image_masks(&before, &after, Contents::Keep), Ok(None));
        assert_eq!(memory_masks(&before, &after), Ok(None));
    }
}

/// An earlier write was only made visible to the readers before. The barrier
/// goes on from their stages, so it follows the one after that write.
#[test]
fn a_new_reader_needs_a_barrier_after_other_reads() {
    let before = [Access::ShaderSampledRead(Shader::Fragment)];
    let after = [Access::ShaderSampledRead(Shader::Compute)];
    let expected = BarrierMasks {
        src_stage: FRAGMENT,
        src_access: vk::AccessFlags2::NONE,
        dst_stage: COMPUTE,
        dst_access: vk::AccessFlags2::SHADER_SAMPLED_READ,
    };
    assert_eq!(memory_masks(&before, &after), Ok(Some(expected)));
    let image = image_masks(&before, &after, Contents::Keep)
        .unwrap()
        .unwrap();
    assert_eq!(image.masks, expected);
    assert_eq!(image.old_layout, image.new_layout);

    // Two readers that together have the stage and the access don't cover one
    // that has both.
    let apart = [
        Access::UniformRead(Shader::Compute),
        Access::ShaderSampledRead(Shader::Fragment),
    ];
    assert!(memory_masks(&apart, &after).unwrap().is_some());
}

#[test]
fn accesses_in_one_set_must_share_a_layout() {
    let before = [
        Access::ShaderSampledRead(Shader::Fragment),
        Access::TransferRead,
    ];
    assert_eq!(
        image_masks(&before, &[Access::TransferWrite], Contents::Keep),
        Err(BarrierError::LayoutMismatch)
    );
}

/// Soft particles, for one, test against a depth image and sample it.
#[test]
fn a_depth_image_can_be_tested_against_and_sampled() {
    let test = Access::DepthStencilAttachmentRead;
    let sample = Access::ShaderSampledRead(Shader::Fragment);
    for after in [[test, sample], [sample, test]] {
        let image = image_masks(
            &[Access::DepthStencilAttachmentWrite],
            &after,
            Contents::Keep,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            image.new_layout,
            vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
        );
        assert_eq!(
            image.masks.dst_access,
            vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags2::SHADER_SAMPLED_READ
        );
        // After being tested against only, it is in that layout already, but
        // what was written isn't visible to the shader yet.
        let sampled_too = image_masks(&[test], &after, Contents::Keep)
            .unwrap()
            .unwrap();
        assert_eq!(sampled_too.old_layout, sampled_too.new_layout);
        assert_eq!(sampled_too.masks.dst_access, image.masks.dst_access);
        assert_eq!(image_masks(&after, &[test], Contents::Keep), Ok(None));
    }
    assert_eq!(
        image_masks(
            &[Access::DepthStencilAttachmentWrite],
            &[test, sample, Access::TransferRead],
            Contents::Keep
        ),
        Err(BarrierError::LayoutMismatch)
    );
}

#[test]
fn presenting_needs_only_its_layout() {
    let image = image_masks(
        &[Access::ColorAttachmentWrite],
        &[Access::Present],
        Contents::Keep,
    )
    .unwrap()
    .unwrap();
    assert_eq!(image.new_layout, vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(image.masks.dst_stage, vk::PipelineStageFlags2::NONE);
    assert_eq!(image.masks.dst_access, vk::AccessFlags2::NONE);
}

#[test]
fn an_acquired_image_chains_onto_the_acquire_wait() {
    const COLOR: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT;
    let transition = |contents| {
        let before = [Access::Acquired(COLOR)];
        image_masks(&before, &[Access::ColorAttachmentWrite], contents)
            .unwrap()
            .unwrap()
    };
    let kept = transition(Contents::Keep);
    assert_eq!(kept.masks.src_stage, COLOR);
    assert_eq!(kept.masks.src_access, vk::AccessFlags2::NONE);
    assert_eq!(
        kept.masks.dst_access,
        vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
    );
    assert_eq!(kept.old_layout, vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(kept.new_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);

    let discarded = transition(Contents::Discard);
    assert_eq!(discarded.masks, kept.masks);
    assert_eq!(discarded.old_layout, vk::ImageLayout::UNDEFINED);
}

#[test]
fn host_accesses_use_the_host_stage() {
    let masks = memory_masks(&[Access::TransferWrite], &[Access::HostRead])
        .unwrap()
        .unwrap();
    assert_eq!(masks.dst_stage, vk::PipelineStageFlags2::HOST);
    assert_eq!(masks.dst_access, vk::AccessFlags2::HOST_READ);
}

#[test]
fn depth_accesses_cover_both_test_stages() {
    let tests = vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS;
    let info = Access::DepthStencilAttachmentWrite.info();
    assert_eq!(info.stage, tests);
    assert_eq!(
        info.layout,
        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
    );
    assert_eq!(
        Access::DepthStencilAttachmentRead.info().layout,
        vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
    );
}

#[test]
fn ownership_transfers_always_get_masks() {
    let read_to_read = ownership_masks(
        &[Access::TransferRead],
        &[Access::TransferRead],
        Contents::Keep,
    )
    .unwrap();
    assert_eq!(
        read_to_read.masks.src_stage,
        vk::PipelineStageFlags2::ALL_TRANSFER
    );
    assert_eq!(
        read_to_read.masks.dst_stage,
        vk::PipelineStageFlags2::ALL_TRANSFER
    );
    assert_eq!(read_to_read.old_layout, read_to_read.new_layout);
    let write_to_read = ownership_masks(
        &[Access::TransferWrite],
        &[Access::TransferRead],
        Contents::Keep,
    )
    .unwrap();
    assert_eq!(
        write_to_read.masks.src_access,
        vk::AccessFlags2::TRANSFER_WRITE
    );
    assert_eq!(
        write_to_read.old_layout,
        vk::ImageLayout::TRANSFER_DST_OPTIMAL
    );
    assert_eq!(
        write_to_read.new_layout,
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL
    );
    let discarded = ownership_masks(
        &[Access::TransferWrite],
        &[Access::TransferRead],
        Contents::Discard,
    )
    .unwrap();
    assert_eq!(discarded.old_layout, vk::ImageLayout::UNDEFINED);
    assert!(ownership_masks(
        &[Access::TransferWrite, Access::TransferRead],
        &[],
        Contents::Keep
    )
    .is_err());
}

#[test]
fn conditional_rendering_reads_its_predicate_in_its_own_stage() {
    let masks = memory_masks(
        &[Access::TransferWrite],
        &[Access::ConditionalRenderingRead],
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        masks.dst_stage,
        vk::PipelineStageFlags2::CONDITIONAL_RENDERING_EXT
    );
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::CONDITIONAL_RENDERING_READ_EXT
    );
    assert!(!Access::ConditionalRenderingRead.info().writes);
}

#[test]
fn transform_feedback_writes_data_and_counters_in_its_stage() {
    use vk::AccessFlags2 as A;
    use vk::PipelineStageFlags2 as S;
    let data = Access::TransformFeedbackWrite.info();
    assert_eq!(
        (data.stage, data.access, data.writes),
        (
            S::TRANSFORM_FEEDBACK_EXT,
            A::TRANSFORM_FEEDBACK_WRITE_EXT,
            true
        )
    );
    let counter = Access::TransformFeedbackCounterWrite.info();
    assert_eq!(
        (counter.stage, counter.access, counter.writes),
        (
            S::TRANSFORM_FEEDBACK_EXT,
            A::TRANSFORM_FEEDBACK_COUNTER_WRITE_EXT,
            true
        )
    );
    // Counters are read to resume capture and by byte-count draws.
    let read = Access::TransformFeedbackCounterRead.info();
    assert_eq!(
        (read.stage, read.access, read.writes),
        (
            S::TRANSFORM_FEEDBACK_EXT | S::DRAW_INDIRECT,
            A::TRANSFORM_FEEDBACK_COUNTER_READ_EXT,
            false
        )
    );
}

#[test]
fn task_and_mesh_shaders_have_their_own_stages() {
    let masks = memory_masks(
        &[Access::ShaderStorageWrite(Shader::Compute)],
        &[
            Access::ShaderStorageRead(Shader::Task),
            Access::ShaderStorageRead(Shader::Mesh),
        ],
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        masks.dst_stage,
        vk::PipelineStageFlags2::TASK_SHADER_EXT | vk::PipelineStageFlags2::MESH_SHADER_EXT
    );
}

#[test]
fn an_image_barrier_to_no_access_has_no_layout_to_change_to() {
    let before = [Access::ColorAttachmentWrite];
    assert_eq!(
        image_masks(&before, &[], Contents::Keep),
        Err(BarrierError::NoNewLayout)
    );
    assert_eq!(image_masks(&[], &[], Contents::Keep), Ok(None));
    for contents in [Contents::Keep, Contents::Discard] {
        assert_eq!(
            image_ownership_masks(&before, &[], contents),
            Err(BarrierError::NoNewLayout),
            "{contents:?}"
        );
    }
}

#[test]
fn buffers_move_between_queues_whatever_layouts_images_would_need() {
    let reads = [
        Access::TransferRead,
        Access::UniformRead(Shader::Fragment),
        Access::ShaderSampledRead(Shader::Compute),
    ];
    let masks = buffer_ownership_masks(&[Access::TransferWrite], &reads).unwrap();
    assert_eq!(masks.src_access, vk::AccessFlags2::TRANSFER_WRITE);
    assert_eq!(
        masks.dst_access,
        vk::AccessFlags2::TRANSFER_READ
            | vk::AccessFlags2::UNIFORM_READ
            | vk::AccessFlags2::SHADER_SAMPLED_READ
    );
    // The release and the acquire are needed even between reads.
    assert!(buffer_ownership_masks(&reads, &reads).is_ok());
    assert!(buffer_ownership_masks(&[Access::TransferWrite], &[]).is_ok());
    assert_eq!(
        buffer_ownership_masks(&[Access::TransferWrite, Access::TransferRead], &[]),
        Err(BarrierError::WriteWithOtherAccesses)
    );
}
