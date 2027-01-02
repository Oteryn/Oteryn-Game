//! The structure of windows: the section `windows` of `ui.json` lists the parts of a window, their order
//! and how they share the room. The numbers and colours of a named part are in the look sheet.
//! It is compiled in; a `live-ui` build also follows its edits.
//!
//! A file cannot add behaviour. It names an action or a slot of the window's [`Plan`]; the window's
//! own code gives the button its component and fills the slot. A file with an unknown name, or
//! without a part that the window needs, is refused as a whole.
use super::{Skins, one_file::Section, sheet};
use crate::bevy_shell::game_ui::{art, dialog};
use bevy::{prelude::*, ui_widgets::ScrollArea};
use oteryn_client_ui::localization::{self, Language};
use oteryn_client_ui_bevy as source;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
mod plans;
#[cfg(test)]
mod tests;
pub use plans::*;

/// The most parts of one window.
const MAX_PARTS: usize = 512;

/// What the code of a window offers to its tree. Every name must be used. The template of a
/// repeated row is a plan of its own, and the code builds its tree once for each row.
pub struct Plan {
    pub id: &'static str,
    /// What a button can do.
    pub actions: &'static [&'static str],
    /// The parts that the code fills or changes; each stands in the tree once.
    pub slots: &'static [&'static str],
}
#[derive(Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    #[default]
    Box,
    Scroll,
    Label,
    Button,
    Picture,
    /// No node of its own: the code puts the nodes that it builds itself here (`Built::put`).
    Place,
}
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Skin {
    /// The frame of a window with the player's own side panel texture.
    Dialog,
    Window,
    Inset,
}
#[derive(Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Flow {
    #[default]
    Row,
    Column,
}
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Justify {
    Center,
    End,
    SpaceBetween,
}
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Align {
    Start,
    Center,
    End,
}

/// A number of pixels, or a share of the parent such as "50%".
#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(try_from = "serde_json::Value")]
struct Length(Val);

impl TryFrom<serde_json::Value> for Length {
    type Error = String;
    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        let length = match &value {
            serde_json::Value::Number(number) => number.as_f64().map(|size| Val::Px(size as f32)),
            serde_json::Value::String(text) => text
                .strip_suffix('%')
                .and_then(|share| share.parse::<f32>().ok())
                .map(Val::Percent),
            _ => None,
        };
        match length {
            Some(length @ (Val::Px(size) | Val::Percent(size)))
                if (0.0..=4096.).contains(&size) =>
            {
                Ok(Self(length))
            }
            _ => Err(format!("{value} is neither pixels nor a share")),
        }
    }
}

/// One part of a window with the parts inside it.
#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    kind: Kind,
    /// The `Name` of the node, which the look sheet uses.
    name: Option<String>,
    slot: Option<String>,
    action: Option<String>,
    /// A text of the language catalogue. `pl` is the Polish text of one that is not in it.
    text: Option<String>,
    pl: Option<String>,
    /// The small letters of a label.
    small: bool,
    /// A key of the fixed art slots.
    art: Option<String>,
    frame: Option<Skin>,
    flow: Flow,
    justify: Option<Justify>,
    align: Option<Align>,
    wrap: bool,
    clip: bool,
    /// Takes the room that the other parts leave.
    grow: bool,
    /// Never gets smaller than its content.
    fixed: bool,
    /// Stands over the other parts at the place that the look sheet gives.
    floating: bool,
    width: Option<Length>,
    height: Option<Length>,
    max_width: Option<Length>,
    max_height: Option<Length>,
    children: Vec<Item>,
}
type Trees = BTreeMap<String, Item>;

impl Item {
    fn check(&self) -> Result<(), &'static str> {
        let button = self.kind == Kind::Button;
        if self.kind == Kind::Place {
            let bare = Self {
                kind: Kind::Place,
                slot: self.slot.clone(),
                ..Self::default()
            };
            return if self.slot.is_some() && *self == bare {
                Ok(())
            } else {
                Err("a place has a slot and nothing else")
            };
        }
        if !self.children.is_empty() && matches!(self.kind, Kind::Label | Kind::Picture) {
            return Err("a label or a picture holds no parts");
        }
        if button != self.action.is_some() {
            return Err("a button, and nothing else, needs an action");
        }
        if button && self.text.is_some() != self.children.is_empty() {
            return Err("a button has either a text or parts");
        }
        if self.text.is_some() && !matches!(self.kind, Kind::Label | Kind::Button) {
            return Err("only a label or a button has a text");
        }
        if self.kind == Kind::Label && self.text.is_none() && self.slot.is_none() {
            return Err("a label without a text needs a slot");
        }
        if let Some(text) = &self.text
            && self.pl.is_none()
            && text.chars().any(char::is_alphabetic)
            && localization::known(text).is_none()
        {
            return Err("the text is not in the language catalogue and has no `pl`");
        }
        if self.small && self.kind != Kind::Label {
            return Err("only a label has small letters");
        }
        if self.pl.is_some() && self.text.is_none() {
            return Err("`pl` without a text");
        }
        if (self.kind == Kind::Picture) != self.art.is_some() {
            return Err("a picture, and nothing else, needs `art`");
        }
        if self.art.as_deref().is_some_and(|key| !art::known(key)) {
            return Err("there is no such art");
        }
        if self.kind == Kind::Picture && self.name.is_some() {
            return Err("the art key is the name of a picture");
        }
        if self.kind == Kind::Picture && self.picture_size().is_none() {
            return Err("a picture needs a width and a height in pixels");
        }
        if self.frame.is_some() && !matches!(self.kind, Kind::Box | Kind::Scroll) {
            return Err("only a box or a scroll area has a frame");
        }
        if self
            .name
            .as_deref()
            .is_some_and(|name| name.is_empty() || name.len() > 128)
        {
            return Err("a name has 1 to 128 bytes");
        }
        Ok(())
    }

    fn picture_size(&self) -> Option<Vec2> {
        match (self.width, self.height) {
            (Some(Length(Val::Px(width))), Some(Length(Val::Px(height)))) => {
                Some(Vec2::new(width, height))
            }
            _ => None,
        }
    }

    fn words(&self) -> &str {
        let text = self.text.as_deref().unwrap_or_default();
        if localization::current() == Language::Pl
            && let Some(polish) = &self.pl
        {
            return polish;
        }
        match localization::known(text) {
            Some(key) => localization::tr(key),
            None => text,
        }
    }

    fn node(&self) -> Node {
        let size = |length: Option<Length>| length.map_or(Val::Auto, |length| length.0);
        Node {
            position_type: if self.floating {
                PositionType::Absolute
            } else {
                PositionType::Relative
            },
            width: size(self.width),
            height: size(self.height),
            max_width: size(self.max_width),
            max_height: size(self.max_height),
            flex_direction: match self.flow {
                Flow::Row => FlexDirection::Row,
                Flow::Column => FlexDirection::Column,
            },
            flex_wrap: if self.wrap {
                FlexWrap::Wrap
            } else {
                FlexWrap::NoWrap
            },
            flex_grow: if self.grow { 1. } else { 0. },
            flex_shrink: if self.fixed { 0. } else { 1. },
            justify_content: match self.justify {
                None => JustifyContent::default(),
                Some(Justify::Center) => JustifyContent::Center,
                Some(Justify::End) => JustifyContent::End,
                Some(Justify::SpaceBetween) => JustifyContent::SpaceBetween,
            },
            align_items: match self.align {
                None => AlignItems::default(),
                Some(Align::Start) => AlignItems::Start,
                Some(Align::Center) => AlignItems::Center,
                Some(Align::End) => AlignItems::End,
            },
            overflow: if self.kind == Kind::Scroll {
                Overflow::scroll_y()
            } else if self.clip {
                Overflow::clip()
            } else {
                Overflow::visible()
            },
            ..default()
        }
    }
}

impl Plan {
    fn check(&self, tree: &Item) -> Result<(), String> {
        if tree.kind == Kind::Place {
            return Err("a window is no place".into());
        }
        let mut actions = BTreeSet::new();
        let mut slots = BTreeSet::new();
        let mut parts = 0;
        let mut open = vec![tree];
        while let Some(item) = open.pop() {
            parts += 1;
            if parts > MAX_PARTS {
                return Err(format!("more than {MAX_PARTS} parts"));
            }
            item.check()?;
            if let Some(action) = item.action.as_deref() {
                if !self.actions.contains(&action) {
                    return Err(format!("unknown action {action}"));
                }
                actions.insert(action);
            }
            if let Some(slot) = item.slot.as_deref() {
                if !self.slots.contains(&slot) {
                    return Err(format!("unknown slot {slot}"));
                }
                if !slots.insert(slot) {
                    return Err(format!("slot {slot} stands twice"));
                }
            }
            open.extend(&item.children);
        }
        if let Some(action) = self.actions.iter().find(|name| !actions.contains(**name)) {
            return Err(format!("no button for the action {action}"));
        }
        if let Some(slot) = self.slots.iter().find(|name| !slots.contains(**name)) {
            return Err(format!("no slot {slot}"));
        }
        Ok(())
    }

    /// The tree to build and the number of its last edit. A window that is open with another
    /// number builds itself again.
    pub fn tree<'a>(&self, live: Option<&'a Live>) -> (u64, &'a Item) {
        static EMPTY: LazyLock<Item> = LazyLock::new(Item::default);
        match live.and_then(|live| live.0.get(self.id)) {
            Some((edit, tree)) => (*edit, tree),
            None => (0, COMPILED.get(self.id).unwrap_or(&EMPTY)),
        }
    }
}

/// The number of the edits of several trees that are built together.
pub fn edits(live: Option<&Live>, plans: &[&Plan]) -> u64 {
    plans.iter().map(|plan| plan.tree(live).0).sum()
}

/// The trees of a file. A window that it leaves out, such as one that is newer than the
/// player's file, is the compiled one.
pub(super) fn read(raw: &str) -> Result<Trees, String> {
    let mut trees = read_given(raw)?;
    for (id, tree) in COMPILED.iter() {
        if !trees.contains_key(id) {
            trees.insert(id.clone(), tree.clone());
        }
    }
    Ok(trees)
}
fn read_given(raw: &str) -> Result<Trees, String> {
    let trees: Trees = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    for (id, tree) in &trees {
        plans::ALL
            .iter()
            .find(|plan| plan.id == id)
            .ok_or_else(|| "there is no such window".to_owned())
            .and_then(|plan| plan.check(tree))
            .map_err(|error| format!("{id}: {error}"))?;
    }
    Ok(trees)
}

/// The checked-in trees. A test proves that they are valid and that none is missing.
static COMPILED: LazyLock<Trees> =
    LazyLock::new(|| read_given(Section::Windows.compiled()).unwrap_or_default());

/// The edited trees of a `live-ui` build, each with the number of its edit. Other builds have none.
#[derive(Resource, Default)]
pub struct Live(BTreeMap<String, (u64, Item)>);

#[cfg(any(test, feature = "live-ui"))]
impl Live {
    /// Takes valid trees over. Only a tree that differs from the one in use gets a new number.
    fn accept(&mut self, trees: Trees) {
        for (id, tree) in trees {
            let (edit, used) = match self.0.get(&id) {
                Some((edit, used)) => (*edit, Some(used)),
                None => (0, COMPILED.get(&id)),
            };
            if used != Some(&tree) {
                self.0.insert(id, (edit + 1, tree));
            }
        }
    }
}

#[cfg(feature = "live-ui")]
pub(super) fn watch(app: &mut App) {
    use super::live_file;
    let source = live_file::source(Section::Windows);
    let mut live = Live::default();
    // The side panel is built before the first poll. The thread reports an invalid file.
    if let Some(Ok(trees)) = live_file::Reader::new(source.clone(), read).poll() {
        live.accept(trees);
    }
    app.insert_resource(live);
    live_file::watch(app, "live-window-trees", source, read);
    app.add_systems(
        PreUpdate,
        receive.run_if(resource_exists::<live_file::Inbox<Trees>>),
    );
}
#[cfg(feature = "live-ui")]
fn receive(inbox: Res<super::live_file::Inbox<Trees>>, mut live: ResMut<Live>) {
    if let Some(trees) = inbox.take() {
        live.accept(trees);
    }
}

/// A filled place of a built tree.
#[derive(Clone, Copy)]
pub struct Slot {
    pub entity: Entity,
    /// The part around it and its place in there.
    pub parent: Entity,
    pub index: usize,
}
/// The entities of a built tree that the window's code works with.
pub struct Built<'a> {
    pub root: Entity,
    slots: BTreeMap<&'a str, Slot>,
    /// Every button with the name of its action.
    pub buttons: Vec<(Entity, &'a str)>,
    /// Every label, with or without a slot.
    pub labels: Vec<Entity>,
    /// What `fill` hung in the node of the code, apart from nodes of a `place`.
    pub outer: Vec<Entity>,
}
impl Built<'_> {
    /// A slot of the window's plan; a checked tree has each of them.
    pub fn slot(&self, name: &str) -> Slot {
        self.slots.get(name).copied().unwrap_or(Slot {
            entity: self.root,
            parent: self.root,
            index: 0,
        })
    }

    /// Hangs nodes of the window's own code at a `place` of the tree, in this order. Call it once
    /// for each place; without nodes the place stays empty.
    pub fn put(&self, commands: &mut Commands, name: &str, nodes: &[Entity]) {
        let Some(Slot { entity, parent, .. }) = self.slots.get(name).copied() else {
            return;
        };
        let mut nodes = nodes.to_vec();
        commands.queue(move |world: &mut World| {
            nodes.retain(|node| world.get_entity(*node).is_ok());
            for node in &nodes {
                // A part that was built under the same parent would shift the index.
                if let Ok(mut node) = world.get_entity_mut(*node) {
                    node.remove::<ChildOf>();
                }
            }
            let index = world
                .get::<Children>(parent)
                .and_then(|children| children.iter().position(|child| child == entity));
            if let Some(index) = index
                && let Ok(mut parent) = world.get_entity_mut(parent)
            {
                parent.insert_children(index, &nodes);
            }
            if let Ok(place) = world.get_entity_mut(entity) {
                place.despawn();
            }
        });
    }
}

impl Built<'_> {
    fn new(root: Entity) -> Self {
        Self {
            root,
            slots: BTreeMap::new(),
            buttons: Vec::new(),
            labels: Vec::new(),
            outer: Vec::new(),
        }
    }
}

pub fn build<'a>(commands: &mut Commands, skins: &Skins, tree: &'a Item) -> Built<'a> {
    let mut built = Built::new(Entity::PLACEHOLDER);
    built.root = part(commands, skins, tree, &mut built);
    if let Some(name) = tree.slot.as_deref() {
        let slot = Slot {
            entity: built.root,
            parent: built.root,
            index: 0,
        };
        built.slots.insert(name, slot);
    }
    built
}

/// Builds the parts of a tree in a node that the code has already, such as the body of a docked
/// widget. Of the tree's own fields only `children` counts.
pub fn fill<'a>(commands: &mut Commands, skins: &Skins, tree: &'a Item, root: Entity) -> Built<'a> {
    let mut built = Built::new(root);
    built.outer = inside(commands, skins, tree, root, &mut built);
    built
}

fn part<'a>(
    commands: &mut Commands,
    skins: &Skins,
    item: &'a Item,
    built: &mut Built<'a>,
) -> Entity {
    let entity = match item.kind {
        Kind::Box | Kind::Scroll => space(commands, skins, item),
        Kind::Label => label(commands, skins, item),
        Kind::Button => button(commands, skins, item),
        Kind::Picture => {
            let key = item.art.as_deref().unwrap_or_default();
            let size = item.picture_size().unwrap_or_default();
            art::spawn(commands, &skins.font, key, art::fallback(key), size)
        }
        Kind::Place => commands.spawn_empty().id(),
    };
    if let Some(action) = item.action.as_deref() {
        built.buttons.push((entity, action));
    }
    if item.kind == Kind::Label {
        built.labels.push(entity);
    }
    inside(commands, skins, item, entity, built);
    entity
}

fn inside<'a>(
    commands: &mut Commands,
    skins: &Skins,
    item: &'a Item,
    entity: Entity,
    built: &mut Built<'a>,
) -> Vec<Entity> {
    let mut nodes = Vec::with_capacity(item.children.len());
    for (index, child) in item.children.iter().enumerate() {
        let inner = part(commands, skins, child, built);
        commands.entity(entity).add_child(inner);
        if let Some(name) = child.slot.as_deref() {
            let slot = Slot {
                entity: inner,
                parent: entity,
                index,
            };
            built.slots.insert(name, slot);
        }
        if child.kind != Kind::Place {
            nodes.push(inner);
        }
    }
    nodes
}

fn space(commands: &mut Commands, skins: &Skins, item: &Item) -> Entity {
    let mut space = commands.spawn(item.node());
    if let Some(name) = &item.name {
        space.try_insert(sheet::styled(name.clone(), item.node()));
        // The centre of a frame gets its colour from the sheet later.
        if item.frame.is_none() {
            space.try_insert((sheet::background(name), sheet::border_color(name)));
        }
    }
    if item.kind == Kind::Scroll {
        space.try_insert(ScrollArea);
    }
    match item.frame {
        None => {}
        Some(Skin::Dialog) => {
            space.try_insert(dialog::dialog_frame(skins.frame.clone()));
        }
        Some(Skin::Window) => {
            space.try_insert(source::frame(skins.frame.clone(), [4., 17., 4., 4.]));
        }
        Some(Skin::Inset) => {
            space.try_insert(source::frame(skins.inset.clone(), [1.; 4]));
        }
    }
    space.id()
}

fn label(commands: &mut Commands, skins: &Skins, item: &Item) -> Entity {
    let font = source::font(skins.font.clone(), item.small);
    let mut label = commands.spawn((source::text(item.words(), font), item.node()));
    if let Some(name) = &item.name {
        label.try_insert((
            sheet::styled(name.clone(), item.node()),
            sheet::text_color(name),
        ));
    }
    label.id()
}

fn button(commands: &mut Commands, skins: &Skins, item: &Item) -> Entity {
    let width = item.width.map_or(Val::Auto, |width| width.0);
    let entity = commands
        .spawn(source::button_width(skins.buttons.clone(), width))
        .id();
    if let Some(name) = &item.name {
        let rule = name.clone();
        commands
            .entity(entity)
            .try_insert((Name::new(name.clone()), sheet::Styled))
            .entry::<Node>()
            .and_modify(move |mut node| *node = sheet::layout(&rule, node.clone()));
    }
    if item.text.is_some() {
        let caption = commands
            .spawn(source::button_caption(item.words(), skins.font.clone()))
            .id();
        commands.entity(entity).add_child(caption);
    }
    entity
}
