//! The six pairs of systems that specialize and queue, as the scenario sees
//! them: what each draws for, what its entities are made of, where it puts
//! them, and which changes of a camera its pipelines depend on.

use core::{
    any::type_name,
    hash::{BuildHasher, Hash},
    ops::Deref,
};

use bevy_asset::{uuid_handle, Asset, Assets, Handle};
use bevy_camera::{Camera2d, Camera3d};
use bevy_color::Color;
use bevy_core_pipeline::{core_2d, core_3d, deferred, prepass};
use bevy_ecs::{
    bundle::Bundle,
    entity::Entity,
    resource::Resource,
    world::{EntityWorldMut, World},
};
use bevy_image::Image;
use bevy_light::{CascadeShadowConfigBuilder, DirectionalLight};
use bevy_material::AlphaMode;
use bevy_math::Vec3;
use bevy_mesh::{Mesh, Mesh2d, Mesh3d};
use bevy_pbr::{
    wireframe::{
        Mesh3dWireframe, PendingWireframeQueues, Wireframe, Wireframe3d, WireframeMaterial,
    },
    MeshMaterial3d, PendingMeshMaterialQueues, PendingPrepassMeshMaterialQueues,
    PendingShadowQueues, Shadow, StandardMaterial, Transmissive3d,
};
use bevy_platform::hash::FixedHasher;
use bevy_render::{
    camera::PendingQueues,
    render_phase::{
        BinnedPhaseItem, CachedRenderPipelinePhaseItem, PhaseItem, SortedPhaseItem,
        ViewBinnedRenderPhases, ViewSortedRenderPhases,
    },
    sync_world::MainEntity,
    view::{Msaa, NoIndirectDrawing},
};
use bevy_render_noop_tests::RenderTestApp;
use bevy_shape::{Circle, Cuboid, Rectangle, Sphere};
use bevy_sprite_render::{
    AlphaMode2d, ColorMaterial, Mesh2dWireframe, MeshMaterial2d, PendingMeshMaterial2dQueues,
    PendingWireframe2dQueues, Wireframe2d, Wireframe2dMaterial, Wireframe2dPhaseItem,
};
use bevy_transform::components::Transform;

use crate::ViewChange::{self, Hdr, Multisampling, NoTonemapping, NormalPrepass};

/// The number of the asset that isn't ready when an entity gets it.
pub const LATE: usize = 2;

/// One pair of systems that specialize and queue.
pub struct Kind {
    pub name: &'static str,
    /// Spawns a camera that the kind draws for, with what else the kind
    /// needs, and returns the camera.
    pub views: fn(&mut RenderTestApp) -> Entity,
    /// How many such cameras there are. Each draws to a target of its own,
    /// and every change of a camera is made to all of them.
    pub cameras: usize,
    /// Adds the assets that an entity can be given: its meshes, then its materials.
    pub parts: fn(&mut World) -> [Part; 2],
    /// The phases that the kind's queue system fills.
    pub phases: &'static [Reader],
    /// The changes of a camera that the kind's pipelines depend on.
    pub replaced_by: &'static [ViewChange],
    /// Counts the entities that the kind's systems couldn't specialize or
    /// queue in the last frame, and will try again in the next.
    pub pending: fn(&World) -> usize,
}

fn pending<Q>(world: &World) -> usize
where
    Q: Resource + Deref<Target = PendingQueues>,
{
    let views = world.resource::<Q>().values();
    views.map(|view| view.current_frame.len()).sum()
}

pub const MAIN_PASS: Kind = Kind {
    name: "main pass",
    views: |app| camera_3d(app, ()),
    cameras: 1,
    parts: |world| {
        [
            meshes_3d(world),
            standard_materials(world, AlphaMode::Blend),
        ]
    },
    phases: &[
        binned::<core_3d::Opaque3d>,
        binned::<core_3d::AlphaMask3d>,
        sorted::<Transmissive3d>,
        sorted::<core_3d::Transparent3d>,
    ],
    replaced_by: &[NormalPrepass, NoTonemapping, Hdr, Multisampling],
    pending: pending::<PendingMeshMaterialQueues>,
};

/// A blended material has no prepass, so the second material is a cut-out.
pub const PREPASS: Kind = Kind {
    name: "prepass",
    views: |app| camera_3d(app, prepass::DepthPrepass),
    parts: |world| {
        [
            meshes_3d(world),
            standard_materials(world, AlphaMode::Mask(0.5)),
        ]
    },
    phases: &[
        binned::<prepass::Opaque3dPrepass>,
        binned::<prepass::AlphaMask3dPrepass>,
        binned::<deferred::Opaque3dDeferred>,
        binned::<deferred::AlphaMask3dDeferred>,
    ],
    replaced_by: &[NormalPrepass, Multisampling],
    pending: pending::<PendingPrepassMeshMaterialQueues>,
    ..MAIN_PASS
};

/// The systems go through all views of a frame, so a second camera has to
/// get all that the first one gets.
pub const MAIN_PASS_OF_TWO_CAMERAS: Kind = Kind {
    name: "main pass of two cameras",
    cameras: 2,
    ..MAIN_PASS
};

/// The view is the light's, and no change of the camera reaches its pipelines.
pub const SHADOWS: Kind = Kind {
    name: "shadows",
    views: camera_and_sun,
    phases: &[binned::<Shadow>],
    replaced_by: &[],
    pending: pending::<PendingShadowQueues>,
    ..PREPASS
};

/// A wireframe's material holds its color and how its lines are drawn. Bevy
/// makes it from the entity's components, so none is ever late. The scenario
/// gives the entity the result, so that two entities can share one.
pub const WIREFRAMES_3D: Kind = Kind {
    name: "wireframes of 3D meshes",
    parts: |world| {
        let lines = |xray_mode| WireframeMaterial {
            xray_mode,
            ..Default::default()
        };
        let materials = add(world, [lines(false), lines(true)]);
        let wrap = |material| (Wireframe, Mesh3dWireframe(material));
        [meshes_3d(world), part(materials, wrap, |_| {})]
    },
    phases: &[binned::<Wireframe3d>],
    pending: pending::<PendingWireframeQueues>,
    ..MAIN_PASS
};

/// Bevy draws a 2D mesh, and so its wireframe, only if it has a material.
/// The mesh brings one here that never changes. A 3D wireframe needs none.
/// A 2D camera has no prepass.
pub const WIREFRAMES_2D: Kind = Kind {
    name: "wireframes of 2D meshes",
    views: camera_2d,
    cameras: 1,
    parts: |world| {
        let lines = |color| Wireframe2dMaterial { color };
        let materials = add(world, [lines(Color::WHITE), lines(Color::BLACK)]);
        let with_material = |mesh| (Mesh2d(mesh), MeshMaterial2d::<ColorMaterial>::default());
        let wrap = |material| (Wireframe2d, Mesh2dWireframe(material));
        [
            meshes(world, shapes_2d(), with_material),
            part(materials, wrap, |_| {}),
        ]
    },
    phases: &[binned::<Wireframe2dPhaseItem>],
    replaced_by: &[NoTonemapping, Hdr, Multisampling],
    pending: pending::<PendingWireframe2dQueues>,
};

pub const MESHES_2D: Kind = Kind {
    name: "2D meshes",
    parts: |world| [meshes(world, shapes_2d(), Mesh2d), color_materials(world)],
    phases: &[
        binned::<core_2d::Opaque2d>,
        binned::<core_2d::AlphaMask2d>,
        sorted::<core_2d::Transparent2d>,
    ],
    pending: pending::<PendingMeshMaterial2dQueues>,
    ..WIREFRAMES_2D
};

pub const MESHES_2D_OF_TWO_CAMERAS: Kind = Kind {
    name: "2D meshes of two cameras",
    cameras: 2,
    ..MESHES_2D
};

/// Only a camera that draws directly keeps its meshes in bins that can be
/// read. With indirect drawing they are in batch sets, which are private.
fn camera_3d(app: &mut RenderTestApp, more: impl Bundle) -> Entity {
    let target = app.render_target();
    let place = Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
    let camera = (
        Camera3d::default(),
        Msaa::Off,
        NoIndirectDrawing,
        target,
        place,
        more,
    );
    app.main_world_mut().spawn(camera).id()
}

/// A directional light draws its shadows as its camera draws, so directly
/// here. It has one cascade, so that an entity has one bin.
fn camera_and_sun(app: &mut RenderTestApp) -> Entity {
    let sun = DirectionalLight {
        shadow_maps_enabled: true,
        ..Default::default()
    };
    let cascades = CascadeShadowConfigBuilder {
        num_cascades: 1,
        ..Default::default()
    };
    let place = Transform::from_xyz(0.0, 5.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y);
    app.main_world_mut().spawn((sun, cascades.build(), place));
    camera_3d(app, ())
}

fn camera_2d(app: &mut RenderTestApp) -> Entity {
    let target = app.render_target();
    let camera = (Camera2d, Msaa::Off, target);
    app.main_world_mut().spawn(camera).id()
}

/// What an entity can be given for its mesh or for its material.
pub struct Part {
    /// Gives the entity the asset of that number.
    pub set: Box<dyn Fn(&mut EntityWorldMut, usize)>,
    /// Makes the asset of the number [`LATE`] ready.
    pub load: Box<dyn Fn(&mut World)>,
    /// Replaces the first or the second asset by a copy of the other one,
    /// under the same handle.
    pub rewrite: Box<dyn Fn(&mut World, usize)>,
    pub remove: fn(&mut EntityWorldMut),
    /// Whether there is an asset of the number [`LATE`].
    pub has_late: bool,
}

/// `wrap` makes the components that hold an asset.
fn part<A: Asset + Clone, B: Bundle>(
    handles: Vec<Handle<A>>,
    wrap: fn(Handle<A>) -> B,
    load: impl Fn(&mut World) + 'static,
) -> Part {
    let ids: Vec<_> = handles.iter().map(Handle::id).collect();
    Part {
        has_late: handles.len() > LATE,
        set: Box::new(move |entity, number| _ = entity.insert(wrap(handles[number].clone()))),
        load: Box::new(load),
        rewrite: Box::new(move |world, number| {
            let mut assets = world.resource_mut::<Assets<A>>();
            let other = assets.get(ids[1 - number]).cloned();
            let other = other.expect("the first two assets are never late");
            let rewritten = assets.insert(ids[number], other);
            rewritten.expect("the entity holds a handle of the asset");
        }),
        remove: |entity| _ = entity.remove::<B>(),
    }
}

fn add<A: Asset>(world: &mut World, assets: impl IntoIterator<Item = A>) -> Vec<Handle<A>> {
    let mut storage = world.resource_mut::<Assets<A>>();
    assets.into_iter().map(|asset| storage.add(asset)).collect()
}

/// The second mesh has a color for each vertex. That is another vertex layout,
/// so a pipeline that was made for the first doesn't fit. The late mesh is
/// added to its handle only when it is loaded.
fn meshes<B: Bundle>(world: &mut World, shapes: [Mesh; 2], wrap: fn(Handle<Mesh>) -> B) -> Part {
    let [first, second] = shapes;
    let late_mesh = first.clone();
    let colors = vec![[1.0_f32; 4]; second.count_vertices()];
    let second = second.with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    let mut handles = add(world, [first, second]);
    let late = world.resource::<Assets<Mesh>>().reserve_handle();
    handles.push(late.clone());
    part(handles, wrap, move |world| {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let loaded = meshes.insert(late.id(), late_mesh.clone());
        loaded.expect("the handle was reserved for this mesh");
    })
}

fn meshes_3d(world: &mut World) -> Part {
    let shapes = [Cuboid::default().into(), Sphere::default().into()];
    meshes(world, shapes, Mesh3d)
}

fn shapes_2d() -> [Mesh; 2] {
    [Rectangle::default().into(), Circle::default().into()]
}

/// The texture of each late material. Bevy can't prepare a material before
/// its textures are loaded.
const LATE_TEXTURE: Handle<Image> = uuid_handle!("0c1d2e3f-4a5b-4c6d-8e7f-a0b1c2d3e4f5");

fn load_late_texture(world: &mut World) {
    let mut images = world.resource_mut::<Assets<Image>>();
    let loaded = images.insert(&LATE_TEXTURE, Image::default());
    loaded.expect("an id that is made up of a UUID is always valid");
}

/// An opaque material, one with another alpha mode, and a late one.
fn standard_materials(world: &mut World, other: AlphaMode) -> Part {
    let material = |alpha_mode, base_color_texture| StandardMaterial {
        alpha_mode,
        base_color_texture,
        ..Default::default()
    };
    let materials = [
        material(AlphaMode::Opaque, None),
        material(other, None),
        material(AlphaMode::Opaque, Some(LATE_TEXTURE)),
    ];
    part(add(world, materials), MeshMaterial3d, load_late_texture)
}

/// An opaque material, a blended one, and a late one.
fn color_materials(world: &mut World) -> Part {
    let material = |alpha_mode, texture| ColorMaterial {
        alpha_mode,
        texture,
        ..Default::default()
    };
    let materials = [
        material(AlphaMode2d::Opaque, None),
        material(AlphaMode2d::Blend, None),
        material(AlphaMode2d::Opaque, Some(LATE_TEXTURE)),
    ];
    part(add(world, materials), MeshMaterial2d, load_late_texture)
}

/// Where an entity is drawn from, a bin or an item of a sorted phase: the
/// phase's name, and a hash of the view and of the bin's keys or the item's
/// pipeline and draw function.
///
/// Two entities have the same place if they are in the same phase of the same
/// view and Bevy can draw them together: with one pipeline, one draw function,
/// and in a bin also with one mesh and whatever else the phase asks for.
pub type Place = (&'static str, u64);

fn place<P>(key: impl Hash) -> Place {
    (type_name::<P>(), FixedHasher.hash_one(key))
}

/// Adds the places that an entity has in the phases of one type, over all views.
pub type Reader = fn(&World, MainEntity, &mut Vec<Place>);

fn binned<P: BinnedPhaseItem>(world: &World, entity: MainEntity, places: &mut Vec<Place>) {
    for (view, phase) in world.resource::<ViewBinnedRenderPhases<P>>().iter() {
        assert!(
            phase.multidrawable_meshes.is_empty(),
            "{} holds meshes for multi-draw, where an entity can't be found",
            type_name::<P>()
        );
        let batchable = phase.batchable_meshes.iter();
        let batchable = batchable.filter(|(_, bin)| bin.entities().contains_key(&entity));
        let unbatchable = phase.unbatchable_meshes.iter();
        let unbatchable = unbatchable.filter(|(_, bin)| bin.entities.contains_key(&entity));
        let keys = batchable.map(|(key, _)| key);
        let keys = keys.chain(unbatchable.map(|(key, _)| key));
        places.extend(keys.map(|key| place::<P>((view, key))));
    }
}

fn sorted<P>(world: &World, entity: MainEntity, places: &mut Vec<Place>)
where
    P: SortedPhaseItem + CachedRenderPipelinePhaseItem,
{
    for (view, phase) in world.resource::<ViewSortedRenderPhases<P>>().iter() {
        let items = phase.items.values();
        let items = items.filter(|item| PhaseItem::main_entity(*item) == entity);
        let key = |item: &P| (view, item.cached_pipeline(), item.draw_function());
        places.extend(items.map(|item| place::<P>(key(item))));
    }
}
