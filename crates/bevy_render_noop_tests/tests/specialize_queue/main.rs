//! Checks that Bevy specializes and queues an entity anew whenever something
//! changes that its pipeline or its bin depends on.
//!
//! Bevy decides in six places which entities need a new pipeline and which
//! bin each is drawn from: for the main pass, the prepass, shadows, 2D meshes,
//! and the wireframes of 3D and of 2D meshes. The six are largely copies of
//! each other, and each keeps what it decided from frame to frame. So one
//! scenario runs against each. What differs between them is in `kinds.rs`.
//!
//! One frame after each step the entity must be where an entity is that was
//! spawned in the same state just now, for which nothing is kept from earlier
//! frames. Or it must be nowhere, if the step took it away. It must stay
//! there, and frames in which nothing changes must leave nothing marked for
//! more work. Once it is drawn, no queue may hold it to try it again.
//!
//! What a pipeline is made of isn't looked at. A pipeline that doesn't fit its
//! pass any more, as after a change of the sample count, fails the frame.

mod kinds;

use bevy_camera::{visibility::Visibility, Camera};
use bevy_core_pipeline::{prepass, tonemapping::Tonemapping};
use bevy_ecs::{entity::Entity, world::EntityWorldMut};
use bevy_render::{
    camera::{DirtySpecializations, DirtyWireframeSpecializations},
    render_asset::RenderAssetBytesPerFrame,
    view::Msaa,
};
use bevy_render_noop_tests::{RenderFailure, RenderTestApp};

use kinds::{Kind, Part, Place, LATE};
use Edit::{CameraOn, Despawn, Load, Remove, Rewrite, Set, Show, Uploads, View};
use Expect::{Drawn, Gone};
use ViewChange::{Hdr, Multisampling, NoTonemapping, NormalPrepass};
use Visibility::{Hidden, Visible};

/// The parts of an entity, as numbers of [`Kind::parts`].
const MESH: usize = 0;
const MATERIAL: usize = 1;

/// Something about a camera that pipelines can depend on.
///
/// A camera that draws to an image tonemaps in a pass of its own, and so
/// draws to an HDR texture anyway. So the scenario switches tonemapping off
/// first, which changes the texture's format, and HDR changes it back.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ViewChange {
    NormalPrepass,
    NoTonemapping,
    Hdr,
    Multisampling,
}

/// Switches the feature on. Multisampling is switched off again if it is on.
fn change_view(camera: &mut EntityWorldMut, change: ViewChange) {
    let is_multisampled = camera.get::<Msaa>() != Some(&Msaa::Off);
    match change {
        NormalPrepass => camera.insert(prepass::NormalPrepass),
        NoTonemapping => camera.insert(Tonemapping::None),
        Hdr => camera.insert(bevy_camera::Hdr),
        Multisampling if is_multisampled => camera.insert(Msaa::Off),
        Multisampling => camera.insert(Msaa::Sample4),
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    /// The entity gets the asset of a number as its mesh or its material.
    Set(usize, usize),
    /// The late mesh is added to its handle, or the late material's texture.
    Load(usize),
    /// The entity's mesh or material becomes a copy of the other one of the
    /// first two, under the handle that the entity has.
    Rewrite(usize),
    /// The entity loses the components of its mesh, or of its material.
    Remove(usize),
    Show(Visibility),
    Despawn,
    View(ViewChange),
    CameraOn(bool),
    /// Whether Bevy may send meshes and textures to the GPU.
    Uploads(bool),
}

#[derive(PartialEq)]
enum Expect {
    /// It is where an entity is that was spawned like it just now.
    Drawn,
    /// It is nowhere.
    Gone,
}

/// Edits that happen in one frame, and what should come of them.
type Step = (&'static str, &'static [Edit], Expect);

#[rustfmt::skip]
const SCENARIO: &[Step] = &[
    ("its mesh isn't loaded", &[Uploads(false), Set(MESH, LATE), Set(MATERIAL, 0)], Gone),
    ("its mesh is loaded, but not on the GPU", &[Load(MESH)], Gone),
    ("its mesh reaches the GPU", &[Uploads(true)], Drawn),
    ("gets another mesh", &[Set(MESH, 1)], Drawn),
    ("gets another material", &[Set(MATERIAL, 1)], Drawn),
    ("gets a material whose texture isn't loaded", &[Set(MATERIAL, LATE)], Gone),
    ("the texture is loaded", &[Load(MATERIAL)], Drawn),
    ("loses and regains its mesh", &[Remove(MESH), Set(MESH, 0), Set(MATERIAL, 0)], Drawn),
    ("is hidden", &[Show(Hidden)], Gone),
    ("changes while hidden", &[Set(MESH, 1), Set(MATERIAL, 1)], Gone),
    ("is shown again", &[Show(Visible)], Drawn),
    ("a prepass is switched on", &[View(NormalPrepass)], Drawn),
    ("tonemapping is switched off", &[View(NoTonemapping)], Drawn),
    ("HDR is switched on", &[View(Hdr)], Drawn),
    ("multisampling is switched on", &[View(Multisampling)], Drawn),
    ("the camera is switched off", &[CameraOn(false)], Gone),
    ("changes while the camera is off", &[Set(MESH, 0), Set(MATERIAL, 0)], Gone),
    ("the camera is switched on again", &[CameraOn(true)], Drawn),
    ("loses its material", &[Remove(MATERIAL)], Gone),
    ("gets a material again", &[Set(MATERIAL, 1)], Drawn),
    ("loses its mesh", &[Remove(MESH)], Gone),
    ("gets a mesh again", &[Set(MESH, 1)], Drawn),
    ("its material changes in place", &[Rewrite(MATERIAL)], Drawn),
    ("its mesh changes in place", &[Rewrite(MESH)], Drawn),
    ("is hidden again", &[Show(Hidden)], Gone),
    ("multisampling is switched off while it is hidden", &[View(Multisampling)], Gone),
    ("is shown once more", &[Show(Visible)], Drawn),
    ("is despawned", &[Despawn], Gone),
];

/// One kind's run of the scenario.
struct Run {
    app: RenderTestApp,
    kind: &'static Kind,
    parts: [Part; 2],
    cameras: Vec<Entity>,
    /// The entity that the scenario is about.
    entity: Entity,
    /// The numbers of the mesh and of the material that the entity got last.
    has: [usize; 2],
    /// A line for each expectation that the renderer didn't meet so far.
    complaints: Vec<String>,
}

impl Run {
    fn new(kind: &'static Kind) -> Self {
        let mut app = RenderTestApp::new();
        let cameras = (0..kind.cameras).map(|_| (kind.views)(&mut app)).collect();
        let parts = (kind.parts)(app.main_world_mut());
        let entity = app.main_world_mut().spawn_empty().id();
        // The cameras' targets and the meshes reach the GPU before the
        // scenario holds uploads back.
        app.settle();
        Self {
            app,
            kind,
            parts,
            cameras,
            entity,
            has: [0; 2],
            complaints: Vec::new(),
        }
    }

    /// Whether the kind has what the edit is about.
    fn can(&self, edit: Edit) -> bool {
        match edit {
            Set(part, LATE) | Load(part) => self.parts[part].has_late,
            _ => true,
        }
    }

    fn apply(&mut self, edit: Edit) {
        let entity = self.entity;
        let world = self.app.main_world_mut();
        let max_bytes = |allowed| if allowed { None } else { Some(0) };
        match edit {
            Set(part, number) => {
                self.has[part] = number;
                (self.parts[part].set)(&mut world.entity_mut(entity), number);
            }
            Load(part) => (self.parts[part].load)(world),
            Rewrite(part) => (self.parts[part].rewrite)(world, self.has[part]),
            Remove(part) => (self.parts[part].remove)(&mut world.entity_mut(entity)),
            Show(visibility) => _ = world.entity_mut(entity).insert(visibility),
            Despawn => _ = world.despawn(entity),
            View(change) => {
                let cameras = self.cameras.iter();
                cameras.for_each(|&camera| change_view(&mut world.entity_mut(camera), change));
            }
            CameraOn(is_active) => {
                for &camera in &self.cameras {
                    let camera = world.get_mut::<Camera>(camera);
                    camera.expect("the camera stays").is_active = is_active;
                }
            }
            Uploads(allowed) => world.insert_resource(RenderAssetBytesPerFrame {
                max_bytes: max_bytes(allowed),
            }),
        }
    }

    /// Runs one frame, or frames until nothing is left to prepare.
    ///
    /// # Panics
    ///
    /// If a frame fails. The message begins with the complaints so far.
    fn run(&mut self, step: &str, frames: fn(&mut RenderTestApp) -> Result<(), RenderFailure>) {
        let (kind, earlier) = (self.kind.name, self.complaints.join("\n"));
        let rendered = frames(&mut self.app);
        rendered.unwrap_or_else(|failure| panic!("\n{earlier}\n{kind}, {step}: {failure}"));
    }

    fn places(&self, entity: Entity) -> Vec<Place> {
        let mut places = Vec::new();
        for read in self.kind.phases {
            read(self.app.render_world(), entity.into(), &mut places);
        }
        places.sort();
        places
    }

    /// A line if the last frame, which changed nothing, left entities or
    /// views marked for another specialization.
    fn leftover_work(&self) -> Option<String> {
        let world = self.app.render_world();
        let meshes = world.resource::<DirtySpecializations>();
        let wireframes = &world.resource::<DirtyWireframeSpecializations>().0;
        let marked = [meshes, wireframes].map(|dirty| {
            dirty.changed_renderables.len() + dirty.removed_renderables.len() + dirty.views.len()
        });
        (marked != [0, 0]).then(|| {
            format!("frames without a change leave {marked:?} marked, of meshes and of wireframes")
        })
    }

    /// Spawns an entity with the mesh and the material that the scenario's
    /// entity has, and returns a line if the two aren't in the same place
    /// one frame later. The frames of the next step take the entity away.
    fn compare_with_a_fresh_entity(&mut self, step: &str, found: &[Place]) -> Option<String> {
        let mut fresh = self.app.main_world_mut().spawn_empty();
        for (part, number) in self.parts.iter().zip(self.has) {
            (part.set)(&mut fresh, number);
        }
        let fresh = fresh.id();
        self.run(step, RenderTestApp::try_frame);
        let expected = self.places(fresh);
        self.app.main_world_mut().despawn(fresh);

        if expected.len() != self.cameras.len() {
            let cameras = self.cameras.len();
            let fresh = format!("an entity like it has {expected:?} when spawned");
            return Some(fresh + &format!(", not a place for each of {cameras} cameras"));
        }
        (found != expected).then(|| {
            format!("it is in {found:?}, and an entity that is spawned like it in {expected:?}")
        })
    }

    /// A line if a change of the camera moved the entity though the kind's
    /// pipelines don't depend on it, or didn't though they do.
    fn view_complaint(&self, edit: Edit, before: &[Place], found: &[Place]) -> Option<String> {
        let View(change) = edit else {
            return None;
        };
        let depends = self.kind.replaced_by.contains(&change);
        let verb = if depends { "depend" } else { "don't depend" };
        ((before != found) != depends).then(|| {
            format!("its pipelines {verb} on {change:?}, and it went from {before:?} to {found:?}")
        })
    }

    /// Applies the edits of a step and notes a line for each expectation
    /// that the renderer doesn't meet. A step is left out if the kind lacks
    /// something that it is about.
    fn step(&mut self, (name, edits, expect): &Step) {
        if !edits.iter().all(|&edit| self.can(edit)) {
            return;
        }
        let before = self.places(self.entity);
        for &edit in *edits {
            self.apply(edit);
        }
        self.run(name, RenderTestApp::try_frame);
        let first = self.places(self.entity);
        self.run(name, RenderTestApp::try_settle);
        let found = self.places(self.entity);

        let mut complaints: Vec<String> = self.leftover_work().into_iter().collect();
        if first != found {
            let late = format!("it is in {first:?} after one frame, and in {found:?} later");
            complaints.push(late);
        }
        if *expect == Gone && !found.is_empty() {
            complaints.push(format!("it should be gone, and is in {found:?}"));
        }
        if *expect == Drawn {
            let pending = (self.kind.pending)(self.app.render_world());
            let waits = format!("it is drawn, and {pending} entities are still tried again");
            complaints.extend((pending != 0).then_some(waits));
            complaints.extend(self.compare_with_a_fresh_entity(name, &found));
            let views = edits.iter();
            complaints.extend(views.filter_map(|&edit| self.view_complaint(edit, &before, &found)));
        }
        let kind = self.kind.name;
        let in_step = |complaint| format!("{kind}, {name}: {complaint}");
        self.complaints.extend(complaints.into_iter().map(in_step));
    }
}

fn assert_follows_its_entities(kind: &'static Kind) {
    let mut run = Run::new(kind);

    for step in SCENARIO {
        run.step(step);
    }

    let complaints = run.complaints.join("\n");
    assert!(complaints.is_empty(), "\n{complaints}\n");
}

#[test]
fn the_main_pass_follows_its_entities() {
    assert_follows_its_entities(&kinds::MAIN_PASS);
}

#[test]
fn the_prepass_follows_its_entities() {
    assert_follows_its_entities(&kinds::PREPASS);
}

#[test]
fn shadows_follow_their_entities() {
    assert_follows_its_entities(&kinds::SHADOWS);
}

#[test]
fn wireframes_of_3d_meshes_follow_their_entities() {
    assert_follows_its_entities(&kinds::WIREFRAMES_3D);
}

#[test]
fn wireframes_of_2d_meshes_follow_their_entities() {
    assert_follows_its_entities(&kinds::WIREFRAMES_2D);
}

#[test]
fn the_2d_pass_follows_its_entities() {
    assert_follows_its_entities(&kinds::MESHES_2D);
}

#[test]
fn the_main_pass_follows_its_entities_for_two_cameras() {
    assert_follows_its_entities(&kinds::MAIN_PASS_OF_TWO_CAMERAS);
}

#[test]
fn the_2d_pass_follows_its_entities_for_two_cameras() {
    assert_follows_its_entities(&kinds::MESHES_2D_OF_TWO_CAMERAS);
}

/// How many meshes the opaque 2D pass drew in the last frame.
fn opaque_2d_instances(app: &RenderTestApp) -> usize {
    let passes = app.passes().iter();
    let opaque = passes.filter(|pass| pass.label == "main_opaque_pass_2d");
    opaque.map(|pass| pass.instances).sum()
}

/// Two meshes that Bevy draws as one batch. The draw of a batch looks up the
/// material of one of its meshes, so either of the two is made to wait.
#[test]
fn a_2d_mesh_is_drawn_while_another_of_its_batch_waits_for_its_material() {
    for waiting in [0, 1] {
        let mut app = RenderTestApp::new();
        (kinds::MESHES_2D.views)(&mut app);
        let world = app.main_world_mut();
        let parts = (kinds::MESHES_2D.parts)(world);
        let meshes = [0, 1].map(|_| {
            let mut mesh = world.spawn_empty();
            parts.iter().for_each(|part| (part.set)(&mut mesh, 0));
            mesh.id()
        });
        app.settle();
        assert_eq!(opaque_2d_instances(&app), 2, "both are ready");

        let mut late = app.main_world_mut().entity_mut(meshes[waiting]);
        (parts[MATERIAL].set)(&mut late, LATE);
        app.settle();
        assert_eq!(opaque_2d_instances(&app), 1, "mesh {waiting} waits");

        (parts[MATERIAL].load)(app.main_world_mut());
        app.settle();
        assert_eq!(opaque_2d_instances(&app), 2, "the texture is loaded");
    }
}
