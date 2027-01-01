//! Dragging a channel tab along the bar, as in OTClient's `moveabletabbar`.
use super::{
    commands::Tab,
    widgets::{Action, Control},
    *,
};
use bevy::picking::{events::PointerDragDrop, pointer::PointerButton};

/// The dropped channel takes the place of the tab under the pointer.
pub(super) fn dropped(
    event: On<PointerDragDrop>,
    tabs: Query<&Control>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if event.button != PointerButton::Primary || owner.modal_active() || !guard.allows(event.entity)
    {
        return;
    }
    let tab = |entity| {
        let control = tabs.get(entity).ok()?;
        match &control.action {
            Action::Tab(tab) if control.generation == owner.generation() => Some(tab),
            _ => None,
        }
    };
    let (Some(Tab::Channel(moved)), Some(onto), Some(play)) =
        (tab(event.dropped), tab(event.entity), &owner.play)
    else {
        return;
    };
    play.link.chat_move_channel(
        moved,
        match onto {
            Tab::Channel(channel) => Some(channel),
            Tab::Fixed(_) => None,
        },
    );
}
