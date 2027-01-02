use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn discovery_panel(&self) -> oteryn_client_ui::quick_loot::Discovery {
        let mailbox = lock(&self.mailbox);
        let mut projection = mailbox.discovery.clone();
        if !mailbox.local_preferences.game_window.loot_messages {
            projection.loot.result = None;
        }
        projection
    }
    pub fn discovery_open(&self, panel: u32) {
        let mut mailbox = lock(&self.mailbox);
        match panel {
            98 => {
                let panel = &mut mailbox.discovery.loot;
                panel.destinations_refresh |= panel.destinations_selected && !panel.open;
                panel.open = true;
            }
            132 => mailbox.discovery.inspection.open = true,
            232 => mailbox.discovery.teams.open = true,
            285 => mailbox.discovery.history.open = true,
            _ => {}
        }
    }
}

/// The existing panel projection, including the player's loot-message visibility choice.
fn loot_panel(mailbox: &crate::play::mailbox::Mailbox) -> oteryn_client_ui::quick_loot::Panel {
    let mut panel = mailbox.discovery.loot.clone();
    if !mailbox.local_preferences.game_window.loot_messages {
        panel.result = None;
    }
    panel
}
#[cfg(bevy_shell)]
#[derive(Clone, PartialEq, Eq)]
pub enum QuickLootControl {
    Request(oteryn_client_ui::quick_loot::Action),
    OpenDestination(Option<oteryn_client_ui::quick_loot::QuickLootCategory>),
    OpenBag(
        oteryn_client_ui::quick_loot::DestinationKind,
        Option<oteryn_client_ui::quick_loot::QuickLootCategory>,
    ),
    Catalogue,
    Store,
    Close,
}
impl PlayLink {
    #[must_use]
    pub fn quick_loot_panel(&self) -> oteryn_client_ui::quick_loot::Panel {
        loot_panel(&lock(&self.mailbox))
    }
    #[cfg(bevy_shell)]
    pub fn quick_loot_dispatch_bound(
        &self,
        expected: &oteryn_client_ui::quick_loot::Panel,
        control: QuickLootControl,
    ) -> bool {
        use oteryn_client_ui::quick_loot::{
            Action, QuickLootCategory, QuickLootRecipient, request,
        };
        let mut mailbox = lock(&self.mailbox);
        if loot_panel(&mailbox) != *expected || !mailbox.discovery.loot.open {
            return false;
        }
        let panel = &mut mailbox.discovery.loot;
        let action = match control {
            QuickLootControl::OpenBag(kind, category) => {
                if !panel.selected || !panel.destinations_selected || panel.pending.is_some() {
                    return false;
                }
                let obtain = kind == oteryn_client_ui::quick_loot::DestinationKind::Obtain;
                let Some(saved) = &panel.saved_destinations else {
                    return false;
                };
                let rows = if obtain { &saved.obtain } else { &saved.loot };
                if !rows.iter().any(|entry| {
                    entry.category == category
                        && entry.recipient == QuickLootRecipient::Container
                        && entry.recipient_id.is_some()
                }) || mailbox.inventory_shutdown
                {
                    return false;
                }
                let Some(intent) = mailbox
                    .containers
                    .open_saved_destination(obtain, category.map_or(0, |value| value as u8))
                else {
                    return false;
                };
                if self
                    .commands
                    .send(crate::combat_input::PlayCommand::ContainerView(intent))
                    .is_err()
                {
                    mailbox.containers.end();
                    return false;
                }
                mailbox.containers.open = true;
                return true;
            }
            QuickLootControl::OpenDestination(category) => {
                let main = if panel.destinations_selected {
                    panel.saved_destinations.as_ref().is_some_and(|saved| {
                        saved.loot.iter().chain(&saved.obtain).any(|entry| {
                            entry.category == category
                                && entry.recipient == QuickLootRecipient::MainContainer
                        })
                    })
                } else {
                    panel.destinations.iter().any(|entry|
                        matches!(entry, Action::Destination {category: assigned, recipient: QuickLootRecipient::MainContainer, ..} if *assigned == category))
                };
                if !panel.selected || panel.pending.is_some() || !main {
                    return false;
                }
                return self.quick_loot_open_main(&mut mailbox);
            }
            QuickLootControl::Close => {
                panel.open = false;
                return true;
            }
            QuickLootControl::Catalogue | QuickLootControl::Store => {
                if !panel.selected || panel.pending.is_some() {
                    return false;
                }
                panel.open = false;
                drop(mailbox);
                if control == QuickLootControl::Store {
                    self.store_open_products();
                } else {
                    self.item_catalogue_open();
                }
                return true;
            }
            QuickLootControl::Request(Action::Managed(edit)) => {
                return self.send_quick_loot_destination(panel, edit);
            }
            QuickLootControl::Request(action) => action,
        };
        if !panel.selected || panel.pending.is_some() {
            return false;
        }
        let allowed = match &action {
            Action::LootAll | Action::Select(_) | Action::Clear(_) => true,
            Action::Destination { category, recipient, id, .. } =>
                (id.is_none() && (*recipient == QuickLootRecipient::MainContainer
                    || (panel.v2_selected && panel.handles_selected
                        && *recipient == QuickLootRecipient::GoldPouch
                        && matches!(category, None | Some(QuickLootCategory::Gold)))))
                || panel.destinations.iter().any(|current| matches!(current,
                    Action::Destination {category: c,recipient: r,id: i,..} if c==category && r==recipient && i==id)),
            _ => false,
        };
        if !allowed {
            return false;
        }
        let Some(command) = request(panel, action) else {
            return false;
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::ServerMechanic(command))
            .is_err()
        {
            panel.pending = None;
            panel.feedback = tr!("Session ended").into();
            return false;
        }
        true
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_quick_loot_end(&self) {
        self.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
    }
    pub fn bevy_quick_loot_selected(&self, selected: bool) {
        lock(&self.0).discovery.loot.selected = selected;
    }
    pub fn bevy_quick_loot_v2_selected(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.discovery.loot.handles_selected = true;
        mailbox.discovery.loot.v2_selected = true;
    }
    pub fn bevy_quick_loot_filter_snapshot(
        &self,
        payload: &[u8],
    ) -> Result<(), oteryn_session::SessionError> {
        self.quick_loot_restore_filters(payload)
    }
    pub fn bevy_quick_loot_response(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        self.discovery_result(98, response);
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn quick_loot_refresh_destinations(&self) {
        use oteryn_client_ui::quick_loot::DestinationEdit;
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.discovery.loot;
        if panel.open && panel.destinations_refresh && panel.pending.is_none() {
            panel.destinations_refresh = false;
            self.send_quick_loot_destination(panel, DestinationEdit::Review);
        }
    }

    #[cfg(bevy_shell)]
    fn send_quick_loot_destination(
        &self,
        panel: &mut oteryn_client_ui::quick_loot::Panel,
        edit: oteryn_client_ui::quick_loot::DestinationEdit,
    ) -> bool {
        let Some(command) = oteryn_client_ui::quick_loot::destination_request(panel, edit) else {
            return false;
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(command))
            .is_err()
        {
            panel.pending = None;
            panel.feedback = tr!("Session ended").into();
            return false;
        }
        true
    }
}

impl crate::play::Outbox {
    pub(in crate::play) fn quick_loot_destination_result(
        &self,
        command: u32,
        reply: &oteryn_session::GatedCommandResult,
    ) {
        oteryn_client_ui::quick_loot::apply_destination_result(
            &mut lock(&self.0).discovery.loot,
            command,
            reply,
        );
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_quick_loot_destinations_selected(&self) {
        lock(&self.0).discovery.loot.destinations_selected = true;
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_quick_loot_destinations_response(
        &self,
        reply: &oteryn_session::GatedCommandResult,
    ) {
        self.bevy_quick_loot_managed_response(
            oteryn_session::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
            reply,
        );
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_quick_loot_managed_response(
        &self,
        command: u32,
        reply: &oteryn_session::GatedCommandResult,
    ) {
        self.quick_loot_destination_result(command, reply);
    }
}
