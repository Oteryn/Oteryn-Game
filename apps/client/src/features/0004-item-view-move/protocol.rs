use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_session::{CharacterInventory, SessionEvent};

impl Outbox {
    pub(in crate::play) fn inventory_initialize(
        &self,
        inventory: Option<CharacterInventory>,
        counted: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.item_count_selected = counted;
        mailbox.inventory.apply(inventory);
    }

    /// Manual Sort Mode starts off in every session; 510 makes it available.
    pub(in crate::play) fn container_manual_sort_initialize(&self, selected: bool) {
        lock(&self.0).container_manual_sort =
            oteryn_client_ui::container_manual_sort::admitted(selected);
    }


    pub(in crate::play) fn inventory_end(&self) {
        self.equipment_initialize(false);
        let mut mailbox = lock(&self.0);
        mailbox.world_context.clear_targeting();
        mailbox.use_with_pending = false;
        mailbox.inventory = Default::default();
        mailbox.item_movement = Default::default();
        mailbox.item_count_selected = false;
        mailbox.container_manual_sort = Default::default();
        mailbox.inventory_shutdown = true;
        // Public template references belong to this inventory session too.
        mailbox.discovery.inspection = Default::default();
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn main_backpack_handle(&self) -> Option<oteryn_session::ItemHandle> {
        lock(&self.mailbox)
            .inventory
            .inventory
            .as_ref()?
            .main_backpack
            .map(|item| item.handle)
    }

    #[must_use]
    pub fn inventory_panel(&self) -> oteryn_client_ui::inventory::InventoryPanel {
        lock(&self.mailbox).inventory.clone()
    }
}

macro_rules! session_trait {
    ($($methods:tt)*) => {
        super::feature_0011_world_interaction::protocol::session_trait! {
            $($methods)*
            fn equipment_selected(&self) -> bool { false }
            fn item_count_selected(&self) -> bool { false }
            fn move_item(
                &mut self,
                _request: oteryn_client_runtime::inventory::MoveRequest,
            ) -> impl std::future::Future<
                Output = Result<
                    Option<oteryn_client_runtime::inventory::MoveResponse>,
                    oteryn_session::SessionError,
                >,
            > + Send {
                async { Ok(None) }
            }
        }
    };
}
pub(in crate::play) use session_trait;
macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        super::feature_0011_world_interaction::protocol::dispatch! {
            $command, $session, $outbox, $held, $publish;
            Ok(crate::combat_input::PlayCommand::MoveContainerContents(requests)) => {
                $outbox.target_walk_replaced();
                let result = async {
                    let mut last = None;
                    for request in requests {
                        last = $session.move_item(request).await?;
                        let moved = last.is_some_and(|reply| reply.outcome == oteryn_session::ItemMoveOutcome::Moved);
                        $publish(&mut $session, &$outbox, &mut $held);
                        if !moved { break; }
                    }
                    Ok::<_, oteryn_session::SessionError>(last)
                }.await;
                match result {
                    Ok(response) => { $outbox.item_move_result(response); continue; }
                    Err(error) => error,
                }
            }
            Ok(crate::combat_input::PlayCommand::MoveItem(request)) => {
                match $outbox.item_move_run(&mut $session, request).await {
                    Ok(()) => {
                        $publish(&mut $session, &$outbox, &mut $held);
                        continue;
                    }
                    Err(error) => error,
                }
            }
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;
impl Outbox {
    pub(in crate::play) async fn item_move_run(
        &self,
        session: &mut impl crate::play::Stepper,
        request: oteryn_client_runtime::inventory::MoveRequest,
    ) -> Result<(), oteryn_session::SessionError> {
        self.target_walk_replaced();
        let response = session.move_item(request).await?;
        self.item_move_result(response);
        Ok(())
    }

    pub(in crate::play) fn item_move_result(
        &self,
        response: Option<oteryn_client_runtime::inventory::MoveResponse>,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.item_movement.pending = false;
        mailbox.item_movement.feedback = Some(oteryn_client_ui::localization::tr(
            oteryn_client_runtime::inventory::feedback(response),
        ));
    }
}


impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn inventory_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::Inventory(delta) = event {
                self.inventory.apply(Some(delta.value.clone()));
            }
            if let SessionEvent::InventoryCapacity(delta) = event {
                oteryn_client_ui::inventory_capacity::apply(&mut self.inventory, delta.value);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/e2e_c20b.rs"]
mod e2e_c20b;
