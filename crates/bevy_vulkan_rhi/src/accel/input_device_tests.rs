//! Device tests for what a build's geometries read: triangles with indices
//! and a transform, and boxes, built and traced; and the inputs a size
//! query refuses for their usage, index type or address, with the rule it
//! names when several are broken.

use alloc::sync::Arc;

use ash::vk;

use super::test_checks::Mismatches;
use super::test_scene::{ray_device, Scene, Tracer, BUILD, HITS, INPUT, UNDEFINED_FLAGS};
use super::{build_sizes, AccelError, BufferSlice, Geometry, Indices, Level, Triangles};
use crate::buffer::{Buffer, BufferDesc};
use crate::memory::{Lifetime, MemoryError, MemoryUsage};
use crate::test_support::TestDevice;

const MISSES: [u32; 4] = [0; 4];
const OPAQUE: vk::GeometryFlagsKHR = vk::GeometryFlagsKHR::OPAQUE;
/// Where each of the extra inputs starts past the first 256-byte aligned
/// address of their buffer, on the alignment a build needs of it.
const IDENTITY: u64 = 0;
const MOVED_AWAY: u64 = 48;
const INDICES_32: u64 = 96;
const INDICES_16: u64 = 112;
const ONE_CORNER_16: u64 = 120;
const BOX: u64 = 128;
const INSTANCE: u64 = 160;
const EXTRAS_SIZE: u64 = 224;

/// Transforms, indices, a box and room for an instance.
struct Extras {
    buffer: Arc<Buffer>,
    start: u64,
}

impl Extras {
    fn new(scene: &Scene) -> Self {
        let buffer = input_buffer(scene, EXTRAS_SIZE + 256, INPUT);
        let address = buffer.device_address().unwrap();
        let start = address.next_multiple_of(256) - address;
        let floats = |values: &[f32]| -> Vec<u8> {
            values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect()
        };
        let rows = |x: f32| floats(&[1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let corners: Vec<u8> = [0_u32, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
        let short_corners: Vec<u8> = [0_u16, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
        let mut map = buffer.map().unwrap();
        let mut write = |offset: u64, bytes: &[u8]| map.write(start + offset, bytes).unwrap();
        write(IDENTITY, &rows(0.0));
        write(MOVED_AWAY, &rows(10.0));
        write(INDICES_32, &corners);
        write(INDICES_16, &short_corners);
        write(ONE_CORNER_16, &[0; 6]);
        write(BOX, &floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        drop(map);
        Self { buffer, start }
    }

    fn at(&self, offset: u64) -> BufferSlice<'_> {
        BufferSlice {
            buffer: &self.buffer,
            offset: self.start + offset,
        }
    }

    fn indices(&self, offset: u64, index_type: vk::IndexType) -> Option<Indices<'_>> {
        let slice = self.at(offset);
        Some(Indices { slice, index_type })
    }

    fn boxes(&self, offset: u64, flags: vk::GeometryFlagsKHR) -> Geometry<'_> {
        Geometry::Aabbs {
            boxes: self.at(offset),
            stride: 24,
            count: 1,
            flags,
        }
    }

    fn instances(&self, offset: u64, flags: vk::GeometryFlagsKHR) -> Geometry<'_> {
        Geometry::Instances {
            instances: self.at(offset),
            count: 1,
            flags,
        }
    }

    /// `triangles` with indices of `index_type` that start at `offset`.
    fn indexed<'a>(
        &'a self,
        triangles: Triangles<'a>,
        offset: u64,
        index_type: vk::IndexType,
    ) -> Geometry<'a> {
        Geometry::Triangles(Triangles {
            indices: self.indices(offset, index_type),
            ..triangles
        })
    }

    /// An input of each kind at an address that isn't a multiple of what it
    /// holds, with the level it suits and the refusal.
    fn misaligned<'a>(
        &'a self,
        triangles: Triangles<'a>,
    ) -> [(Level, Geometry<'a>, AccelError); 5] {
        let unaligned = |what, offset, alignment| AccelError::Unaligned {
            what,
            value: self.at(offset).address().unwrap(),
            alignment,
        };
        let transformed = Geometry::Triangles(Triangles {
            transform: Some(self.at(IDENTITY + 8)),
            ..triangles
        });
        let short = self.indexed(triangles, INDICES_16 + 1, vk::IndexType::UINT16);
        let long = self.indexed(triangles, INDICES_32 + 2, vk::IndexType::UINT32);
        let (bottom, top) = (Level::Bottom, Level::Top);
        [
            (bottom, short, unaligned("index address", INDICES_16 + 1, 2)),
            (bottom, long, unaligned("index address", INDICES_32 + 2, 4)),
            (
                bottom,
                transformed,
                unaligned("transform address", IDENTITY + 8, 16),
            ),
            (
                bottom,
                self.boxes(BOX + 4, OPAQUE),
                unaligned("box address", BOX + 4, 8),
            ),
            (
                top,
                self.instances(INSTANCE + 8, OPAQUE),
                unaligned("instance address", INSTANCE + 8, 16),
            ),
        ]
    }
}

fn input_buffer(scene: &Scene, size: u64, usage: vk::BufferUsageFlags) -> Arc<Buffer> {
    let desc = BufferDesc {
        name: "extra inputs",
        size,
        usage,
        memory: MemoryUsage::Upload,
        lifetime: Lifetime::General,
        priority: None,
    };
    Buffer::new(&scene.allocator, &desc).unwrap()
}

/// What the four rays hit in a bottom level built from `geometry`.
fn trace(test: &TestDevice, scene: &Scene, geometry: Geometry<'_>) -> [u32; 4] {
    let (bottom, top) = scene.build_geometry(BUILD, geometry);
    let tracer = Tracer::new(test, scene, &top);
    scene.run(|recorder| {
        // SAFETY: the structures were built by the last submission, which
        // the host waited for.
        unsafe { tracer.trace(recorder, &scene.hits) };
    });
    let hits = scene.hits();
    drop((tracer, top, bottom));
    hits
}

#[test]
#[ignore = "needs a Vulkan device"]
fn indices_and_transforms_decide_what_rays_hit() {
    let Some(test) = ray_device("indices_and_transforms_decide_what_rays_hit") else {
        return;
    };
    let scene = Scene::new(&test);
    let extras = Extras::new(&scene);
    let triangles = scene.triangles();
    let (short, long) = (vk::IndexType::UINT16, vk::IndexType::UINT32);
    let cases = [
        (extras.indices(INDICES_16, short), None, HITS),
        (extras.indices(INDICES_32, long), Some(IDENTITY), HITS),
        (extras.indices(ONE_CORNER_16, short), None, MISSES),
        (None, Some(MOVED_AWAY), MISSES),
    ];
    let mut results = Vec::new();
    for (indices, transform, _) in cases {
        let geometry = Geometry::Triangles(Triangles {
            indices,
            transform: transform.map(|offset| extras.at(offset)),
            ..triangles
        });
        results.push(trace(&test, &scene, geometry));
    }
    let expected: Vec<[u32; 4]> = cases.iter().map(|case| case.2).collect();
    assert_eq!(results, expected);
    drop((extras, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn builds_a_bottom_level_of_boxes() {
    let Some(test) = ray_device("builds_a_bottom_level_of_boxes") else {
        return;
    };
    let scene = Scene::new(&test);
    let extras = Extras::new(&scene);
    let geometry = extras.boxes(BOX, OPAQUE);
    let sizes = build_sizes(&test.device, Level::Bottom, BUILD, &[geometry]).unwrap();
    assert!(sizes.structure > 0 && sizes.build_scratch > 0);
    // The rays cross the box, but the shader counts triangles only.
    assert_eq!(trace(&test, &scene, geometry), MISSES);
    drop((extras, scene));
    test.finish();
}

/// One geometry of each kind that reads `slice`, with the level it suits.
fn readers_of<'a>(
    triangles: Triangles<'a>,
    slice: BufferSlice<'a>,
) -> [(&'static str, Level, Geometry<'a>); 5] {
    let index_type = vk::IndexType::UINT16;
    let (count, flags) = (1, OPAQUE);
    let bottom = |name, triangles| (name, Level::Bottom, Geometry::Triangles(triangles));
    [
        bottom(
            "vertices",
            Triangles {
                vertices: slice,
                ..triangles
            },
        ),
        bottom(
            "indices",
            Triangles {
                indices: Some(Indices { slice, index_type }),
                ..triangles
            },
        ),
        bottom(
            "a transform",
            Triangles {
                transform: Some(slice),
                ..triangles
            },
        ),
        (
            "boxes",
            Level::Bottom,
            Geometry::Aabbs {
                boxes: slice,
                stride: 24,
                count,
                flags,
            },
        ),
        (
            "instances",
            Level::Top,
            Geometry::Instances {
                instances: slice,
                count,
                flags,
            },
        ),
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_inputs_made_for_builds_and_addresses() {
    let Some(test) = ray_device("sizes_need_inputs_made_for_builds_and_addresses") else {
        return;
    };
    let scene = Scene::new(&test);
    let triangles = scene.triangles();
    let mut differences = Mismatches::default();
    // The scratch buffer has an address, but isn't a build input.
    let no_input = BufferSlice::whole(&scene.scratch);
    for (name, level, geometry) in readers_of(triangles, no_input) {
        let sizes = build_sizes(&test.device, level, BUILD, &[geometry]);
        let usage = "build inputs need ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY usage";
        differences.refused(name, sizes, AccelError::Invalid(usage));
    }
    let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
    let addressless = input_buffer(&scene, 64, usage);
    for (name, level, geometry) in readers_of(triangles, BufferSlice::whole(&addressless)) {
        let sizes = build_sizes(&test.device, level, BUILD, &[geometry]);
        let name = format!("{name} without an address");
        let expected = MemoryError::MissingUsage("SHADER_DEVICE_ADDRESS");
        differences.refused(&name, sizes, expected);
    }
    differences.assert_none();
    drop((addressless, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_addresses_aligned_to_what_they_hold() {
    let Some(test) = ray_device("sizes_need_addresses_aligned_to_what_they_hold") else {
        return;
    };
    let scene = Scene::new(&test);
    let extras = Extras::new(&scene);
    let triangles = scene.triangles();
    let mut differences = Mismatches::default();
    for (level, geometry, expected) in extras.misaligned(triangles) {
        let sizes = build_sizes(&test.device, level, BUILD, &[geometry]);
        differences.refused(&format!("{expected:?}"), sizes, expected);
    }
    let sizes = |offset, index_type| {
        let geometry = extras.indexed(triangles, offset, index_type);
        build_sizes(&test.device, Level::Bottom, BUILD, &[geometry])
    };
    // Two bytes past a multiple of four suit indices of two bytes.
    let even = sizes(INDICES_32 + 2, vk::IndexType::UINT16);
    differences.accepted("16-bit indices at an even address", even);
    differences.refused(
        "8-bit indices",
        sizes(INDICES_32, vk::IndexType::UINT8_EXT),
        AccelError::Invalid("triangles index with none, 16 or 32 bits"),
    );
    differences.assert_none();
    drop((extras, scene));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sizes_need_defined_flags_of_boxes_and_instances() {
    let Some(test) = ray_device("sizes_need_defined_flags_of_boxes_and_instances") else {
        return;
    };
    let scene = Scene::new(&test);
    let extras = Extras::new(&scene);
    let cases = [
        (Level::Bottom, extras.boxes(BOX, UNDEFINED_FLAGS)),
        (Level::Top, extras.instances(INSTANCE, UNDEFINED_FLAGS)),
    ];
    let mut differences = Mismatches::default();
    for (level, geometry) in cases {
        differences.refused(
            &format!("{level:?}"),
            build_sizes(&test.device, level, BUILD, &[geometry]),
            AccelError::Invalid("geometry flags are ones known here"),
        );
    }
    differences.assert_none();
    drop((extras, scene));
    test.finish();
}
