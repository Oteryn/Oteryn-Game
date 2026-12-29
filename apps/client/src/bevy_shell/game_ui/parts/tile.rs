//! Pictures of items, creatures, outfits and interface art, bare or framed as a tile.
use super::*;
use bevy::{
    input_focus::tab_navigation::TabIndex, picking::hover::Hovered, ui::InteractionDisabled,
    ui_widgets::Button,
};

/// What a picture shows. The client has no list from a numeric item definition to an appearance,
/// so the server's message must carry the appearance or the item's key.
#[derive(Clone, Debug, PartialEq, Default)]
pub(in crate::bevy_shell::game_ui) enum Picture {
    /// Nothing, for a tab without an icon or an empty slot.
    #[default]
    None,
    /// The client knows no picture; draws a question mark.
    Unknown,
    /// An item by the appearance the server sent; `count` picks the drawing of a stack.
    Item { appearance: u16, count: u32 },
    /// A creature by its key in the shipped species list.
    Creature(String),
    /// An outfit, mount or creature by its look type.
    Look(u32),
    /// An object drawn as a creature's body, by its appearance.
    Object(u32),
    /// Loaded interface art.
    Image(Handle<Image>),
    /// Optional interface art by its key, with the text shown while the file is absent.
    Art(&'static str, &'static str),
}
impl Picture {
    /// The item of a content key: the number of `oteryn:item.tibia.i3447` is its appearance.
    /// Other keys name items that have no picture yet.
    pub(in crate::bevy_shell::game_ui) fn item_key(key: &str, count: u32) -> Self {
        key.strip_prefix("oteryn:item.tibia.i")
            .and_then(|number| number.parse::<u16>().ok())
            .filter(|appearance| *appearance > 0)
            .map_or(Self::Unknown, |appearance| Self::Item { appearance, count })
    }
}

/// Draws the picture `size` pixels wide and high under `parent`; the pointer passes through it.
pub(in crate::bevy_shell::game_ui) fn picture(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    picture: &Picture,
    size: f32,
) -> Entity {
    let node = Node {
        width: px(size),
        height: px(size),
        flex_shrink: 0.,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let body = match picture {
        Picture::Creature(key) => portraits::Portrait::of_creature(key),
        Picture::Look(look) => Some(portraits::Portrait::new(false, *look)),
        Picture::Object(look) => Some(portraits::Portrait::new(true, *look)),
        _ => None,
    };
    let entity = match picture {
        Picture::Art(key, text) => {
            super::super::art::spawn(commands, &skins.font, *key, text, Vec2::splat(size))
        }
        _ => commands.spawn(node).id(),
    };
    let mut drawn = commands.entity(entity);
    drawn.try_insert(Pickable::IGNORE);
    match picture {
        Picture::None | Picture::Art(..) => {}
        Picture::Item { appearance, count } => {
            drawn.try_insert((
                super::super::projection::ItemArtwork {
                    key: (*appearance, (*count).max(1), 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
            ));
        }
        Picture::Image(image) => {
            drawn.try_insert(ImageNode::new(image.clone()));
        }
        Picture::Creature(_) | Picture::Look(_) | Picture::Object(_) | Picture::Unknown => {
            if let Some(body) = body {
                drawn.try_insert(body);
            } else {
                drawn.with_child(source::text("?", source::font(skins.font.clone(), false)));
            }
        }
    }
    commands.entity(parent).add_child(entity);
    entity
}

/// A framed picture. As a `button` it sends `Activate`; inside a list or grid cell leave
/// `button` off, so the click reaches the cell.
#[derive(Clone, Debug)]
pub(in crate::bevy_shell::game_ui) struct Tile {
    pub picture: Picture,
    pub size: f32,
    /// Shown at the bottom right when above one.
    pub count: u64,
    pub selected: bool,
    pub disabled: bool,
    pub hover: String,
    pub button: bool,
}
impl Default for Tile {
    fn default() -> Self {
        Self {
            picture: Picture::Unknown,
            size: 32.,
            count: 0,
            selected: false,
            disabled: false,
            hover: String::new(),
            button: false,
        }
    }
}

pub(in crate::bevy_shell::game_ui) fn tile(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    tile: Tile,
) -> Entity {
    let entity = commands
        .spawn((
            Node {
                width: px(tile.size + 2.),
                height: px(tile.size + 2.),
                padding: px(1.).all(),
                flex_shrink: 0.,
                ..default()
            },
            source::frame(skins.inset.clone(), [1.; 4]),
            Hovered::default(),
        ))
        .id();
    commands.entity(parent).add_child(entity);
    if tile.button {
        commands.entity(entity).try_insert((Button, TabIndex(0)));
    }
    if !tile.hover.is_empty() {
        commands.entity(entity).try_insert(HoverText(tile.hover));
    }
    picture(commands, skins, entity, &tile.picture, tile.size);
    if tile.disabled {
        commands.entity(entity).try_insert(InteractionDisabled);
        cover(commands, entity, style::DISABLED_SHADE, Color::NONE, 1);
    }
    if tile.selected {
        cover(commands, entity, Color::NONE, style::PICKED, 2);
    }
    if tile.count > 1 {
        commands.spawn((
            source::text(
                tile.count.to_string(),
                source::font(skins.font.clone(), false),
            ),
            Node {
                position_type: PositionType::Absolute,
                right: px(1.),
                bottom: px(0.),
                ..default()
            },
            ZIndex(3),
            ChildOf(entity),
        ));
    }
    entity
}

/// Lies over the whole tile: the picture's own children are rebuilt by its projection.
fn cover(commands: &mut Commands, tile: Entity, fill: Color, edge: Color, layer: i32) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(0.),
            top: px(0.),
            width: percent(100.),
            height: percent(100.),
            border: px(1.).all(),
            ..default()
        },
        BackgroundColor(fill),
        BorderColor::all(edge),
        ZIndex(layer),
        Pickable::IGNORE,
        ChildOf(tile),
    ));
}
