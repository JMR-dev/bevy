//! A headless app with the UI plugin, whose nodes are built from a tree or edited like one.

use bevy_app::{App, TaskPoolPlugin};
use bevy_asset::{AssetPlugin, Assets, Handle};
use bevy_camera::{Camera, Camera2d, ComputedCameraValues, RenderTargetInfo};
use bevy_ecs::prelude::*;
use bevy_image::{Image, ImagePlugin, TextureAtlasPlugin};
use bevy_text::{FontSize, RemSize, TextFont, TextPlugin};
use bevy_time::TimePlugin;
use bevy_ui::{
    prelude::*, CalculatedClip, ComputedNode, ContentSize, FixedNode, GhostNode, IgnoreScroll,
    IsDefaultUiCamera, LayoutConfig, OverrideClip, UiGlobalTransform, UiPlugin, UiScale,
    UiTargetCamera,
};

use super::tree::{styled, Content, Edit, Id, PartChange, Parts, Target, Tree, IMAGE_SIZES};

/// What layout made of one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub node: ComputedNode,
    pub transform: UiGlobalTransform,
    pub clip: Option<CalculatedClip>,
}

pub struct UiWorld {
    app: App,
    cameras: [Entity; 2],
    images: Vec<Handle<Image>>,
    /// By id, like the nodes of the tree.
    entities: Vec<Option<Entity>>,
}

/// The plugins that the UI needs to lay out text and images, without a window or a renderer.
fn headless_ui_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        AssetPlugin::default(),
        ImagePlugin::default(),
        TextureAtlasPlugin,
        TextPlugin,
        UiPlugin,
    ));
    // In a build of the whole workspace the UI comes with picking, which reads input.
    #[cfg(feature = "bevy_picking")]
    app.add_plugins((
        bevy_input::InputPlugin,
        bevy_window::WindowPlugin {
            primary_window: None,
            exit_condition: bevy_window::ExitCondition::DontExit,
            ..Default::default()
        },
        bevy_picking::DefaultPickingPlugins,
    ));
    app
}

/// The renderer isn't here to tell a camera about its target, so the camera is told directly.
fn computed_for(target: Target) -> ComputedCameraValues {
    ComputedCameraValues {
        target_info: Some(RenderTargetInfo {
            physical_size: target.size,
            scale_factor: target.scale_factor,
        }),
        ..Default::default()
    }
}

fn spawn_camera(world: &mut World, target: Target) -> Entity {
    let camera = Camera {
        computed: computed_for(target),
        ..Default::default()
    };
    world.spawn((Camera2d, camera)).id()
}

/// Images of the sizes that content can name, with no pixels, which layout doesn't look at.
fn add_images(world: &mut World) -> Vec<Handle<Image>> {
    let mut assets = world.resource_mut::<Assets<Image>>();
    IMAGE_SIZES
        .iter()
        .map(|size| {
            let mut image = Image::default_uninit();
            image.texture_descriptor.size.width = size.x;
            image.texture_descriptor.size.height = size.y;
            assets.add(image)
        })
        .collect()
}

fn outline_of((width, offset): (Val, Val)) -> Outline {
    Outline {
        width,
        offset,
        ..Default::default()
    }
}

fn font_of(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

fn set_marker<C: Component + Default>(entity: &mut EntityWorldMut, on: bool) {
    set_component(entity, on.then(C::default));
}

fn set_component<C: Component>(entity: &mut EntityWorldMut, component: Option<C>) {
    match component {
        Some(component) => entity.insert(component),
        None => entity.remove::<C>(),
    };
}

impl UiWorld {
    /// A new app without nodes, set up as the tree says.
    pub fn new(tree: &Tree) -> Self {
        let mut app = headless_ui_app();
        let world = app.world_mut();
        let cameras = tree.targets.map(|target| spawn_camera(world, target));
        world.entity_mut(cameras[0]).insert(IsDefaultUiCamera);
        let images = add_images(world);
        let mut ui_world = Self {
            app,
            cameras,
            images,
            entities: Vec::new(),
        };
        ui_world.set_globals(tree);
        ui_world
    }

    pub fn update(&mut self) {
        self.app.update();
    }

    fn set_globals(&mut self, tree: &Tree) {
        for (camera, target) in tree.targets.iter().enumerate() {
            self.set_target(camera, *target);
        }
        self.app.world_mut().resource_mut::<UiScale>().0 = tree.ui_scale;
        self.app.world_mut().resource_mut::<RemSize>().0 = tree.rem_size;
    }

    fn set_target(&mut self, camera: usize, target: Target) {
        let mut camera = self.app.world_mut().entity_mut(self.cameras[camera]);
        if let Some(mut camera) = camera.get_mut::<Camera>() {
            camera.computed = computed_for(target);
        }
    }

    fn entity(&self, id: Id) -> Entity {
        self.entities
            .get(id)
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("node {id} has no entity"))
    }

    /// For what no edit does: a test can change a node's entity as it likes.
    pub fn entity_mut(&mut self, id: Id) -> EntityWorldMut<'_> {
        let entity = self.entity(id);
        self.app.world_mut().entity_mut(entity)
    }

    fn remember(&mut self, id: Id, entity: Entity) {
        if self.entities.len() <= id {
            self.entities.resize(id + 1, None);
        }
        self.entities[id] = Some(entity);
    }

    /// Despawns all nodes and spawns the tree's, as if nothing had been here before.
    pub fn rebuild(&mut self, tree: &Tree) {
        for entity in core::mem::take(&mut self.entities).into_iter().flatten() {
            if let Ok(entity) = self.app.world_mut().get_entity_mut(entity) {
                entity.despawn();
            }
        }
        self.set_globals(tree);
        for id in tree.ids() {
            let entity = self.app.world_mut().spawn_empty().id();
            self.remember(id, entity);
        }
        for id in tree.ids() {
            self.build_node(tree, id);
        }
    }

    fn build_node(&mut self, tree: &Tree, id: Id) {
        let Some(node) = tree.node(id) else {
            return;
        };
        let children: Vec<Entity> = node.children.iter().map(|id| self.entity(*id)).collect();
        let second_camera = self.cameras[1];
        let entity = self.entity(id);
        let mut entity = self.app.world_mut().entity_mut(entity);
        insert_parts(&mut entity, &node.parts, second_camera, &self.images);
        entity.add_children(&children);
    }

    /// Does to this world what the edit does to a tree.
    pub fn apply(&mut self, edit: &Edit) {
        match edit.clone() {
            Edit::Spawn {
                id,
                parent,
                index,
                changes,
            } => {
                let entity = self.app.world_mut().spawn(Node::default()).id();
                self.remember(id, entity);
                for change in &changes {
                    self.change_part(id, change);
                }
                self.place(id, parent, index);
            }
            Edit::Despawn(id) => self.despawn(id),
            Edit::Move {
                node,
                parent,
                index,
            } => self.place(node, parent, index),
            Edit::Part { node, change } => self.change_part(node, &change),
            Edit::Target { camera, target } => self.set_target(camera, target),
            Edit::UiScale(scale) => self.app.world_mut().resource_mut::<UiScale>().0 = scale,
            Edit::RemSize(size) => self.app.world_mut().resource_mut::<RemSize>().0 = size,
        }
    }

    fn place(&mut self, id: Id, parent: Option<Id>, index: usize) {
        let entity = self.entity(id);
        match parent {
            Some(parent) => {
                let parent = self.entity(parent);
                let mut parent = self.app.world_mut().entity_mut(parent);
                parent.insert_child(index, entity);
            }
            None => {
                self.app.world_mut().entity_mut(entity).remove::<ChildOf>();
            }
        }
    }

    /// Despawning takes the descendants along, so their entities are forgotten too.
    fn despawn(&mut self, id: Id) {
        let entity = self.entity(id);
        self.app.world_mut().entity_mut(entity).despawn();
        let world = self.app.world();
        for slot in &mut self.entities {
            *slot = slot.filter(|entity| world.get_entity(*entity).is_ok());
        }
    }

    fn change_part(&mut self, id: Id, change: &PartChange) {
        let second_camera = self.cameras[1];
        let entity = self.entity(id);
        let mut entity = self.app.world_mut().entity_mut(entity);
        match change.clone() {
            PartChange::Style(change) => {
                if let Some(mut style) = entity.get_mut::<Node>() {
                    change.apply(&mut style);
                }
            }
            PartChange::RemoveNode => {
                remove_text_and_image(&mut entity);
                entity.remove::<(Node, GhostNode, FixedNode)>();
            }
            PartChange::InsertNode(changes) => {
                entity.insert(styled(&changes));
            }
            PartChange::Ghost(on) => set_marker::<GhostNode>(&mut entity, on),
            PartChange::Fixed(on) => set_marker::<FixedNode>(&mut entity, on),
            PartChange::OverrideClip(on) => set_marker::<OverrideClip>(&mut entity, on),
            PartChange::SecondCamera(on) => {
                set_component(&mut entity, on.then_some(UiTargetCamera(second_camera)));
            }
            PartChange::Outline(outline) => set_component(&mut entity, outline.map(outline_of)),
            PartChange::Rounding(rounding) => set_component(
                &mut entity,
                rounding.map(|use_rounding| LayoutConfig { use_rounding }),
            ),
            PartChange::IgnoreScroll(axes) => set_component(&mut entity, axes.map(IgnoreScroll)),
            PartChange::Scroll(position) => {
                if let Some(mut scroll) = entity.get_mut::<ScrollPosition>() {
                    scroll.0 = position;
                }
            }
            PartChange::Transform(transform) => {
                if let Some(mut current) = entity.get_mut::<UiTransform>() {
                    *current = transform;
                }
            }
            PartChange::FontSize(size) => {
                entity.insert(font_of(size));
            }
            PartChange::Content(content) => change_content(&mut entity, &content, &self.images),
        }
    }

    /// Panics unless this world's entities and their children are the tree's.
    pub fn assert_matches(&self, tree: &Tree) {
        for id in 0..tree.slots().max(self.entities.len()) {
            let entity = self.entities.get(id).copied().flatten();
            let node = tree.node(id);
            assert_eq!(entity.is_some(), node.is_some(), "node {id} is in one only");
            if let (Some(entity), Some(node)) = (entity, node) {
                assert_eq!(self.children_of(entity), node.children, "children of {id}");
            }
        }
    }

    fn children_of(&self, entity: Entity) -> Vec<Id> {
        let Some(children) = self.app.world().get::<Children>(entity) else {
            return Vec::new();
        };
        children
            .iter()
            .filter_map(|child| self.entities.iter().position(|slot| *slot == Some(child)))
            .collect()
    }

    /// The layout of each of the tree's UI nodes, by id.
    pub fn outcomes(&self, tree: &Tree) -> Vec<Option<Outcome>> {
        (0..tree.slots()).map(|id| self.outcome(tree, id)).collect()
    }

    fn outcome(&self, tree: &Tree, id: Id) -> Option<Outcome> {
        tree.node(id)?.parts.style.as_ref()?;
        let entity = self.app.world().entity(self.entity(id));
        Some(Outcome {
            node: *entity.get::<ComputedNode>()?,
            transform: *entity.get::<UiGlobalTransform>()?,
            clip: entity.get::<CalculatedClip>().cloned(),
        })
    }
}

/// Gives a new entity what the parts say, in one go, as a user would spawn it.
fn insert_parts(
    entity: &mut EntityWorldMut,
    parts: &Parts,
    second_camera: Entity,
    images: &[Handle<Image>],
) {
    let Some(style) = &parts.style else {
        // Without a `Node` nothing else counts.
        return;
    };
    entity.insert((style.clone(), parts.transform, ScrollPosition(parts.scroll)));
    set_marker::<GhostNode>(entity, parts.ghost);
    set_marker::<FixedNode>(entity, parts.fixed);
    set_marker::<OverrideClip>(entity, parts.override_clip);
    set_component(
        entity,
        parts.second_camera.then_some(UiTargetCamera(second_camera)),
    );
    set_component(entity, parts.outline.map(outline_of));
    set_component(
        entity,
        parts
            .rounding
            .map(|use_rounding| LayoutConfig { use_rounding }),
    );
    set_component(entity, parts.ignore_scroll.map(IgnoreScroll));
    set_component(entity, parts.font_size.map(font_of));
    insert_content(entity, &parts.content, images);
}

fn insert_content(entity: &mut EntityWorldMut, content: &Content, images: &[Handle<Image>]) {
    match content {
        Content::None => {}
        Content::Text(text) => {
            entity.insert(Text::new(*text));
        }
        Content::Image(image) => {
            entity.insert(ImageNode::new(images[*image].clone()));
        }
        Content::Measured(size) => {
            entity.insert(ContentSize::fixed_size(*size));
        }
    }
}

/// Takes a text or an image away, and the measure that it leaves behind. See
/// `a_removed_image_leaves_its_measure` among the known differences.
fn remove_text_and_image(entity: &mut EntityWorldMut) {
    if entity.contains::<Text>() || entity.contains::<ImageNode>() {
        entity.remove::<(Text, ImageNode)>();
        entity.insert(ContentSize::default());
    }
}

/// Takes the old content away, and gives the new one. Where one content follows another,
/// it is for layout to replace the measure.
fn change_content(entity: &mut EntityWorldMut, content: &Content, images: &[Handle<Image>]) {
    entity.remove::<(Text, ImageNode)>();
    if *content == Content::None {
        // Nothing else takes a measure away: not that of a text or an image that is gone,
        // see `remove_text_and_image`, and not one that the node was given directly.
        entity.insert(ContentSize::default());
    }
    insert_content(entity, content, images);
}
