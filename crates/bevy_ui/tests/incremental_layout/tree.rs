//! A UI tree and the edits to it, as plain data. Nothing here touches a `World`.

use bevy_math::{BVec2, UVec2, Vec2};
use bevy_ui::{Node, UiTransform, Val};

use super::style::StyleChange;

/// The sizes of the images that content can name.
pub const IMAGE_SIZES: [UVec2; 3] = [UVec2::new(16, 16), UVec2::new(64, 32), UVec2::new(30, 90)];

/// Names a node for a whole run, also after the node is gone.
pub type Id = usize;

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    None,
    /// A text in the node's font size.
    Text(&'static str),
    /// One of the world's images, by its place in their list.
    Image(usize),
    /// Content that measures this many pixels, whatever room there is.
    Measured(Vec2),
}

/// All that a node is made of, apart from its place in the tree.
#[derive(Clone, Debug)]
pub struct Parts {
    /// `None` if the entity has no [`Node`], and so is not part of the UI.
    pub style: Option<Node>,
    pub ghost: bool,
    pub fixed: bool,
    pub override_clip: bool,
    /// The node asks for the second camera, which only counts on a root.
    pub second_camera: bool,
    /// Width and offset of an outline.
    pub outline: Option<(Val, Val)>,
    /// Whether a `LayoutConfig` rounds.
    pub rounding: Option<bool>,
    pub ignore_scroll: Option<BVec2>,
    pub scroll: Vec2,
    pub transform: UiTransform,
    pub font_size: Option<f32>,
    pub content: Content,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            style: Some(Node::default()),
            ghost: false,
            fixed: false,
            override_clip: false,
            second_camera: false,
            outline: None,
            rounding: None,
            ignore_scroll: None,
            scroll: Vec2::ZERO,
            transform: UiTransform::IDENTITY,
            font_size: None,
            content: Content::None,
        }
    }
}

/// A change to one node that leaves its place in the tree alone.
#[derive(Clone, Debug)]
pub enum PartChange {
    Style(StyleChange),
    /// Takes the `Node` away, and with it the markers, text and image that require one.
    RemoveNode,
    /// Gives a `Node` back, as the default with these changes.
    InsertNode(Vec<StyleChange>),
    Ghost(bool),
    Fixed(bool),
    OverrideClip(bool),
    SecondCamera(bool),
    Outline(Option<(Val, Val)>),
    Rounding(Option<bool>),
    IgnoreScroll(Option<BVec2>),
    Scroll(Vec2),
    Transform(UiTransform),
    /// Gives a `TextFont`, or changes its size. No change takes one away: by design a node
    /// then keeps the `EmSize` of the font it had, which a node from scratch never had.
    FontSize(f32),
    Content(Content),
}

impl PartChange {
    fn fits(&self, parts: &Parts) -> bool {
        match self {
            Self::InsertNode(_) => parts.style.is_none(),
            Self::Content(Content::Text(_)) => parts.style.is_some() && parts.font_size.is_some(),
            _ => parts.style.is_some(),
        }
    }

    pub fn apply(&self, parts: &mut Parts) {
        assert!(self.fits(parts), "{self:?} doesn't fit {parts:?}");
        match self.clone() {
            Self::Style(change) => {
                if let Some(style) = &mut parts.style {
                    change.apply(style);
                }
            }
            Self::RemoveNode => {
                parts.style = None;
                parts.ghost = false;
                parts.fixed = false;
                if !matches!(parts.content, Content::Measured(_)) {
                    parts.content = Content::None;
                }
            }
            Self::InsertNode(changes) => parts.style = Some(styled(&changes)),
            Self::Ghost(on) => parts.ghost = on,
            Self::Fixed(on) => parts.fixed = on,
            Self::OverrideClip(on) => parts.override_clip = on,
            Self::SecondCamera(on) => parts.second_camera = on,
            Self::Outline(outline) => parts.outline = outline,
            Self::Rounding(rounding) => parts.rounding = rounding,
            Self::IgnoreScroll(axes) => parts.ignore_scroll = axes,
            Self::Scroll(position) => parts.scroll = position,
            Self::Transform(transform) => parts.transform = transform,
            Self::FontSize(size) => parts.font_size = Some(size),
            Self::Content(content) => parts.content = content,
        }
    }
}

/// The default node with these changes.
pub fn styled(changes: &[StyleChange]) -> Node {
    let mut node = Node::default();
    for change in changes {
        change.apply(&mut node);
    }
    node
}

/// What a camera draws to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub size: UVec2,
    pub scale_factor: f32,
}

#[derive(Clone, Debug)]
pub enum Edit {
    /// A new node with default parts and these changes, at a place among the children of
    /// `parent` or as a root.
    Spawn {
        id: Id,
        parent: Option<Id>,
        index: usize,
        changes: Vec<PartChange>,
    },
    /// Despawns a node with all below it.
    Despawn(Id),
    /// Moves a node to a place among the children of `parent`, or makes it a root.
    Move {
        node: Id,
        parent: Option<Id>,
        index: usize,
    },
    Part {
        node: Id,
        change: PartChange,
    },
    Target {
        camera: usize,
        target: Target,
    },
    UiScale(f32),
    RemSize(f32),
}

#[derive(Clone, Debug)]
pub struct TreeNode {
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    pub parts: Parts,
}

#[derive(Clone, Debug)]
pub struct Tree {
    /// By id, with `None` where a node is gone or has yet to come.
    nodes: Vec<Option<TreeNode>>,
    pub targets: [Target; 2],
    pub ui_scale: f32,
    pub rem_size: f32,
}

impl Tree {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            targets: [
                Target {
                    size: UVec2::new(800, 600),
                    scale_factor: 1.,
                },
                Target {
                    size: UVec2::new(320, 240),
                    scale_factor: 2.,
                },
            ],
            ui_scale: 1.,
            rem_size: 20.,
        }
    }

    pub fn node(&self, id: Id) -> Option<&TreeNode> {
        self.nodes.get(id)?.as_ref()
    }

    /// The number of ids in use so far, which is also the next free one.
    pub fn slots(&self) -> usize {
        self.nodes.len()
    }

    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        (0..self.nodes.len()).filter(|id| self.node(*id).is_some())
    }

    /// The node's parent, that one's parent, and so on up to a root.
    fn ancestors(&self, id: Id) -> Vec<Id> {
        let mut ancestors = Vec::new();
        let mut current = self.node(id).and_then(|node| node.parent);
        while let Some(id) = current {
            // A walk to the root passes each node at most once.
            assert!(ancestors.len() < self.nodes.len(), "a cycle at {id}");
            ancestors.push(id);
            current = self.node(id).and_then(|node| node.parent);
        }
        ancestors
    }

    /// The node, then its ancestors from its parent up.
    pub fn with_ancestors(&self, id: Id) -> Vec<Id> {
        let mut path = vec![id];
        path.extend(self.ancestors(id));
        path
    }

    /// Whether `node` is `ancestor` or below it.
    fn is_inside(&self, node: Id, ancestor: Id) -> bool {
        self.with_ancestors(node).contains(&ancestor)
    }

    /// Whether layout gets to the node, which it does through UI nodes only.
    pub fn is_reached(&self, id: Id) -> bool {
        let is_ui_node = |id: &Id| {
            self.node(*id)
                .is_some_and(|node| node.parts.style.is_some())
        };
        self.ancestors(id).iter().all(is_ui_node)
    }

    fn has_room_under(&self, parent: Option<Id>) -> bool {
        parent.is_none_or(|parent| self.node(parent).is_some())
    }

    /// Whether the edit can be applied to the tree as it is.
    pub fn accepts(&self, edit: &Edit) -> bool {
        match edit {
            Edit::Spawn {
                id,
                parent,
                changes,
                ..
            } => self.node(*id).is_none() && self.has_room_under(*parent) && fit_in_turn(changes),
            Edit::Despawn(id) => self.node(*id).is_some(),
            Edit::Move { node, parent, .. } => {
                self.node(*node).is_some()
                    && self.has_room_under(*parent)
                    && parent.is_none_or(|parent| !self.is_inside(parent, *node))
            }
            Edit::Part { node, change } => self
                .node(*node)
                .is_some_and(|node| change.fits(&node.parts)),
            Edit::Target { camera, .. } => *camera < self.targets.len(),
            Edit::UiScale(_) | Edit::RemSize(_) => true,
        }
    }

    pub fn apply(&mut self, edit: &Edit) {
        assert!(self.accepts(edit), "{edit:?} doesn't fit the tree");
        match edit.clone() {
            Edit::Spawn {
                id,
                parent,
                index,
                changes,
            } => self.spawn(id, parent, index, &changes),
            Edit::Despawn(id) => self.despawn(id),
            Edit::Move {
                node,
                parent,
                index,
            } => {
                self.detach(node);
                self.attach(node, parent, index);
            }
            Edit::Part { node, change } => {
                if let Some(node) = self.node_mut(node) {
                    change.apply(&mut node.parts);
                }
            }
            Edit::Target { camera, target } => self.targets[camera] = target,
            Edit::UiScale(scale) => self.ui_scale = scale,
            Edit::RemSize(size) => self.rem_size = size,
        }
    }

    fn node_mut(&mut self, id: Id) -> Option<&mut TreeNode> {
        self.nodes.get_mut(id)?.as_mut()
    }

    fn spawn(&mut self, id: Id, parent: Option<Id>, index: usize, changes: &[PartChange]) {
        let mut parts = Parts::default();
        for change in changes {
            change.apply(&mut parts);
        }
        if self.nodes.len() <= id {
            self.nodes.resize(id + 1, None);
        }
        self.nodes[id] = Some(TreeNode {
            parent: None,
            children: Vec::new(),
            parts,
        });
        self.attach(id, parent, index);
    }

    fn despawn(&mut self, id: Id) {
        self.detach(id);
        let mut doomed = vec![id];
        while let Some(id) = doomed.pop() {
            if let Some(node) = self.nodes[id].take() {
                doomed.extend(node.children);
            }
        }
    }

    fn detach(&mut self, id: Id) {
        let Some(parent) = self.node_mut(id).and_then(|node| node.parent.take()) else {
            return;
        };
        if let Some(parent) = self.node_mut(parent) {
            parent.children.retain(|child| *child != id);
        }
    }

    /// An index past the end means the end, as it does for `insert_child`.
    fn attach(&mut self, id: Id, parent: Option<Id>, index: usize) {
        if let Some(node) = self.node_mut(id) {
            node.parent = parent;
        }
        if let Some(parent) = parent.and_then(|parent| self.node_mut(parent)) {
            let index = index.min(parent.children.len());
            parent.children.insert(index, id);
        }
    }
}

/// Whether each change fits the parts that the changes before it leave.
fn fit_in_turn(changes: &[PartChange]) -> bool {
    let mut parts = Parts::default();
    for change in changes {
        if !change.fits(&parts) {
            return false;
        }
        change.apply(&mut parts);
    }
    true
}
