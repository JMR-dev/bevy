//! Device tests that a structure lets go of what its old contents named
//! once the submission that replaces them has finished, and not before.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

use ash::vk;

use super::test_scene::{instance_in, order_builds, ray_device, Scene, BUILD, INPUT};
use super::{
    instance, instance_bytes, AccelerationStructure, BufferSlice, BuildDesc, BuildMode, Level,
};
use crate::buffer::{Buffer, BufferDesc};
use crate::commands::CommandRecorder;
use crate::memory::{Lifetime, MemoryUsage};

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
    let geometries = [instance_in(&contents.instances)];
    let build = BuildDesc {
        destination: top,
        mode: BuildMode::Build,
        flags: TOP_FLAGS,
        geometries: &geometries,
        scratch: BufferSlice::whole(&scene.scratch),
        bottom_levels: &[&contents.bottom],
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
