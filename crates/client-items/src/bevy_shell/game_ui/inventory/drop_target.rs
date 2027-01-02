//! Where an item dropped on a slot goes, as the reference client and server place it.
use super::*;

impl Slot {
    /// A slot that holds a container puts the dropped item into that container; any other slot
    /// is its own destination. `None` when the slot is no longer shown or takes nothing.
    pub(super) fn drop_destination(
        &self,
        owner: &HostOwner,
        dragged: Option<oteryn_session::ItemHandle>,
    ) -> Option<ItemMoveDestination> {
        let item = self.current(owner)?;
        let destination = self.destination?;
        let Some(item) = item else {
            return Some(destination);
        };
        if dragged == Some(item.handle) {
            return Some(destination);
        }
        let play = owner.play.as_ref()?;
        // A container that came into the slot during the drag is not the one the player aims at.
        let drawn = self.item.is_some_and(|drawn| drawn.handle == item.handle);
        // The main backpack has its own destination on the wire.
        if drawn && play.link.main_backpack_handle() == Some(item.handle) {
            return Some(ItemMoveDestination::MainBackpack);
        }
        let open = play.link.container_panel().views.is_some_and(|views| {
            views
                .views
                .iter()
                .any(|view| view.container_handle == item.handle)
        });
        let container = open || play.view.scene().container_flag(item.appearance_id) == Some(true);
        if container {
            drawn.then_some(ItemMoveDestination::Container(item.handle, None))
        } else {
            Some(destination)
        }
    }
}
