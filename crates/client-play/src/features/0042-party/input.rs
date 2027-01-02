use super::protocol::{poll, refresh_notice, submit};
use crate::play::{PlayLink, mailbox::lock, activity_scope::PanelRead};
use oteryn_client_ui::party::Intent;

impl PlayLink {
    pub fn party_own_character(&self, name: &str) {
        lock(&self.mailbox).party.own_character_name = name.to_owned();
    }

    pub fn party_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }

    #[cfg(bevy_shell)]
    pub fn party_poll(&self) {
        poll(&mut lock(&self.mailbox), &self.commands);
    }

    pub(in crate::play) fn party_notice_refresh(&self, now: std::time::Instant) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.party_initialized {
            refresh_notice(&mut mailbox, &self.commands, now);
        }
    }

    pub fn open_party(&self) {
        let start = {
            let mut mailbox = lock(&self.mailbox);
            let start = !mailbox.party.open;
            mailbox.party.open = true;
            mailbox.request_panel_read(PanelRead::Party, &self.commands, |mailbox, commands| {
                submit(mailbox, commands, Intent::Refresh);
            });
            start
        };
        if start {
            self.start_party_refresh();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn open_shared_party(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.party.open {
            return;
        }
        mailbox.party.open = true;
        drop(mailbox);
        self.start_party_refresh();
    }

    pub(super) fn start_party_refresh(&self) {
        // A window opened again replaces the reader of the one before it.
        let run = {
            let mut mailbox = lock(&self.mailbox);
            mailbox.party_refresh_run = mailbox.party_refresh_run.wrapping_add(1);
            mailbox.party_refresh_run
        };
        let mailbox = std::sync::Arc::downgrade(&self.mailbox);
        let commands = self.commands.downgrade();
        if std::thread::Builder::new()
            .name("party-refresh".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let (Some(mailbox), Some(commands)) = (mailbox.upgrade(), commands.upgrade())
                    else {
                        break;
                    };
                    let mut mailbox = lock(&mailbox);
                    if mailbox.party_refresh_run != run
                        || !mailbox.party.open
                        || !mailbox.party.selected
                        || commands.is_closed()
                    {
                        break;
                    }
                    if mailbox.party.pending.is_some()
                        || mailbox
                            .party
                            .received_at
                            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1))
                    {
                        continue;
                    }
                    poll(&mut mailbox, &commands);
                }
            })
            .is_err()
        {
            let mut mailbox = lock(&self.mailbox);
            mailbox.party.open = false;
            mailbox.party.feedback =
                Some(tr!("The current party view is unavailable; refresh again"));
        }
    }
}

impl crate::play::PlayView {
    /// Resolve only a currently drawn player, preserving its exact server generation.
    #[must_use]
    pub fn party_target(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<oteryn_session::EntityRef> {
        self.entities
            .iter()
            .rev()
            .find(|entry| {
                entry.kind == oteryn_session::EntityKind::Player
                    && entry.position.floor == self.floor
                    && oteryn_renderer::TileCoord::new(entry.position.x, entry.position.y) == tile
                    && Some(entry.entity.identity) != self.scene.own_identity()
            })
            .map(|entry| entry.entity)
    }
}

impl PlayLink {
    pub fn party_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
        view: &crate::play::PlayView,
        input: &mut oteryn_client_ui::party::PartyInput,
    ) -> bool {
        let actions = input.route(events);
        let mut consumed = false;
        for action in actions {
            match action {
                oteryn_client_ui::party::Action::Open => {
                    self.open_party();
                    consumed = true;
                }
                oteryn_client_ui::party::Action::Context(x, y) => {
                    let target = view
                        .click_tile(f64::from(x), f64::from(y))
                        .and_then(|tile| view.party_target(tile));
                    let Some(target) = target else {
                        continue;
                    };
                    consumed = true;
                    let _ = target;
                }
            }
        }
        consumed
    }
}

impl PlayLink {
    pub fn party_select_member(&self, row: usize) {
        let mut mailbox = lock(&self.mailbox);
        let visible = mailbox.party.list_rows();
        let selected = if let Some((handle, entry)) = visible.get(row) {
            (!entry.summon).then_some(*handle)
        } else if mailbox.party.list_hidden[0] {
            None
        } else {
            mailbox.party.state.as_ref().and_then(|state| {
                state
                    .members
                    .iter()
                    .filter(|entry| entry.list.is_empty())
                    .nth(row - visible.len())
                    .map(|entry| entry.handle)
            })
        };
        mailbox.party.selected_member = selected;
    }

    pub fn party_select_invitation(&self, row: usize) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.party.selected_invitation = mailbox
            .party
            .state
            .as_ref()
            .and_then(|state| state.invitations.get(row))
            .map(|entry| entry.handle);
    }
}

impl PlayLink {
    pub fn party_list_action(&self, action: oteryn_client_ui::party::ListAction) {
        lock(&self.mailbox).party.list_action(action);
    }
}
