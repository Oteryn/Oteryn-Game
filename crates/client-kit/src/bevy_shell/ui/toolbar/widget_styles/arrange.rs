//! What a rule can change in the arrangement of a node: the flow of its children, its place among
//! its siblings and whether it is shown at all.
use super::{Length, Style, sides};
use bevy::prelude::*;
#[cfg(test)]
mod tests;

#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub(super) enum Flow {
    Row,
    Column,
    RowReverse,
    ColumnReverse,
}
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub(super) enum Justify {
    Start,
    Center,
    End,
    /// As `start` and `end`, but turned round with a reversed flow.
    FlexStart,
    FlexEnd,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub(super) enum Align {
    Start,
    Center,
    End,
    FlexStart,
    FlexEnd,
    Baseline,
    Stretch,
}
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub(super) enum Overflowing {
    Visible,
    Clip,
    ClipX,
    ClipY,
    Scroll,
    ScrollX,
    ScrollY,
}
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "live-ui", derive(serde::Serialize))]
pub(super) enum Position {
    Absolute,
    Relative,
}

impl From<Flow> for FlexDirection {
    fn from(flow: Flow) -> Self {
        match flow {
            Flow::Row => Self::Row,
            Flow::Column => Self::Column,
            Flow::RowReverse => Self::RowReverse,
            Flow::ColumnReverse => Self::ColumnReverse,
        }
    }
}
impl From<Justify> for JustifyContent {
    fn from(justify: Justify) -> Self {
        match justify {
            Justify::Start => Self::Start,
            Justify::Center => Self::Center,
            Justify::End => Self::End,
            Justify::FlexStart => Self::FlexStart,
            Justify::FlexEnd => Self::FlexEnd,
            Justify::Stretch => Self::Stretch,
            Justify::SpaceBetween => Self::SpaceBetween,
            Justify::SpaceAround => Self::SpaceAround,
            Justify::SpaceEvenly => Self::SpaceEvenly,
        }
    }
}
impl From<Justify> for AlignContent {
    fn from(justify: Justify) -> Self {
        match justify {
            Justify::Start => Self::Start,
            Justify::Center => Self::Center,
            Justify::End => Self::End,
            Justify::FlexStart => Self::FlexStart,
            Justify::FlexEnd => Self::FlexEnd,
            Justify::Stretch => Self::Stretch,
            Justify::SpaceBetween => Self::SpaceBetween,
            Justify::SpaceAround => Self::SpaceAround,
            Justify::SpaceEvenly => Self::SpaceEvenly,
        }
    }
}
impl From<Align> for AlignItems {
    fn from(align: Align) -> Self {
        match align {
            Align::Start => Self::Start,
            Align::Center => Self::Center,
            Align::End => Self::End,
            Align::FlexStart => Self::FlexStart,
            Align::FlexEnd => Self::FlexEnd,
            Align::Baseline => Self::Baseline,
            Align::Stretch => Self::Stretch,
        }
    }
}
impl From<Align> for AlignSelf {
    fn from(align: Align) -> Self {
        match align {
            Align::Start => Self::Start,
            Align::Center => Self::Center,
            Align::End => Self::End,
            Align::FlexStart => Self::FlexStart,
            Align::FlexEnd => Self::FlexEnd,
            Align::Baseline => Self::Baseline,
            Align::Stretch => Self::Stretch,
        }
    }
}
impl From<Overflowing> for Overflow {
    fn from(overflow: Overflowing) -> Self {
        match overflow {
            Overflowing::Visible => Self::visible(),
            Overflowing::Clip => Self::clip(),
            Overflowing::ClipX => Self::clip_x(),
            Overflowing::ClipY => Self::clip_y(),
            Overflowing::Scroll => Self::scroll(),
            Overflowing::ScrollX => Self::scroll_x(),
            Overflowing::ScrollY => Self::scroll_y(),
        }
    }
}
impl From<Position> for PositionType {
    fn from(position: Position) -> Self {
        match position {
            Position::Absolute => Self::Absolute,
            Position::Relative => Self::Relative,
        }
    }
}

/// Writes the fields in which the rules `was` and `now` differ, apart from width and height and
/// from the ones that need more than the node: `hidden` and `order`.
pub(super) fn arrange(node: &mut Node, base: &Node, was: &Style, now: &Style) {
    let size = |rule: Option<Length>, base: Val| rule.map_or(base, Val::from);
    macro_rules! sizes {
        ($($field:ident),*) => {$(
            if was.$field != now.$field {
                node.$field = size(now.$field, base.$field);
            }
        )*};
    }
    macro_rules! values {
        ($($rule:ident => $field:ident),*) => {$(
            if was.$rule != now.$rule {
                node.$field = now.$rule.map_or(base.$field, Into::into);
            }
        )*};
    }
    values!(
        position => position_type,
        flow => flex_direction,
        justify => justify_content,
        align => align_items,
        align_self => align_self,
        align_content => align_content,
        overflow => overflow
    );
    let absolute = node.position_type == PositionType::Absolute;
    if was.position != now.position {
        // The sides mean something only at an absolute place, so they come and go with it.
        let side = |rule, base_side| match (absolute, base.position_type) {
            (true, _) => size(rule, base_side),
            (false, PositionType::Relative) => base_side,
            (false, PositionType::Absolute) => Val::Auto,
        };
        node.left = side(now.left, base.left);
        node.top = side(now.top, base.top);
        node.right = side(now.right, base.right);
        node.bottom = side(now.bottom, base.bottom);
    } else if absolute {
        sizes!(left, top, right, bottom);
    }
    sizes!(
        min_width, max_width, min_height, max_height, row_gap, column_gap
    );
    if was.padding != now.padding {
        node.padding = now.padding.map_or(base.padding, sides);
    }
    if was.margin != now.margin {
        node.margin = now.margin.map_or(base.margin, sides);
    }
    if was.border != now.border {
        node.border = now.border.map_or(base.border, sides);
    }
    if was.grow != now.grow {
        node.flex_grow = now.grow.unwrap_or(base.flex_grow);
    }
    if was.shrink != now.shrink {
        node.flex_shrink = now.shrink.unwrap_or(base.flex_shrink);
    }
    if was.basis != now.basis {
        node.flex_basis = size(now.basis, base.flex_basis);
    }
    if was.wrap != now.wrap {
        node.flex_wrap = match now.wrap {
            None => base.flex_wrap,
            Some(true) => FlexWrap::Wrap,
            Some(false) => FlexWrap::NoWrap,
        };
    }
}

/// A node that its rule hides, with the display that the game gave it last.
#[derive(Component)]
pub(super) struct Hidden(Display);

pub(super) fn hide(
    commands: &mut Commands,
    entity: Entity,
    node: &mut Node,
    hidden: Option<&Hidden>,
    rules: [&Style; 2],
) {
    let [was, now] = rules.map(|rule| rule.hidden == Some(true));
    if was == now {
        return;
    }
    if now {
        commands.entity(entity).try_insert(Hidden(node.display));
        node.display = Display::None;
    } else if let Some(hidden) = hidden {
        node.display = hidden.0;
        commands.entity(entity).remove::<Hidden>();
    }
}

/// The game may show a hidden node again, for example when it opens a panel: its display is kept
/// for the time after the rule, and the node stays hidden.
pub(super) fn keep_hidden(mut nodes: Query<(&mut Node, &mut Hidden), Changed<Node>>) {
    for (mut node, mut hidden) in &mut nodes {
        if node.display != Display::None {
            hidden.0 = node.display;
            node.display = Display::None;
        }
    }
}

/// The place that a rule gives a node among its siblings; one without it counts as 0.
#[derive(Component)]
pub(super) struct Order(pub i16);

/// The children of a node in the order of the code, and as the rules sorted them.
#[derive(Component)]
pub(super) struct CodeOrder {
    own: Vec<Entity>,
    shown: Vec<Entity>,
}

/// Sorts the children of each node that has a child with an `order`, and gives them the order of
/// the code back after the last such rule.
pub(super) fn reorder(
    mut commands: Commands,
    orders: Query<(&Order, &ChildOf)>,
    sorted: Query<Entity, With<CodeOrder>>,
    mut parents: Query<(&mut Children, Option<&CodeOrder>)>,
) {
    if orders.is_empty() && sorted.is_empty() {
        return;
    }
    let mut concerned: Vec<Entity> = sorted.iter().collect();
    concerned.extend(orders.iter().map(|(_, parent)| parent.parent()));
    concerned.sort_unstable();
    concerned.dedup();
    for parent in concerned {
        let Ok((mut children, saved)) = parents.get_mut(parent) else {
            commands.entity(parent).try_remove::<CodeOrder>();
            continue;
        };
        let now = children.to_vec();
        let own = match saved {
            Some(saved) if saved.shown == now => saved.own.clone(),
            Some(saved) => merged(&saved.own, &now),
            None => now.clone(),
        };
        let mut shown = own.clone();
        shown.sort_by_key(|child| orders.get(*child).map_or(0, |(order, _)| order.0));
        if shown != now {
            children.sort_by_cached_key(|child| shown.iter().position(|place| place == child));
        }
        if !now.iter().any(|child| orders.contains(*child)) {
            commands.entity(parent).try_remove::<CodeOrder>();
        } else if saved.is_none_or(|saved| saved.own != own || saved.shown != shown) {
            commands.entity(parent).try_insert(CodeOrder { own, shown });
        }
    }
}

/// The order of the code after the game itself changed the children from sorted ones to `now`.
fn merged(own: &[Entity], now: &[Entity]) -> Vec<Entity> {
    let mut merged: Vec<Entity> = own
        .iter()
        .copied()
        .filter(|child| now.contains(child))
        .collect();
    if merged.len() == now.len() {
        // The same children in another order, which is then the one that the game wants, or only
        // some of them less.
        return if own.len() == now.len() {
            now.to_vec()
        } else {
            merged
        };
    }
    let end = now
        .iter()
        .rposition(|child| own.contains(child))
        .map_or(0, |last| last + 1);
    let mut before = None;
    for (at, child) in now.iter().enumerate() {
        if !merged.contains(child) {
            let place = match before.and_then(|before| merged.iter().position(|c| *c == before)) {
                _ if at >= end => merged.len(),
                Some(place) => place + 1,
                None => 0,
            };
            merged.insert(place, *child);
        }
        before = Some(*child);
    }
    merged
}
