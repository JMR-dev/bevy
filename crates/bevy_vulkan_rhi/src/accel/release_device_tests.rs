//! Device tests that a structure lets go of what its old contents named
//! once the submission that replaces them has finished, and not before.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::time::Duration;

use ash::vk;

use super::serial_device_tests::{serial_buffer, serialized_size};
use super::test_scene::{instance_in, order_builds, ray_device, ray_request, Scene, BUILD, INPUT};
use super::{
    instance, instance_bytes, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Level,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::gate::{while_all_pending, while_pending};
use crate::commands::{
    CommandList, CommandPool, CommandRecorder, CopyMode, QueueTimeline, SecondaryUsage,
};
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::{Lifetime, MemoryError, MemoryUsage};
use crate::queue_selection::QueueRole;
use crate::test_support::{skip, test_device_with, TestDevice};

const WAIT: Duration = Duration::from_secs(10);

type Flags = vk::BuildAccelerationStructureFlagsKHR;

/// What every top level here is built with.
const TOP_FLAGS: Flags = Flags::from_raw(BUILD.as_raw() | Flags::ALLOW_UPDATE.as_raw());

/// Contents for a top level: a built bottom level, and the instance of it.
struct Contents {
    bottom: Arc<AccelerationStructure>,
    instances: Arc<Buffer>,
}

impl Contents {
    /// New ones, which nothing else keeps alive.
    fn new(scene: &Scene) -> Self {
        let triangle = [scene.triangle()];
        let bottom = scene.structure(Level::Bottom, BUILD, triangle[0]);
        scene.run(|recorder| {
            order_builds(recorder);
            // SAFETY: the vertices were written when the scene was made, and
            // the barrier orders earlier uses of the scratch memory.
            unsafe {
                recorder.build_acceleration_structure(&BuildDesc {
                    destination: &bottom,
                    mode: BuildMode::Build,
                    flags: BUILD,
                    geometries: &triangle,
                    scratch: BufferSlice::whole(&scene.scratch),
                    bottom_levels: &[],
                })
            }
            .unwrap();
        });
        scene.timeline.maintain(usize::MAX);
        let instances = instance_buffer(scene, &bottom);
        Self { bottom, instances }
    }

    fn watch(&self) -> Weak<AccelerationStructure> {
        Arc::downgrade(&self.bottom)
    }
}

/// A buffer with one instance of `bottom`.
fn instance_buffer(scene: &Scene, bottom: &AccelerationStructure) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "one instance",
        size: 64,
        usage: INPUT,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    let buffer = Buffer::new(&scene.allocator, &desc).unwrap();
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let flags = vk::GeometryInstanceFlagsKHR::TRIANGLE_FACING_CULL_DISABLE;
    let packed = instance(identity, (0, 0xff), (0, flags), bottom.address()).unwrap();
    let bytes = instance_bytes(&packed);
    buffer.map().unwrap().write(0, &bytes).unwrap();
    buffer
}

/// A top level with room for one instance, not yet built.
fn top_level(scene: &Scene) -> Arc<AccelerationStructure> {
    scene.structure(Level::Top, TOP_FLAGS, scene.instance_geometry())
}

/// Records a build of `top` for `contents`, after every earlier one.
fn rebuild(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
    contents: &Contents,
) {
    let named = [&contents.bottom];
    build(
        recorder,
        scene,
        (BuildMode::Build, top),
        &contents.instances,
        &named,
    );
}

/// Records an update of `source` into `destination`, after every earlier
/// build, for the bottom level that `instances` holds and `named` may name.
fn update(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    (source, destination): (&Arc<AccelerationStructure>, &Arc<AccelerationStructure>),
    instances: &Arc<Buffer>,
    named: &[&Arc<AccelerationStructure>],
) {
    let mode = BuildMode::Update { source };
    build(recorder, scene, (mode, destination), instances, named);
}

fn build(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    (mode, destination): (BuildMode<'_>, &Arc<AccelerationStructure>),
    instances: &Arc<Buffer>,
    named: &[&Arc<AccelerationStructure>],
) {
    let geometries = [instance_in(instances)];
    let build = BuildDesc {
        destination,
        mode,
        flags: TOP_FLAGS,
        geometries: &geometries,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: named,
    };
    order_builds(recorder);
    // SAFETY: the bottom level is built and its instance written; the
    // barrier orders earlier builds, which use the same memory.
    unsafe { recorder.build_acceleration_structure(&build) }.unwrap();
}

/// Rebuilds `top` for new contents, waits, and returns what watches them.
fn rebuild_and_wait(
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
) -> Weak<AccelerationStructure> {
    let contents = Contents::new(scene);
    scene.run(|recorder| rebuild(recorder, scene, top, &contents));
    scene.timeline.maintain(usize::MAX);
    contents.watch()
}

/// Which of `watched` are still alive.
fn alive(watched: &[Weak<AccelerationStructure>]) -> Vec<bool> {
    watched.iter().map(|weak| weak.strong_count() > 0).collect()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn rebuilding_in_place_keeps_only_the_newest_bottom_level() {
    let Some(test) = ray_device("rebuilding_in_place_keeps_only_the_newest_bottom_level") else {
        return;
    };
    let scene = Scene::new(&test);
    let top = top_level(&scene);
    let watched: Vec<_> = (0..100).map(|_| rebuild_and_wait(&scene, &top)).collect();
    let alive = alive(&watched);
    let count = alive.iter().filter(|alive| **alive).count();
    assert_eq!((count, alive.last()), (1, Some(&true)));
    drop((top, scene));
    test.finish();
}

/// Checks that all of `old`, which `top` holds, stay alive while a rebuild
/// for new contents is recorded and pending, and go once it has finished.
fn assert_next_rebuild_releases(
    test: &TestDevice,
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
    old: &[Weak<AccelerationStructure>],
) {
    let all = vec![true; old.len()];
    let next = Contents::new(scene);
    let list = scene.list(|recorder| rebuild(recorder, scene, top, &next));
    assert_eq!(alive(old), all, "once the rebuild is recorded");
    let pending = while_pending(test, &scene.timeline, list, || {
        scene.timeline.maintain(usize::MAX);
        alive(old)
    });
    assert_eq!(pending, all, "while the rebuild is pending");
    assert_eq!(alive(old), vec![false; old.len()], "after the rebuild");
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_rebuild_keeps_what_it_replaces_until_it_finishes() {
    let Some(test) = ray_device("a_rebuild_keeps_what_it_replaces_until_it_finishes") else {
        return;
    };
    let scene = Scene::new(&test);
    let top = top_level(&scene);
    let old = rebuild_and_wait(&scene, &top);
    assert_next_rebuild_releases(&test, &scene, &top, &[old]);
    drop((top, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn an_update_that_names_nothing_keeps_the_bottom_levels() {
    let Some(test) = ray_device("an_update_that_names_nothing_keeps_the_bottom_levels") else {
        return;
    };
    let scene = Scene::new(&test);
    let top = top_level(&scene);
    let contents = Contents::new(&scene);
    let (instances, old) = (contents.instances.clone(), contents.watch());
    scene.run(|recorder| rebuild(recorder, &scene, &top, &contents));
    drop(contents);
    for _ in 0..2 {
        scene.run(|recorder| update(recorder, &scene, (&top, &top), &instances, &[]));
        scene.timeline.maintain(usize::MAX);
        assert!(old.strong_count() > 0);
    }
    assert_next_rebuild_releases(&test, &scene, &top, &[old]);
    drop((instances, top, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn an_update_lets_go_of_bottom_levels_it_no_longer_names() {
    let Some(test) = ray_device("an_update_lets_go_of_bottom_levels_it_no_longer_names") else {
        return;
    };
    let scene = Scene::new(&test);
    let top = top_level(&scene);
    let old = rebuild_and_wait(&scene, &top);
    let contents = Contents::new(&scene);
    let list = scene.list(|recorder| {
        let named = [&contents.bottom];
        update(recorder, &scene, (&top, &top), &contents.instances, &named);
    });
    let new = contents.watch();
    drop(contents);
    let watched = [old, new];
    let pending = while_pending(&test, &scene.timeline, list, || alive(&watched));
    assert_eq!(pending, [true, true]);
    assert_eq!(alive(&watched), [false, true]);
    let [_, new] = watched;
    assert_next_rebuild_releases(&test, &scene, &top, &[new]);
    drop((top, scene));
    test.finish();
}

/// Records how `copy` gets the contents of `source`, whose instance is in
/// `instances`: by a copy, or by an update that names nothing.
type Derive = fn(&mut CommandRecorder<'_>, &Scene, [&Arc<AccelerationStructure>; 2], &Arc<Buffer>);

fn derive_by_copy(
    recorder: &mut CommandRecorder<'_>,
    _: &Scene,
    [source, copy]: [&Arc<AccelerationStructure>; 2],
    _: &Arc<Buffer>,
) {
    order_builds(recorder);
    // SAFETY: the source is built, and the barrier orders its build.
    unsafe { recorder.copy_acceleration_structure(source, copy, CopyMode::Clone) }.unwrap();
}

fn derive_by_update(
    recorder: &mut CommandRecorder<'_>,
    scene: &Scene,
    [source, copy]: [&Arc<AccelerationStructure>; 2],
    instances: &Arc<Buffer>,
) {
    update(recorder, scene, (source, copy), instances, &[]);
}

/// Checks a structure that `derive` gives the contents of another keeps
/// them alive once the other is rebuilt and dropped.
fn check_derived_contents(test: &TestDevice, scene: &Scene, derive: Derive) {
    let (source, copy) = (top_level(scene), top_level(scene));
    let contents = Contents::new(scene);
    let (instances, old) = (contents.instances.clone(), contents.watch());
    scene.run(|recorder| rebuild(recorder, scene, &source, &contents));
    drop(contents);
    let derived = scene.list(|recorder| derive(recorder, scene, [&source, &copy], &instances));
    // Recorded before the first list is submitted: what the copy holds is
    // what its source held when it was recorded.
    let next = Contents::new(scene);
    let rebuilt = scene.list(|recorder| rebuild(recorder, scene, &source, &next));
    while_all_pending(test, &scene.timeline, vec![derived], || ());
    while_all_pending(test, &scene.timeline, vec![rebuilt], || ());
    drop(source);
    assert_eq!(alive(&[old.clone(), next.watch()]), [true, true]);
    assert_next_rebuild_releases(test, scene, &copy, &[old]);
}

#[test]
#[ignore = "needs a Vulkan device"]
fn copies_and_updates_elsewhere_keep_their_sources_bottom_levels() {
    let name = "copies_and_updates_elsewhere_keep_their_sources_bottom_levels";
    let Some(test) = ray_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    for derive in [derive_by_copy as Derive, derive_by_update] {
        check_derived_contents(&test, &scene, derive);
    }
    drop(scene);
    test.finish();
}

/// Lists of one submission that rebuild `top` for each of two contents.
type RebuildTwice = fn(&Scene, &Arc<AccelerationStructure>, [&Contents; 2]) -> Vec<CommandList>;

fn in_one_list(
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
    [first, last]: [&Contents; 2],
) -> Vec<CommandList> {
    vec![scene.list(|recorder| {
        rebuild(recorder, scene, top, first);
        rebuild(recorder, scene, top, last);
    })]
}

fn in_two_lists(
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
    contents: [&Contents; 2],
) -> Vec<CommandList> {
    let list = |contents| scene.list(|recorder| rebuild(recorder, scene, top, contents));
    contents.map(list).into()
}

fn in_a_secondary_list(
    scene: &Scene,
    top: &Arc<AccelerationStructure>,
    [first, last]: [&Contents; 2],
) -> Vec<CommandList> {
    vec![scene.list(|recorder| {
        rebuild(recorder, scene, top, first);
        let mut pool = CommandPool::new(&scene.timeline, "secondary").unwrap();
        let mut secondary = pool.begin_secondary(&SecondaryUsage::Standalone).unwrap();
        rebuild(&mut secondary, scene, top, last);
        let secondary = secondary.finish().unwrap();
        // SAFETY: the secondary list orders its build after this one's.
        unsafe { recorder.execute_commands(vec![secondary]) }.unwrap();
    })]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn a_submission_keeps_what_it_builds_and_replaces_itself() {
    let Some(test) = ray_device("a_submission_keeps_what_it_builds_and_replaces_itself") else {
        return;
    };
    let scene = Scene::new(&test);
    for rebuild_twice in [
        in_one_list as RebuildTwice,
        in_two_lists,
        in_a_secondary_list,
    ] {
        let top = top_level(&scene);
        let old = rebuild_and_wait(&scene, &top);
        let contents = [Contents::new(&scene), Contents::new(&scene)];
        let lists = rebuild_twice(&scene, &top, [&contents[0], &contents[1]]);
        let [first, last] = contents.map(|contents| contents.watch());
        let watched = [old, first, last];
        assert_eq!(alive(&watched), [true; 3], "once recorded");
        let pending = while_all_pending(&test, &scene.timeline, lists, || alive(&watched));
        assert_eq!(pending, [true; 3], "while pending");
        assert_eq!(
            alive(&watched),
            [false, false, true],
            "after the submission"
        );
        let [_, _, last] = watched;
        assert_next_rebuild_releases(&test, &scene, &top, &[last]);
    }
    drop(scene);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn lists_never_submitted_or_refused_release_nothing() {
    let Some(test) = ray_device("lists_never_submitted_or_refused_release_nothing") else {
        return;
    };
    let scene = Scene::new(&test);
    let top = top_level(&scene);
    let old = rebuild_and_wait(&scene, &top);
    let unused = Contents::new(&scene);
    let list = || scene.list(|recorder| rebuild(recorder, &scene, &top, &unused));
    drop(list());
    assert!(old.strong_count() > 0, "after a dropped list");
    let refused_list = list();
    let mapping = unused.instances.map().unwrap();
    // SAFETY: no semaphores, and the submission is refused.
    let refused = unsafe { scene.timeline.submit(vec![refused_list], &[], &[]) };
    assert!(
        matches!(
            refused,
            Err(VulkanError::Memory(MemoryError::AlreadyMapped))
        ),
        "{refused:?}"
    );
    drop(mapping);
    assert!(old.strong_count() > 0, "after a refused list");
    let watched = [old, unused.watch()];
    drop(unused);
    assert_next_rebuild_releases(&test, &scene, &top, &watched[..1]);
    assert_eq!(alive(&watched), [false, false]);
    drop((top, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn deserializing_lets_go_of_the_old_contents_and_keeps_the_new() {
    let name = "deserializing_lets_go_of_the_old_contents_and_keeps_the_new";
    let Some(test) = ray_device(name) else {
        return;
    };
    let scene = Scene::new(&test);
    let (original, restored) = (top_level(&scene), top_level(&scene));
    let contents = Contents::new(&scene);
    scene.run(|recorder| rebuild(recorder, &scene, &original, &contents));
    let (memory, offset) = serial_buffer(&scene, serialized_size(&scene, &original));
    let serialized = BufferSlice {
        buffer: &memory,
        offset,
    };
    scene.run(|recorder| {
        // SAFETY: the structure was built by an earlier submission, and the
        // memory holds the size the query reported.
        unsafe { recorder.serialize_acceleration_structure(&original, serialized) }.unwrap();
    });
    drop(original);
    let watched = [rebuild_and_wait(&scene, &restored), contents.watch()];
    let list = scene.list(|recorder| {
        let named = [&contents.bottom];
        // SAFETY: the host waited for the serialization, whose data this
        // device wrote and names the bottom level, and for the last build.
        unsafe { recorder.deserialize_acceleration_structure(serialized, &restored, &named) }
            .unwrap();
    });
    drop(contents);
    let pending = while_pending(&test, &scene.timeline, list, || alive(&watched));
    assert_eq!(pending, [true, true]);
    assert_eq!(alive(&watched), [false, true]);
    assert_next_rebuild_releases(&test, &scene, &restored, &watched[1..]);
    drop((restored, memory, scene));
    test.finish();
}

/// `timeline`'s semaphore at the value of its next submission, once all of
/// those before it have finished.
fn at_next_value(timeline: &QueueTimeline) -> vk::SemaphoreSubmitInfo<'static> {
    vk::SemaphoreSubmitInfo::default()
        .semaphore(timeline.semaphore())
        .value(timeline.completed().unwrap() + 1)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
}

/// A device whose graphics and async compute roles have a queue each.
fn device_with_two_queues(test_name: &'static str) -> Option<TestDevice> {
    let request = DeviceRequest {
        queue_roles: vec![QueueRole::Graphics, QueueRole::AsyncCompute],
        ..ray_request()
    };
    let test = test_device_with(test_name, &request)?;
    let compute = test.device.queue(QueueRole::AsyncCompute).unwrap().slot();
    if test.device.graphics_queue().slot() == compute {
        skip(test_name, &"both roles share a queue");
        test.finish();
        return None;
    }
    Some(test)
}

#[test]
#[ignore = "needs a Vulkan device"]
fn another_queues_build_is_replaced_only_once_it_has_finished() {
    let Some(test) =
        device_with_two_queues("another_queues_build_is_replaced_only_once_it_has_finished")
    else {
        return;
    };
    let graphics = Scene::new(&test);
    let compute = Scene::for_role(&test.device, QueueRole::AsyncCompute);
    let top = top_level(&graphics);
    let (last, first) = (Contents::new(&graphics), Contents::new(&compute));
    let watched = [last.watch(), first.watch()];
    let last_list = graphics.list(|recorder| rebuild(recorder, &graphics, &top, &last));
    let first_list = compute.list(|recorder| rebuild(recorder, &compute, &top, &first));
    drop((first, last));
    // The graphics queue's build is submitted first, but waits for the
    // compute queue's, so it is the one whose contents stay.
    let compute_done = at_next_value(&compute.timeline);
    // SAFETY: the compute queue's submission below signals the value.
    let last = unsafe {
        graphics
            .timeline
            .submit(vec![last_list], &[compute_done], &[])
    }
    .unwrap();
    // SAFETY: no semaphores; the other queue waits for this submission.
    unsafe { compute.timeline.submit(vec![first_list], &[], &[]) }.unwrap();
    assert!(graphics.timeline.wait(last, WAIT).unwrap());
    compute.timeline.maintain(usize::MAX);
    graphics.timeline.maintain(usize::MAX);
    assert_eq!(alive(&watched), [true, true], "their order wasn't known");
    assert_next_rebuild_releases(&test, &compute, &top, &watched);
    drop((top, compute, graphics));
    test.finish();
}
