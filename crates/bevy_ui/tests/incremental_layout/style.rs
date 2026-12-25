//! Changes to one field of a [`Node`], as plain data, and the values they choose from.

use bevy_ui::{
    AlignContent, AlignItems, AlignSelf, BorderRadius, BoxSizing, Display, FlexDirection, FlexWrap,
    GridPlacement, JustifyContent, Node, Overflow, OverflowClipMargin, PositionType,
    RepeatedGridTrack, UiRect, Val,
};

use super::rng::Rng;

/// A field of [`Node`] that holds one length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    Left,
    Right,
    Top,
    Bottom,
    FlexBasis,
    RowGap,
    ColumnGap,
}

/// A field of [`Node`] that holds a length for each edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edges {
    Margin,
    Padding,
    Border,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StyleChange {
    Length(Length, Val),
    Edges(Edges, UiRect),
    Display(Display),
    Position(PositionType),
    BoxSizing(BoxSizing),
    Overflow(Overflow),
    ClipMargin(OverflowClipMargin),
    ScrollbarWidth(f32),
    AspectRatio(Option<f32>),
    BorderRadius(BorderRadius),
    FlexDirection(FlexDirection),
    FlexWrap(FlexWrap),
    FlexGrow(f32),
    FlexShrink(f32),
    AlignItems(AlignItems),
    AlignSelf(AlignSelf),
    AlignContent(AlignContent),
    JustifyContent(JustifyContent),
    /// This many grid columns of equal width.
    GridColumns(u16),
    /// The node spans this many grid columns.
    GridSpan(u16),
}

impl StyleChange {
    pub fn apply(&self, node: &mut Node) {
        match self.clone() {
            Self::Length(field, value) => *length_mut(node, field) = value,
            Self::Edges(field, value) => *edges_mut(node, field) = value,
            Self::Display(value) => node.display = value,
            Self::Position(value) => node.position_type = value,
            Self::BoxSizing(value) => node.box_sizing = value,
            Self::Overflow(value) => node.overflow = value,
            Self::ClipMargin(value) => node.overflow_clip_margin = value,
            Self::ScrollbarWidth(value) => node.scrollbar_width = value,
            Self::AspectRatio(value) => node.aspect_ratio = value,
            Self::BorderRadius(value) => node.border_radius = value,
            Self::FlexDirection(value) => node.flex_direction = value,
            Self::FlexWrap(value) => node.flex_wrap = value,
            Self::FlexGrow(value) => node.flex_grow = value,
            Self::FlexShrink(value) => node.flex_shrink = value,
            Self::AlignItems(value) => node.align_items = value,
            Self::AlignSelf(value) => node.align_self = value,
            Self::AlignContent(value) => node.align_content = value,
            Self::JustifyContent(value) => node.justify_content = value,
            Self::GridColumns(count) => {
                node.grid_template_columns = RepeatedGridTrack::flex(count, 1.);
            }
            Self::GridSpan(span) => node.grid_column = GridPlacement::span(span),
        }
    }
}

fn length_mut(node: &mut Node, field: Length) -> &mut Val {
    match field {
        Length::Width => &mut node.width,
        Length::Height => &mut node.height,
        Length::MinWidth => &mut node.min_width,
        Length::MinHeight => &mut node.min_height,
        Length::MaxWidth => &mut node.max_width,
        Length::MaxHeight => &mut node.max_height,
        Length::Left => &mut node.left,
        Length::Right => &mut node.right,
        Length::Top => &mut node.top,
        Length::Bottom => &mut node.bottom,
        Length::FlexBasis => &mut node.flex_basis,
        Length::RowGap => &mut node.row_gap,
        Length::ColumnGap => &mut node.column_gap,
    }
}

fn edges_mut(node: &mut Node, field: Edges) -> &mut UiRect {
    match field {
        Edges::Margin => &mut node.margin,
        Edges::Padding => &mut node.padding,
        Edges::Border => &mut node.border,
    }
}

const SIZES: [Length; 2] = [Length::Width, Length::Height];

const OTHER_LENGTHS: [Length; 11] = [
    Length::MinWidth,
    Length::MinHeight,
    Length::MaxWidth,
    Length::MaxHeight,
    Length::Left,
    Length::Right,
    Length::Top,
    Length::Bottom,
    Length::FlexBasis,
    Length::RowGap,
    Length::ColumnGap,
];

/// Fractions of a pixel are here on purpose: they are what rounding has to get right.
const LENGTHS: [Val; 14] = [
    Val::Auto,
    Val::Auto,
    Val::Px(0.),
    Val::Px(7.5),
    Val::Px(20.),
    Val::Px(48.),
    Val::Px(133.3),
    Val::Percent(25.),
    Val::Percent(50.),
    Val::Percent(100.),
    Val::Vw(10.),
    Val::Vh(30.),
    Val::Em(2.),
    Val::Rem(1.5),
];

/// Widths of padding and borders. None is a percentage: in a debug build, taffy 0.16.1
/// panics where one is resolved against a node that is narrower than its own padding and
/// border. Three nodes show it, from scratch too: a root, below it a node with 8 px of
/// padding and a right border of 5%, and below that a node with 5% of padding. The
/// assertion `rect.left <= 0.0 && ..` in `ScrollableOverflow::new` fails then. With a
/// taffy that lays these out, percentages can come back.
const INSETS: [Val; 6] = [
    Val::Px(0.),
    Val::Px(0.),
    Val::Px(1.),
    Val::Px(2.5),
    Val::Px(8.),
    Val::Em(0.5),
];

const MARGINS: [Val; 8] = [
    Val::Px(0.),
    Val::Px(0.),
    Val::Px(2.5),
    Val::Px(8.),
    Val::Px(-4.),
    Val::Percent(5.),
    Val::Em(0.5),
    Val::Auto,
];

const RADII: [Val; 5] = [
    Val::Px(0.),
    Val::Px(2.5),
    Val::Px(8.),
    Val::Percent(50.),
    Val::Vw(2.),
];

const OVERFLOWS: [Overflow; 8] = [
    Overflow::visible(),
    Overflow::clip(),
    Overflow::clip_x(),
    Overflow::clip_y(),
    Overflow::hidden(),
    Overflow::scroll(),
    Overflow::scroll_x(),
    Overflow::scroll_y(),
];

const CLIP_MARGINS: [OverflowClipMargin; 5] = [
    OverflowClipMargin::content_box(),
    OverflowClipMargin::padding_box(),
    OverflowClipMargin::border_box(),
    OverflowClipMargin::border_box().with_margin(6.),
    OverflowClipMargin::content_box().with_margin(3.5),
];

const DISPLAYS: [Display; 6] = [
    Display::Flex,
    Display::Flex,
    Display::Grid,
    Display::Block,
    Display::None,
    Display::None,
];

const DIRECTIONS: [FlexDirection; 4] = [
    FlexDirection::Row,
    FlexDirection::Column,
    FlexDirection::RowReverse,
    FlexDirection::ColumnReverse,
];

const ITEM_ALIGNMENTS: [AlignItems; 5] = [
    AlignItems::Normal,
    AlignItems::Start,
    AlignItems::End,
    AlignItems::Center,
    AlignItems::Stretch,
];

const SELF_ALIGNMENTS: [AlignSelf; 5] = [
    AlignSelf::Auto,
    AlignSelf::Start,
    AlignSelf::End,
    AlignSelf::Center,
    AlignSelf::Stretch,
];

const CONTENT_ALIGNMENTS: [AlignContent; 5] = [
    AlignContent::Normal,
    AlignContent::Start,
    AlignContent::End,
    AlignContent::Center,
    AlignContent::SpaceBetween,
];

const JUSTIFICATIONS: [JustifyContent; 5] = [
    JustifyContent::Normal,
    JustifyContent::Start,
    JustifyContent::End,
    JustifyContent::Center,
    JustifyContent::SpaceEvenly,
];

fn random_edges(rng: &mut Rng, lengths: &[Val]) -> UiRect {
    if rng.chance(50) {
        return UiRect::all(rng.pick(lengths));
    }
    UiRect::new(
        rng.pick(lengths),
        rng.pick(lengths),
        rng.pick(lengths),
        rng.pick(lengths),
    )
}

/// Sizes, edges, display and overflow come up most often, since the layout code tells them apart.
pub fn random_style_change(rng: &mut Rng) -> StyleChange {
    match rng.below(40) {
        0..=7 => StyleChange::Length(rng.pick(&SIZES), rng.pick(&LENGTHS)),
        8..=11 => StyleChange::Length(rng.pick(&OTHER_LENGTHS), rng.pick(&LENGTHS)),
        12..=13 => StyleChange::Edges(Edges::Margin, random_edges(rng, &MARGINS)),
        14..=15 => StyleChange::Edges(Edges::Padding, random_edges(rng, &INSETS)),
        16..=18 => StyleChange::Edges(Edges::Border, random_edges(rng, &INSETS)),
        19..=22 => StyleChange::Display(rng.pick(&DISPLAYS)),
        23..=26 => StyleChange::Overflow(rng.pick(&OVERFLOWS)),
        27 => StyleChange::ClipMargin(rng.pick(&CLIP_MARGINS)),
        28 => StyleChange::ScrollbarWidth(rng.pick(&[0., 8., 12.5])),
        29 => StyleChange::Position(rng.pick(&[PositionType::Relative, PositionType::Absolute])),
        30 => StyleChange::BoxSizing(rng.pick(&[BoxSizing::BorderBox, BoxSizing::ContentBox])),
        31 => StyleChange::AspectRatio(rng.pick(&[None, Some(1.), Some(2.), Some(0.5)])),
        32 => StyleChange::BorderRadius(BorderRadius::all(rng.pick(&RADII))),
        33 => StyleChange::FlexDirection(rng.pick(&DIRECTIONS)),
        34 => StyleChange::FlexWrap(rng.pick(&[FlexWrap::NoWrap, FlexWrap::Wrap])),
        35 => StyleChange::FlexGrow(rng.pick(&[0., 1., 2.5])),
        36 => StyleChange::FlexShrink(rng.pick(&[0., 1., 3.])),
        37 => random_alignment(rng),
        38 => StyleChange::GridColumns(rng.pick(&[1, 2, 3])),
        _ => StyleChange::GridSpan(rng.pick(&[1, 2])),
    }
}

fn random_alignment(rng: &mut Rng) -> StyleChange {
    match rng.below(4) {
        0 => StyleChange::AlignItems(rng.pick(&ITEM_ALIGNMENTS)),
        1 => StyleChange::AlignSelf(rng.pick(&SELF_ALIGNMENTS)),
        2 => StyleChange::AlignContent(rng.pick(&CONTENT_ALIGNMENTS)),
        _ => StyleChange::JustifyContent(rng.pick(&JUSTIFICATIONS)),
    }
}
