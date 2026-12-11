use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::depot::{DepotPanel, Intent};
impl PlayLink {
    pub fn depot_panel(&self) -> DepotPanel {
        lock(&self.mailbox).depot.clone()
    }
    pub fn open_depot(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::Depot, &self.commands, |mailbox, commands| {
            super::input::enqueue(mailbox, commands, Intent::Browse { box_number: 1, page: 0 });
        });
    }
}

/// Shared frontend actions are bound to the exact displayed inventory and depot page.
#[cfg(bevy_shell)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DepotUiAction {
    Close,
    Request(Intent),
    OpenTown,
    OpenInbox,
}
#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn depot_action_bound(
        &self,
        expected: &DepotPanel,
        action: DepotUiAction,
        town: Option<u16>,
    ) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.depot.open || &mailbox.depot != expected {
            return;
        }
        match action {
            DepotUiAction::Close => mailbox.depot.open = false,
            DepotUiAction::OpenInbox => super::input::enqueue_inbox(&mut mailbox, &self.commands),
            DepotUiAction::OpenTown => {
                super::input::enqueue(&mut mailbox, &self.commands, Intent::BrowseTown(town))
            }
            DepotUiAction::Request(intent) => {
                super::input::enqueue(&mut mailbox, &self.commands, intent)
            }
        }
    }
}
