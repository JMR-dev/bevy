//! Scenes of many small meshes that differ only in how much the meshes share.

use crate::headless::{headless_app, update_until};
use bevy_app::App;
use bevy_asset::{Asset, Assets, Handle};
use bevy_camera::{Camera2d, Camera3d, RenderTarget};
use bevy_color::Color;
use bevy_core_pipeline::{
    core_2d::{Opaque2d, Transparent2d},
    core_3d::{Opaque3d, Transparent3d},
};
use bevy_ecs::{bundle::Bundle, world::World};
use bevy_image::Image;
use bevy_math::{Quat, Vec3};
use bevy_mesh::{Mesh, Mesh2d, Mesh3d};
use bevy_pbr::{MeshInputUniform, MeshMaterial3d, MeshUniform, StandardMaterial};
use bevy_render::{
    batching::gpu_preprocessing::BatchedInstanceBuffers,
    render_phase::{PhaseItem, ViewBinnedRenderPhases, ViewSortedRenderPhases},
    render_resource::TextureFormat,
    view::NoIndirectDrawing,
};
use bevy_shape::{Cuboid, Rectangle};
use bevy_sprite_render::{ColorMaterial, MeshMaterial2d};
use bevy_transform::components::Transform;
use chacha20::ChaCha8Rng;
use core::any::TypeId;
use rand::{RngExt, SeedableRng};

/// The width, height and depth of the box that holds the meshes.
const FIELD: f32 = 100.0;

const OPAQUE: f32 = 1.0;
const TRANSLUCENT: f32 = 0.5;

/// What the meshes of a scene have in common. The less it is, the more batches there are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sharing {
    /// One mesh and one material: a single batch.
    Everything,
    /// A mesh each, but one material: many batches in a single multi-draw.
    Material,
    /// One mesh, but a material for only ten entities: many multi-draws of a single batch.
    ///
    /// With 10,000 materials instead of 1,000, the time differed by 20% from one run to the next.
    Mesh,
}

impl Sharing {
    pub const ALL: [Sharing; 3] = [Sharing::Everything, Sharing::Material, Sharing::Mesh];

    pub fn name(self) -> &'static str {
        match self {
            Sharing::Everything => "share_everything",
            Sharing::Material => "share_material",
            Sharing::Mesh => "share_mesh",
        }
    }

    pub fn mesh_count(self, entities: usize) -> usize {
        match self {
            Sharing::Material => entities,
            Sharing::Everything | Sharing::Mesh => 1,
        }
    }

    pub fn material_count(self, entities: usize) -> usize {
        match self {
            Sharing::Mesh => entities.div_ceil(10),
            Sharing::Everything | Sharing::Material => 1,
        }
    }

    /// The number of batches that can't be avoided. Each holds one mesh with one material.
    pub fn batch_count(self, entities: usize) -> usize {
        self.mesh_count(entities).max(self.material_count(entities))
    }
}

/// Whether the GPU chooses what to draw, as on most desktop GPUs, or the CPU does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drawing {
    Indirect,
    Direct,
}

/// Reduces a scene to a few meshes when the benchmarks run only once, as tests.
pub fn entity_count(measured: usize) -> usize {
    let is_measuring = std::env::args().any(|argument| argument == "--bench");
    if is_measuring {
        measured
    } else {
        measured.min(50)
    }
}

/// A 3D scene whose meshes are in the `Opaque3d` phase, drawn at least once.
pub fn opaque_3d(entities: usize, sharing: Sharing, drawing: Drawing) -> App {
    let mut app = scene_3d(entities, sharing, OPAQUE, drawing);
    update_until(&mut app, |world| {
        instance_count_3d::<Opaque3d>(world) == entities
    });
    app
}

/// A 3D scene whose meshes are in the `Transparent3d` phase, drawn at least once.
pub fn transparent_3d(entities: usize, sharing: Sharing) -> App {
    let mut app = scene_3d(entities, sharing, TRANSLUCENT, Drawing::Indirect);
    update_until(&mut app, |world| {
        instance_count_3d::<Transparent3d>(world) == entities
    });
    app
}

/// A 2D scene whose meshes are in the `Opaque2d` phase, drawn at least once.
pub fn opaque_2d(entities: usize, sharing: Sharing) -> App {
    let mut app = scene_2d(entities, sharing, OPAQUE);
    update_until(&mut app, |world| opaque_2d_count(world) == entities);
    app
}

/// A 2D scene whose meshes are in the `Transparent2d` phase, drawn at least once.
pub fn transparent_2d(entities: usize, sharing: Sharing) -> App {
    let mut app = scene_2d(entities, sharing, TRANSLUCENT);
    update_until(&mut app, |world| transparent_2d_count(world) == entities);
    app
}

/// How many mesh instances the last batching of a 3D phase made room for, over all views.
pub fn instance_count_3d<I: PhaseItem>(render_world: &World) -> usize {
    render_world
        .resource::<BatchedInstanceBuffers<MeshUniform, MeshInputUniform>>()
        .phase_instance_buffers
        .get(&TypeId::of::<I>())
        .map_or(0, |buffers| buffers.data_buffer.len())
}

pub fn opaque_2d_count(render_world: &World) -> usize {
    render_world
        .resource::<ViewBinnedRenderPhases<Opaque2d>>()
        .values()
        .flat_map(|phase| phase.batchable_meshes.values())
        .map(|bin| bin.entities().len())
        .sum()
}

pub fn transparent_2d_count(render_world: &World) -> usize {
    render_world
        .resource::<ViewSortedRenderPhases<Transparent2d>>()
        .values()
        .map(|phase| phase.items.len())
        .sum()
}

fn scene_3d(entities: usize, sharing: Sharing, alpha: f32, drawing: Drawing) -> App {
    let mut app = headless_app();
    let world = app.world_mut();
    let meshes = add_assets(world, sharing.mesh_count(entities), |index| {
        Mesh::from(Cuboid::from_length(1.0 + index as f32 * 1e-4))
    });
    let materials = add_assets(world, sharing.material_count(entities), |index| {
        StandardMaterial::from(color(index, alpha))
    });
    spawn_meshes(world, entities, |index, transform| {
        (
            Mesh3d(meshes[index % meshes.len()].clone()),
            MeshMaterial3d(materials[index % materials.len()].clone()),
            transform,
        )
    });

    let target = render_target(world);
    let transform = Transform::from_xyz(0.0, 0.0, 2.0 * FIELD).looking_at(Vec3::ZERO, Vec3::Y);
    let mut camera = world.spawn((Camera3d::default(), target, transform));
    if drawing == Drawing::Direct {
        camera.insert(NoIndirectDrawing);
    }
    app
}

fn scene_2d(entities: usize, sharing: Sharing, alpha: f32) -> App {
    let mut app = headless_app();
    let world = app.world_mut();
    let meshes = add_assets(world, sharing.mesh_count(entities), |index| {
        Mesh::from(Rectangle::from_length(1.0 + index as f32 * 1e-4))
    });
    let materials = add_assets(world, sharing.material_count(entities), |index| {
        ColorMaterial::from(color(index, alpha))
    });
    spawn_meshes(world, entities, |index, transform| {
        (
            Mesh2d(meshes[index % meshes.len()].clone()),
            MeshMaterial2d(materials[index % materials.len()].clone()),
            transform,
        )
    });
    let target = render_target(world);
    world.spawn((Camera2d, target));
    app
}

fn add_assets<A: Asset>(
    world: &mut World,
    count: usize,
    create: impl FnMut(usize) -> A,
) -> Vec<Handle<A>> {
    let mut assets = world.resource_mut::<Assets<A>>();
    (0..count)
        .map(create)
        .map(|asset| assets.add(asset))
        .collect()
}

/// Spawns meshes at random places that the camera sees. They are the same in each run.
fn spawn_meshes<B: Bundle>(
    world: &mut World,
    count: usize,
    bundle: impl Fn(usize, Transform) -> B,
) {
    let mut random = ChaCha8Rng::seed_from_u64(42);
    for index in 0..count {
        let place = (random.random::<Vec3>() - 0.5) * FIELD;
        let rotation = Quat::from_rotation_z(random.random());
        let transform = Transform::from_translation(place).with_rotation(rotation);
        world.spawn(bundle(index, transform));
    }
}

fn render_target(world: &mut World) -> RenderTarget {
    let image = Image::new_target_texture(512, 512, TextureFormat::Rgba8UnormSrgb, None);
    RenderTarget::Image(world.resource_mut::<Assets<Image>>().add(image).into())
}

/// Materials are blended with what is behind them if their color is translucent.
fn color(index: usize, alpha: f32) -> Color {
    Color::srgba(0.5, 0.5, (index % 256) as f32 / 255.0, alpha)
}
