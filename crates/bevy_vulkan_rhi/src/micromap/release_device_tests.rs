//! Device tests that a bottom level lets go of the micromaps its old
//! contents read once the submission that replaces them has finished, and
//! not before.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

use ash::vk;

use super::device_tests::{
    attached_triangle, build_micromap, micromap_device, Flags, Inputs, OPAQUE, TRIANGLES,
};
use super::{usage_counts, AttachedMicromap, Micromap};
use crate::accel::test_scene::{order_builds, Scene, BUILD};
use crate::accel::{AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Level};
use crate::commands::gate::while_pending;
use crate::commands::{CommandRecorder, CopyMode};
use crate::test_support::TestDevice;

type BuildFlags = vk::BuildAccelerationStructureFlagsKHR;

/// What every bottom level here is built with.
const BOTTOM_FLAGS: BuildFlags = BuildFlags::from_raw(
    BUILD.as_raw()
        | BuildFlags::ALLOW_UPDATE.as_raw()
        | BuildFlags::ALLOW_OPACITY_MICROMAP_UPDATE_EXT.as_raw(),
);

fn micromap(scene: &Scene) -> Arc<Micromap> {
    let inputs = Inputs::new(scene, OPAQUE, &[]);
    let built = build_micromap(scene, &inputs, Flags::PREFER_FAST_TRACE);
    scene.timeline.maintain(usize::MAX);
    built
}

/// Records a build of `bottom`, or an update in place, that attaches
/// `micromap` to the scene's triangle, after every earlier build.
fn build(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    (mode, bottom): (BuildMode<'_>, &Arc<AccelerationStructure>),
    micromap: &Arc<Micromap>,
) {
    let counts = usage_counts(&TRIANGLES);
    let attached = AttachedMicromap {
        micromap,
        indices: None,
        base_triangle: 0,
        usage_counts: &counts,
    };
    let geometries = [attached_triangle(scene, attached)];
    let build = BuildDesc {
        destination: bottom,
        mode,
        flags: BOTTOM_FLAGS,
        geometries: &geometries,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[],
    };
    order_builds(recorder);
    // SAFETY: the micromap was built by an earlier submission, which the
    // host waited for; the barrier orders earlier builds.
    unsafe { recorder.build_acceleration_structure(&build) }.unwrap();
}

/// A bottom level built with a new micromap, which only it keeps alive.
fn bottom_level(scene: &Scene) -> (Arc<AccelerationStructure>, Weak<Micromap>) {
    let micromap = micromap(scene);
    let counts = usage_counts(&TRIANGLES);
    let attached = AttachedMicromap {
        micromap: &micromap,
        indices: None,
        base_triangle: 0,
        usage_counts: &counts,
    };
    let geometry = attached_triangle(scene, attached);
    let bottom = scene.structure(Level::Bottom, BOTTOM_FLAGS, geometry);
    scene.run(|recorder| build(recorder, scene, (BuildMode::Build, &bottom), &micromap));
    scene.timeline.maintain(usize::MAX);
    (bottom, Arc::downgrade(&micromap))
}

fn alive(watched: &[Weak<Micromap>]) -> Vec<bool> {
    watched.iter().map(|weak| weak.strong_count() > 0).collect()
}

/// Checks that a build of `bottom` for a new micromap lets go of `old` once
/// it has finished, and not before, and keeps the new one.
fn check_releases(
    test: &TestDevice,
    scene: &Scene,
    (mode, bottom): (BuildMode<'_>, &Arc<AccelerationStructure>),
    old: Weak<Micromap>,
) {
    let new = micromap(scene);
    let list = scene.list(|recorder| build(recorder, scene, (mode, bottom), &new));
    let watched = [old, Arc::downgrade(&new)];
    drop(new);
    let pending = while_pending(test, &scene.timeline, list, || alive(&watched));
    assert_eq!(pending, [true, true], "while pending");
    assert_eq!(alive(&watched), [false, true], "once finished");
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rebuilt_and_updated_bottom_levels_let_go_of_old_micromaps() {
    let name = "rebuilt_and_updated_bottom_levels_let_go_of_old_micromaps";
    let Some(test) = micromap_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    let (rebuilt, old) = bottom_level(&scene);
    check_releases(&test, &scene, (BuildMode::Build, &rebuilt), old);
    let (updated, old) = bottom_level(&scene);
    let mode = BuildMode::Update { source: &updated };
    check_releases(&test, &scene, (mode, &updated), old);
    drop((updated, rebuilt, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_copied_bottom_level_keeps_its_sources_micromap() {
    let Some(test) = micromap_device("a_copied_bottom_level_keeps_its_sources_micromap") else {
        return;
    };
    let scene = Scene::new(&test);
    let (source, old) = bottom_level(&scene);
    let (copy, replaced) = bottom_level(&scene);
    scene.run(|recorder| {
        // SAFETY: the host waited for the builds of both.
        unsafe { recorder.copy_acceleration_structure(&source, &copy, CopyMode::Clone) }.unwrap();
    });
    let new = micromap(&scene);
    scene.run(|recorder| build(recorder, &scene, (BuildMode::Build, &source), &new));
    drop((source, new));
    scene.timeline.maintain(usize::MAX);
    assert_eq!(alive(&[old.clone(), replaced]), [true, false]);
    check_releases(&test, &scene, (BuildMode::Build, &copy), old);
    drop((copy, scene));
    test.finish();
}
