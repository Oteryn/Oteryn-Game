//! Buttons that show a picture of the player's own folder in place of their words.
use super::{local::Wanted, *};
use crate::bevy_shell::local_art::{Art, LocalArt};
use crate::bevy_shell::ui::sheet;
use bevy::ui::InteractionDisabled;

/// The usable and the unusable picture of a button and the button's size with them. The words
/// move to the hover text. Without both pictures the button keeps its caption and size.
#[derive(Component, Clone, Debug)]
pub struct Symbol {
    pub pictures: [Art; 2],
    pub size: [f32; 2],
    pub hover: String,
}

#[derive(Component)]
pub(super) struct Shown([Handle<Image>; 2]);

pub type Words<'w, 's> = Query<
    'w,
    's,
    &'static mut Node,
    (
        Or<(With<Text>, With<Wanted>, With<ImageNode>)>,
        Without<Symbol>,
        Without<source::Frame>,
    ),
>;

pub fn resolve(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut buttons: Query<(Entity, &Symbol, &mut Node, &Children), Added<Symbol>>,
    mut words: Words,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, symbol, mut node, children) in &mut buttons {
        let [usable, unusable] = symbol.pictures;
        let Some(pictures) = local.pair(&mut images, usable, unusable) else {
            continue;
        };
        node.width = px(symbol.size[0]);
        node.height = px(symbol.size[1]);
        node.min_height = Val::Auto;
        node.padding = UiRect::ZERO;
        node.justify_content = JustifyContent::Center;
        node.align_items = AlignItems::Center;
        for child in children {
            if let Ok(mut word) = words.get_mut(*child) {
                word.display = Display::None;
            }
        }
        commands
            .entity(entity)
            .try_insert(HoverText(symbol.hover.clone()));
        commands.spawn((
            ImageNode::new(pictures[0].clone()),
            Shown(pictures),
            sheet::styled(
                "part.symbol",
                Node {
                    width: px(usable.width as f32),
                    height: px(usable.height as f32),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(entity),
        ));
    }
}

/// The picture that turns a row of a list into a tile of this side. The words move to the hover
/// text and the tiles of the list stand beside each other. Without it the row keeps its words.
#[derive(Component, Clone, Debug)]
pub struct Pictured {
    pub picture: LocalPicture,
    pub side: f32,
    /// Whether the line of tiles stands in the middle of its list.
    pub middle: bool,
    pub hover: String,
}

pub(super) fn tiles(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    rows: Query<(Entity, &Pictured, &Children, &ChildOf), Added<Pictured>>,
    texts: Query<(), With<Text>>,
    mut nodes: Query<&mut Node>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, row, children, list) in &rows {
        let art = row.picture.art;
        let [x, y, width, height] = row.picture.cell.unwrap_or([0, 0, art.width, art.height]);
        let Some(image) = local.get(&mut images, art) else {
            continue;
        };
        if let Ok(mut node) = nodes.get_mut(entity) {
            node.width = px(row.side);
            node.height = px(row.side);
            node.min_height = Val::Auto;
            node.padding = UiRect::ZERO;
            node.justify_content = JustifyContent::Center;
            node.align_items = AlignItems::Center;
        }
        if let Ok(mut node) = nodes.get_mut(list.parent()) {
            node.flex_direction = FlexDirection::Row;
            node.flex_wrap = FlexWrap::Wrap;
            node.align_content = AlignContent::Start;
            if row.middle {
                node.justify_content = JustifyContent::Center;
            }
        }
        for child in children {
            if texts.contains(*child)
                && let Ok(mut node) = nodes.get_mut(*child)
            {
                node.display = Display::None;
            }
        }
        commands
            .entity(entity)
            .try_insert(HoverText(row.hover.clone()));
        let min = UVec2::new(x, y).as_vec2();
        let drawn = UVec2::new(width, height).as_vec2();
        commands.spawn((
            ImageNode {
                rect: Some(Rect::from_corners(min, min + drawn)),
                ..ImageNode::new(image)
            },
            sheet::styled(
                "part.row_symbol",
                Node {
                    width: px(drawn.x),
                    height: px(drawn.y),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(entity),
        ));
    }
}

/// A button may lose or regain its use while it is shown.
pub(super) fn states(
    disabled: Query<(), With<InteractionDisabled>>,
    mut shown: Query<(&ChildOf, &Shown, &mut ImageNode)>,
) {
    for (button, Shown(pictures), mut image) in &mut shown {
        let next = &pictures[usize::from(disabled.contains(button.parent()))];
        if image.image != *next {
            image.image = next.clone();
        }
    }
}
