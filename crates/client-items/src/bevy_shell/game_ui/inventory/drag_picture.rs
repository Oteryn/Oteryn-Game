//! What a running item drag shows, as `UIDragIcon` and `UIItem:onDragEnter/onHoverChange` of the
//! reference client: the item's picture at the pointer and a border on its own slot and on the
//! slot under the pointer. The hints draw the target cursor.
use super::super::projection::ItemArtwork;
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{picking::hover::Hovered, window::PrimaryWindow};

/// `UIDragIcon`: a 34 px item widget with 1 px padding whose corner is at the pointer.
const SIZE: f32 = 32.;
const PADDING: f32 = 1.;

/// The picture of the dragged item.
#[derive(Component)]
pub struct DragPicture;

fn dragged_artwork(owner: &HostOwner, ui: &InventoryUi) -> Option<ItemArtwork> {
    let play = owner.play.as_ref()?;
    let dragged = play.link.item_movement().dragged?;
    let key = if let Some(slot) = ui.dragged {
        let item = slot.item.filter(|item| item.handle == dragged.handle)?;
        (item.appearance_id, item.count.get(), item.sub_type)
    } else {
        let binding = ui.ground_source?.binding(dragged.handle)?;
        play.view.ground_item_artwork(binding)?
    };
    Some(ItemArtwork {
        key,
        show_count: false,
    })
}

pub fn picture(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut pictures: Query<(Entity, &ItemArtwork, &mut Node), With<DragPicture>>,
) {
    let wanted = windows
        .single()
        .ok()
        .and_then(Window::cursor_position)
        .map(|point| point / scale.0 + Vec2::splat(PADDING))
        .zip(dragged_artwork(&owner, &ui));
    let mut shown = false;
    for (entity, artwork, mut node) in &mut pictures {
        let Some((point, _)) = wanted.filter(|(_, wanted)| !shown && wanted == artwork) else {
            commands.entity(entity).despawn();
            continue;
        };
        shown = true;
        let (left, top) = (px(point.x), px(point.y));
        if (node.left, node.top) != (left, top) {
            (node.left, node.top) = (left, top);
        }
    }
    if let Some((point, artwork)) = wanted.filter(|_| !shown) {
        commands.spawn((
            DragPicture,
            artwork,
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            sheet::styled(
                "Dragged item",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(point.x),
                    top: px(point.y),
                    width: px(SIZE),
                    height: px(SIZE),
                    ..default()
                },
            ),
            // Directly below the drawn cursor.
            GlobalZIndex(i32::MAX - 1),
            Pickable::IGNORE,
        ));
    }
}

/// While an item is dragged its own slot and the slot under the pointer have the white border.
pub(super) fn borders(
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    mut slots: Query<(&Slot, &Hovered, &mut BorderColor)>,
    mut active: Local<bool>,
) {
    let dragging = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.item_movement().dragged.is_some());
    if !dragging && !std::mem::take(&mut *active) {
        return;
    }
    *active = dragging;
    let handle = |slot: &Slot| slot.item.map(|item| item.handle);
    for (slot, hovered, mut border) in &mut slots {
        let source = dragging && ui.dragged.is_some_and(|dragged| dragged == *slot);
        let selected =
            handle(slot).is_some() && ui.selection.as_ref().and_then(handle) == handle(slot);
        let wanted = BorderColor::all(if source || selected || dragging && hovered.get() {
            Color::WHITE
        } else {
            Color::NONE
        });
        if *border != wanted {
            *border = wanted;
        }
    }
}
