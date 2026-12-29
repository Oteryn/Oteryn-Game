//! Pictures of items, creatures, outfits and interface art, bare or framed as a tile.
use super::*;
use bevy::{
    input_focus::tab_navigation::TabIndex, picking::hover::Hovered, ui::InteractionDisabled,
    ui_widgets::Button,
};

/// What a picture shows. There is no variant for a bare item definition: the client has no list
/// from definition to appearance, so the server's message must carry the appearance.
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
    /// The black outline of a creature the player has not met, by the look type of its outfit or
    /// object.
    Shadow { object: bool, look: u32 },
    /// Loaded interface art.
    Image(Handle<Image>),
    /// Optional interface art by its key, with the text shown while the file is absent.
    Art(&'static str, &'static str),
    /// Letters that stand for a picture.
    Letters(String, Color),
    /// A square of one colour and this edge that stands for a picture.
    Swatch(Color, f32),
    /// A picture of the player's own folder, or this built-in one while the folder has none.
    Local(LocalPicture, Box<Picture>),
}

impl Picture {
    /// The item behind a content key such as `oteryn:item.tibia.i3447`: the number is the item's
    /// appearance. Any other key has no picture.
    pub(in crate::bevy_shell::game_ui) fn item_key(key: &str, count: u32) -> Self {
        key.strip_prefix("oteryn:item.tibia.i")
            .filter(|id| id.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|id| id.parse().ok())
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
    if let Picture::Local(wanted, built_in) = picture {
        return local::spawn(commands, skins, parent, *wanted, built_in, size);
    }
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
        Picture::Shadow { object, look } => Some(portraits::Portrait::new(*object, *look).shadow()),
        _ => None,
    };
    match picture {
        Picture::Letters(value, ink) => {
            let entity = commands
                .spawn((node, Pickable::IGNORE, ChildOf(parent)))
                .id();
            commands
                .spawn((
                    source::text(value, source::font(skins.font.clone(), false)),
                    ChildOf(entity),
                ))
                .try_insert((TextColor(*ink), TextLayout::no_wrap(), Pickable::IGNORE));
            return entity;
        }
        Picture::Swatch(color, edge) => {
            let entity = commands
                .spawn((node, Pickable::IGNORE, ChildOf(parent)))
                .id();
            let square = Node {
                width: px(*edge),
                height: px(*edge),
                flex_shrink: 0.,
                ..default()
            };
            mark(commands, entity, square, *color);
            return entity;
        }
        _ => {}
    }
    let entity = match picture {
        Picture::Art(key, text) => {
            super::super::art::spawn(commands, &skins.font, *key, text, Vec2::splat(size))
        }
        _ => commands.spawn(node).id(),
    };
    let mut drawn = commands.entity(entity);
    drawn.try_insert(Pickable::IGNORE);
    match picture {
        Picture::None
        | Picture::Art(..)
        | Picture::Letters(..)
        | Picture::Swatch(..)
        | Picture::Local(..) => {}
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
        Picture::Creature(_)
        | Picture::Look(_)
        | Picture::Object(_)
        | Picture::Shadow { .. }
        | Picture::Unknown => {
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

#[cfg(test)]
#[test]
fn an_item_key_names_its_appearance() {
    let item = |appearance| Picture::Item {
        appearance,
        count: 2,
    };
    assert_eq!(Picture::item_key("oteryn:item.tibia.i3447", 2), item(3447));
    for key in [
        "sword",
        "oteryn:item.tibia.i",
        "oteryn:item.tibia.i+7",
        "oteryn:item.tibia.i70000",
    ] {
        assert_eq!(Picture::item_key(key, 2), Picture::Unknown, "{key}");
    }
}
