//! Upstream Bevy drop events route to the existing locked-row swap owner.
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::picking::{events::PointerDragDrop, pointer::PointerButton};

pub(super) fn drop_slot(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    slots: Query<(&ActionControl, &Generation)>,
    items: Query<&super::super::ItemDragSource>,
    owner: NonSend<HostOwner>,
    mut editor: ResMut<editor::EditorState>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if event.button != PointerButton::Primary || owner.modal_active() || editor.active() {
        return;
    }
    let Ok((ActionControl::Slot(to), target)) = slots.get(event.entity) else {
        return;
    };
    if target.0 != owner.generation() {
        return;
    }
    if let Ok(source) = items.get(event.dropped) {
        let Some(item) = super::super::inventory::current_drag_item(&owner, *source) else {
            return;
        };
        if let Some(play) = &owner.play {
            let layout = play.link.bar_layout();
            let Some(row) = layout.rows.get(*to / ROW_SLOTS) else {
                return;
            };
            if row.enabled && !row.locked && *to % ROW_SLOTS < usize::from(row.count) {
                // The player chooses in the object window how the item is used.
                editor.open_dropped(*to, target.0, item);
                play.link.item_drag_abort();
            }
        }
        return;
    }
    let Ok((ActionControl::Slot(from), source)) = slots.get(event.dropped) else {
        return;
    };
    if source.0 != owner.generation() {
        return;
    }
    if let Some(play) = &owner.play
        && play.link.slot_filled(*from)
    {
        play.link.bar_gesture(BarGesture::Swap {
            from: *from,
            to: *to,
        });
    }
}
