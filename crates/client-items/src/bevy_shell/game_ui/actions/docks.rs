//! The frames of the bottom, left and right bars: the bars of one side with one lock at the end.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::{
    bevy_shell::local_art::{Art, LocalArt},
    play::{BarDock, PlayLink},
};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

pub const DOCKS: [BarDock; 3] = [BarDock::Bottom, BarDock::Left, BarDock::Right];
/// The measured thickness of the lock under a side's bars and beside the bottom bars.
pub(super) const SIDE_LOCK: f32 = 16.;
pub(super) const BOTTOM_LOCK: f32 = 12.;
/// The first bottom bar is 3 pixels below the edge of its area.
pub(super) const BOTTOM_EDGE: f32 = 3.;
/// Two pixels and a dark line part the side bars from the map.
const SIDE_EDGE: f32 = 2.;
const DIVIDER: Color = Color::srgb_u8(41, 41, 41);

const EMPTY_SLOT: Art = Art::new("images/slot-actionbar.png", 34, 34);
/// The veil over an action that cannot be used now.
const VEIL: Art = Art::new("images/ditherpattern.png", 40, 40);
const MULTI: Art = Art::new("images/skin/classic/marker-multiactionbutton.png", 5, 11);
const SIDE: usize = 34;

/// Everything of one side: its bars and its lock.
#[derive(Component)]
pub struct DockFrame(pub BarDock);
/// The dotted picture of a slot without an action.
#[derive(Component)]
pub struct SlotBlank(pub usize);

/// The mark in the corner of a slot with several actions.
#[derive(Component)]
pub(super) struct SlotMulti(pub(super) usize);

/// The pictures all slots share; the last two only from the player's own files.
pub(super) struct SlotArt {
    pub(super) empty: Handle<Image>,
    pub(super) veil: Option<Handle<Image>>,
    pub(super) multi: Option<Handle<Image>>,
}

/// Spawns the three frames and returns the node that holds the bars of each of [`DOCKS`].
pub fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    regions: &super::super::GameRegions,
    parents: &Query<&ChildOf>,
    children: &Query<&Children>,
) -> [Entity; 3] {
    DOCKS.map(|dock| {
        let holder = commands
            .spawn((
                DockAnchor(dock),
                sheet::styled(
                    "action_bar.dock",
                    Node {
                        flex_grow: 1.,
                        flex_direction: if dock == BarDock::Bottom {
                            FlexDirection::Column
                        } else {
                            FlexDirection::Row
                        },
                        column_gap: px(SLOT_GAP),
                        row_gap: px(SLOT_GAP),
                        ..default()
                    },
                ),
            ))
            .id();
        let lock = lock(commands, skins, dock);
        let frame = commands
            .spawn((
                DockFrame(dock),
                sheet::styled(frame_name(dock), frame_node(dock)),
            ))
            .add_children(&[holder, lock])
            .id();
        if dock == BarDock::Bottom {
            commands.entity(regions.bars).add_child(frame);
            return holder;
        }
        commands.entity(frame).try_insert((
            source::frame(skins.frame.clone(), [2.; 4]),
            BorderColor::all(DIVIDER),
        ));
        // The bars stand beside the map, so the map keeps the room between them.
        let place = parents.get(regions.world).ok().and_then(|parent| {
            let row = parent.parent();
            let map = children
                .get(row)
                .ok()?
                .iter()
                .position(|child| child == regions.world)?;
            Some((row, map))
        });
        match place {
            // The left frame is in the row already when the right one goes in.
            Some((row, map)) => {
                let index = if dock == BarDock::Left { map } else { map + 2 };
                commands.entity(row).insert_children(index, &[frame]);
            }
            None => {
                commands.entity(regions.world).add_child(frame);
            }
        }
        holder
    })
}

const fn frame_name(dock: BarDock) -> &'static str {
    match dock {
        BarDock::Bottom => "action_bar.frame.bottom",
        BarDock::Left => "action_bar.frame.left",
        BarDock::Right => "action_bar.frame.right",
    }
}

fn frame_node(dock: BarDock) -> Node {
    let node = Node {
        display: Display::None,
        flex_shrink: 0.,
        overflow: Overflow::clip(),
        ..default()
    };
    match dock {
        BarDock::Bottom => Node {
            width: percent(100.),
            padding: UiRect::top(px(BOTTOM_EDGE)),
            ..node
        },
        BarDock::Left => Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::right(px(SIDE_EDGE)),
            border: UiRect::right(px(1.)),
            ..node
        },
        BarDock::Right => Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::left(px(SIDE_EDGE)),
            border: UiRect::left(px(1.)),
            ..node
        },
    }
}

/// The lock along the whole end of a side's bars.
fn lock(commands: &mut Commands, skins: &Skins, dock: BarDock) -> Entity {
    let lock = control_button(commands, skins, ActionControl::Lock(dock), BOTTOM_LOCK);
    let node = Node {
        flex_shrink: 0.,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let (size, node) = if dock == BarDock::Bottom {
        (
            Vec2::new(BOTTOM_LOCK, 0.),
            Node {
                width: px(BOTTOM_LOCK),
                min_width: px(BOTTOM_LOCK),
                ..node
            },
        )
    } else {
        (
            Vec2::new(0., SIDE_LOCK),
            Node {
                height: px(SIDE_LOCK),
                min_height: px(SIDE_LOCK),
                ..node
            },
        )
    };
    commands
        .entity(lock)
        .try_insert((bar_size(size), sheet::styled("action_bar.lock", node)));
    let picture = Vec2::new(BOTTOM_LOCK, SIDE_LOCK) - Vec2::splat(2.);
    let icon = art::icon(
        commands,
        ArtSlot::ActionBarLocked,
        skins.font.clone(),
        picture,
    );
    commands.entity(icon).try_insert(bar_size(picture));
    commands.entity(lock).add_child(icon);
    lock
}

/// Flips the lock of all bars of a side, from the state its lock shows.
pub(super) fn toggle_lock(link: &PlayLink, dock: BarDock) {
    if let Some(bar) = locked_bar(&link.bar_layout(), dock) {
        configure(link, bar, false, true);
    }
}

/// The bar whose state the lock of a side shows: the first one that is on.
pub(super) fn locked_bar(layout: &crate::play::BarLayout, dock: BarDock) -> Option<usize> {
    let of = |on: bool| {
        layout
            .rows
            .iter()
            .position(|row| row.dock == dock && (row.enabled || !on))
    };
    of(true).or_else(|| of(false))
}

/// The player's own pictures; without them an empty slot has a drawn picture like theirs.
pub(super) fn slot_art(images: &mut Assets<Image>, mut local: Option<ResMut<LocalArt>>) -> SlotArt {
    let mut own = |art| local.as_mut()?.get(images, art);
    let (empty, veil, multi) = (own(EMPTY_SLOT), own(VEIL), own(MULTI));
    SlotArt {
        empty: empty.unwrap_or_else(|| images.add(drawn_slot())),
        veil,
        multi,
    }
}

/// Lays the player's own veil over a slot instead of the plain shade. Its dots are tiled at one
/// screen pixel each: stretched to a scale like 125% they blur the picture below.
pub fn veil(commands: &mut Commands, shade: Entity, picture: Option<&Handle<Image>>) {
    if let Some(picture) = picture {
        commands.entity(shade).try_insert((
            ImageNode {
                image: picture.clone(),
                image_mode: bevy::ui::widget::NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: 1.,
                },
                ..default()
            },
            BackgroundColor(Color::NONE),
        ));
    }
}

/// The mark of a multi-action in the slot's corner, when the player's files have it.
pub(super) fn multi_mark(
    commands: &mut Commands,
    slot: usize,
    entity: Entity,
    picture: Option<&Handle<Image>>,
) {
    let Some(picture) = picture else { return };
    let size = Vec2::new(MULTI.width as f32, MULTI.height as f32);
    let mark = commands
        .spawn((
            SlotMulti(slot),
            ImageNode::new(picture.clone()),
            sheet::styled(
                "action_bar.multi",
                Node {
                    position_type: PositionType::Absolute,
                    width: px(size.x),
                    height: px(size.y),
                    ..default()
                },
            ),
            bar_size(size),
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(entity).add_child(mark);
}

/// Shows the mark on the slots with several actions.
pub(super) fn mark_multi(
    owner: NonSend<HostOwner>,
    mut marks: Query<(&SlotMulti, &mut Visibility)>,
) {
    let actions = &owner.settings.preferences.bar_actions.0;
    for (slot, mut visibility) in &mut marks {
        let multi = matches!(
            actions.get(&slot.0),
            Some(crate::play::BarAction::Multi { .. })
        );
        visibility.set_if_neq(if multi {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// A sunk square with four dots, in the measured tones.
fn drawn_slot() -> Image {
    const GROUND: [u8; 4] = [37, 38, 38, 255];
    const SHADE: [u8; 4] = [16, 17, 17, 255];
    const LIGHT: [u8; 4] = [112, 113, 113, 255];
    const DOT: [u8; 4] = [88, 91, 94, 255];
    let mut pixels = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dot = (15..18).contains(&y)
                && (6..27).contains(&x)
                && (x - 6) % 6 < 3
                // The third dot is full, the others have a dark middle.
                && (x % 6 != 1 || y != 16 || x == 19);
            pixels.extend(if x == 0 || y == 0 {
                SHADE
            } else if x == SIDE - 1 || y == SIDE - 1 {
                LIGHT
            } else if dot {
                DOT
            } else {
                GROUND
            });
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

#[test]
fn the_drawn_empty_slot_has_four_dots_in_a_sunk_square() {
    let image = drawn_slot();
    let tone = |x: usize, y: usize| {
        image
            .data
            .as_ref()
            .and_then(|data| data.get(4 * (y * SIDE + x)).copied())
    };
    for (x, y, expected) in [
        (0, 20, 16),
        (20, 0, 16),
        (33, 20, 112),
        (20, 33, 112),
        (3, 3, 37),
        (6, 15, 88),
        (8, 17, 88),
        (9, 16, 37),
        (7, 16, 37),
        (13, 16, 37),
        (19, 16, 88),
        (25, 16, 37),
        (26, 16, 88),
        (27, 16, 37),
    ] {
        assert_eq!(tone(x, y), Some(expected), "{x},{y}");
    }
}
