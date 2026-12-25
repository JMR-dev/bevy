//! Unit tests for the dependencies between subpasses.

use ash::vk;
use ash::vk::AccessFlags2 as Accesses;
use ash::vk::DependencyFlags as Flags;
use ash::vk::PipelineStageFlags2 as Stages;

use super::dependency_rules::check_dependencies;
use super::{AttachmentReference, RenderPassError, SubpassDependency, SubpassDesc};

const EXTERNAL: u32 = vk::SUBPASS_EXTERNAL;

#[track_caller]
fn assert_refused(result: Result<(), RenderPassError>, error: RenderPassError) {
    assert_eq!(result, Err(error));
}

/// A dependency of `dst_subpass` on `src_subpass`, with no stages.
fn between(src_subpass: u32, dst_subpass: u32) -> SubpassDependency {
    SubpassDependency {
        src_subpass,
        dst_subpass,
        ..SubpassDependency::default()
    }
}

/// Checks `dependency` between two subpasses that each render `view_mask`,
/// on a device with the features `on`.
fn check_with(
    dependency: SubpassDependency,
    view_mask: u32,
    on: &[&str],
) -> Result<(), RenderPassError> {
    let subpass = SubpassDesc {
        view_mask,
        ..SubpassDesc::default()
    };
    check_dependencies(&[dependency], &[subpass, subpass], |needed| {
        on.contains(&needed.name())
    })
}

/// As [`check_with`], without multiview or features.
fn check(dependency: SubpassDependency) -> Result<(), RenderPassError> {
    check_with(dependency, 0, &[])
}

#[test]
fn dependencies_name_subpasses_in_order() {
    for (src, dst) in [(EXTERNAL, 0), (0, 0), (0, 1), (1, EXTERNAL)] {
        assert_eq!(check(between(src, dst)), Ok(()), "{src} to {dst}");
    }
    let refused = [
        ((0, 2), "a dependency names no subpass"),
        ((2, EXTERNAL), "a dependency names no subpass"),
        (
            (EXTERNAL, EXTERNAL),
            "a dependency can't be external at both ends",
        ),
        (
            (1, 0),
            "a dependency can't run from a later subpass to an earlier one",
        ),
    ];
    for ((src, dst), reason) in refused {
        let result = check(between(src, dst));
        assert_refused(result, RenderPassError::Invalid(reason));
    }
}

#[test]
fn subpasses_preserve_what_an_earlier_one_they_depend_on_keeps() {
    let colors = [AttachmentReference::new(
        0,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    )];
    let draws = SubpassDesc::colors(&colors);
    let preserves = SubpassDesc {
        preserve: &[0],
        ..SubpassDesc::default()
    };
    let check = |subpasses: &[SubpassDesc<'_>], dependencies: &[SubpassDependency]| {
        check_dependencies(dependencies, subpasses, |_| false)
    };
    let passes = [draws, preserves, preserves];
    let chain = [between(0, 1), between(1, 2)];
    assert_eq!(check(&passes, &chain), Ok(()));
    assert_eq!(check(&passes, &[between(0, 1), between(0, 2)]), Ok(()));
    let reason = "a subpass depends on an earlier one that keeps what it preserves";
    let refused: [(&[SubpassDesc<'_>], &[SubpassDependency]); 5] = [
        (&passes, &[]),
        (&passes, &chain[..1]),
        (&passes[1..2], &[between(EXTERNAL, 0)]),
        (&passes[1..2], &[between(0, 0)]),
        (&[SubpassDesc::default(), preserves], &chain[..1]),
    ];
    for (subpasses, dependencies) in refused {
        let result = check(subpasses, dependencies);
        assert_refused(result, RenderPassError::Invalid(reason));
    }
}

#[test]
fn view_local_dependencies_run_between_multiview_subpasses() {
    let local = |src, dst| SubpassDependency {
        flags: Flags::VIEW_LOCAL,
        ..between(src, dst)
    };
    assert_eq!(check_with(local(0, 1), 0b11, &[]), Ok(()));
    assert_eq!(check_with(local(0, 0), 0b11, &[]), Ok(()));
    let reason = "a view-local dependency runs between multiview subpasses";
    for (dependency, view_mask) in [
        (local(0, 1), 0),
        (local(EXTERNAL, 0), 0b11),
        (local(1, EXTERNAL), 0b11),
    ] {
        let result = check_with(dependency, view_mask, &[]);
        assert_refused(result, RenderPassError::Invalid(reason));
    }
}

#[test]
fn view_offsets_need_a_view_local_dependency_between_two_subpasses() {
    let offset = |dst_subpass, flags| SubpassDependency {
        flags,
        view_offset: -1,
        ..between(0, dst_subpass)
    };
    let local = Flags::VIEW_LOCAL;
    assert_eq!(check_with(offset(1, local), 0b11, &[]), Ok(()));
    let reason = "only a view-local dependency between two subpasses has a view offset";
    for dependency in [offset(1, Flags::empty()), offset(0, local)] {
        let result = check_with(dependency, 0b11, &[]);
        assert_refused(result, RenderPassError::Invalid(reason));
    }
}

#[test]
fn subpasses_with_several_views_depend_on_themselves_by_view() {
    assert_eq!(check_with(between(0, 0), 0b10, &[]), Ok(()));
    assert_eq!(check_with(between(0, 1), 0b11, &[]), Ok(()));
    let result = check_with(between(0, 0), 0b11, &[]);
    let reason = "a subpass with several views depends on itself view by view";
    assert_refused(result, RenderPassError::Invalid(reason));
}

#[test]
fn flags_are_ones_for_subpasses() {
    let flagged = |flags| SubpassDependency {
        flags,
        ..between(0, 1)
    };
    let known = Flags::BY_REGION | Flags::DEVICE_GROUP;
    assert_eq!(check(flagged(known)), Ok(()));
    // `QUEUE_FAMILY_OWNERSHIP_TRANSFER_USE_ALL_STAGES_KHR`, newer than ash
    // 0.38.
    let all_stages = Flags::from_raw(0x20);
    let reason = "a dependency has a flag that isn't for subpasses";
    assert_refused(check(flagged(all_stages)), RenderPassError::Invalid(reason));

    let feedback = flagged(Flags::FEEDBACK_LOOP_EXT);
    let feature = "attachmentFeedbackLoopLayout";
    assert_refused(check(feedback), RenderPassError::FeatureNotEnabled(feature));
    assert_eq!(check_with(feedback, 0, &[feature]), Ok(()));
}

#[test]
fn a_subpass_waits_for_its_own_pixels_by_region() {
    let own = |src_stages, dst_stages, flags| SubpassDependency {
        src_stages,
        dst_stages,
        flags,
        ..between(0, 0)
    };
    let (fragment, vertex) = (Stages::FRAGMENT_SHADER, Stages::VERTEX_SHADER);
    let output = Stages::COLOR_ATTACHMENT_OUTPUT;
    let (none, by_region) = (Flags::empty(), Flags::BY_REGION);
    let fine = [
        own(output, fragment, by_region),
        own(output, Stages::NONE, none),
        own(vertex, fragment, none),
        own(vertex, vertex, none),
    ];
    for dependency in fine {
        assert_eq!(check(dependency), Ok(()), "{dependency:?}");
    }

    let only_pixels = "within a subpass, only fragment shaders and attachments wait for them";
    let regions = "within a subpass, fragment shaders and attachments wait by region";
    let refused = [
        (own(output, vertex, by_region), only_pixels),
        (own(output, fragment | vertex, by_region), only_pixels),
        (own(Stages::ALL_GRAPHICS, vertex, by_region), only_pixels),
        (own(output, Stages::ALL_GRAPHICS, by_region), only_pixels),
        (own(output, fragment, none), regions),
    ];
    for (dependency, reason) in refused {
        assert_refused(check(dependency), RenderPassError::Invalid(reason));
    }

    let to_the_next = SubpassDependency {
        dst_subpass: 1,
        ..own(output, vertex, none)
    };
    assert_eq!(check(to_the_next), Ok(()));
}

#[test]
fn both_ends_name_stages_whose_features_are_on() {
    let mesh = Stages::MESH_SHADER_EXT;
    let from = SubpassDependency {
        src_stages: mesh,
        ..between(0, 1)
    };
    let to = SubpassDependency {
        dst_stages: mesh,
        ..between(0, 1)
    };
    let feature = "meshShader";
    for dependency in [from, to] {
        let refused = RenderPassError::FeatureNotEnabled(feature);
        assert_refused(check(dependency), refused);
        assert_eq!(check_with(dependency, 0, &[feature]), Ok(()));
    }
}

#[test]
fn subpasses_run_only_graphics_stages() {
    let ends = |src_subpass, src_stages, dst_subpass, dst_stages| SubpassDependency {
        src_stages,
        dst_stages,
        ..between(src_subpass, dst_subpass)
    };
    let (copy, compute) = (Stages::COPY, Stages::COMPUTE_SHADER);
    let (graphics, all) = (Stages::ALL_GRAPHICS, Stages::ALL_COMMANDS);
    let fine = [
        ends(EXTERNAL, copy, 0, graphics),
        ends(0, all, 1, graphics),
        ends(1, graphics, EXTERNAL, compute | Stages::HOST),
    ];
    for dependency in fine {
        assert_eq!(check(dependency), Ok(()), "{dependency:?}");
    }
    let refused = [
        ends(0, copy, EXTERNAL, copy),
        ends(EXTERNAL, copy, 0, compute),
        ends(0, all | compute, 1, graphics),
    ];
    for dependency in refused {
        let reason = "a subpass runs only the stages of graphics pipelines";
        assert_refused(check(dependency), RenderPassError::Invalid(reason));
    }
}

#[test]
fn both_ends_name_accesses_their_stages_make() {
    let output = Stages::COLOR_ATTACHMENT_OUTPUT;
    let fragment = Stages::FRAGMENT_SHADER;
    let ends = |src_accesses, dst_accesses| SubpassDependency {
        src_stages: output,
        src_accesses,
        dst_stages: fragment,
        dst_accesses,
        ..between(0, 1)
    };
    let (write, read) = (
        Accesses::COLOR_ATTACHMENT_WRITE,
        Accesses::INPUT_ATTACHMENT_READ,
    );
    assert_eq!(check(ends(write, read)), Ok(()));
    let reason = "a dependency's stages don't make all of its accesses";
    for dependency in [ends(read, read), ends(write, write | read)] {
        assert_refused(check(dependency), RenderPassError::Invalid(reason));
    }

    let traced = ends(write, Accesses::ACCELERATION_STRUCTURE_READ_KHR);
    assert_refused(check(traced), RenderPassError::Invalid(reason));
    assert_eq!(check_with(traced, 0, &["rayQuery"]), Ok(()));
}
