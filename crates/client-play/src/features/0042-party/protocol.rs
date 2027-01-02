use crate::play::{
    Outbox,
    mailbox::{Mailbox, lock},
    activity_scope::PanelRead,
};
use oteryn_client_runtime::party::{CommandStatus, PartyResponse, party};
use party::COMMAND_TYPE_PARTY_QUERY;
use std::time::Instant;

#[path = "registered.rs"]
mod registered;
pub(super) use registered::{poll, refresh_notice, submit};

impl Outbox {
    pub(in crate::play) fn party_initialize(&self, selected: bool, chat_selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.party_initialized = true;
        if selected {
            mailbox.party_notice_refresh.cancel_query();
        } else {
            mailbox.party_notice_refresh = Default::default();
        }
        let keep_open = mailbox.panel_read_pending(PanelRead::Party);
        let panel = &mut mailbox.party;
        panel.selected = selected;
        panel.chat_selected = chat_selected;
        panel.open &= keep_open;
        panel.pending = None;
        panel.state = None;
        panel.received_at = None;
        panel.selected_member = None;
        panel.selected_invitation = None;
        panel.outgoing_invitations.clear();
        panel.list_order.clear();
        panel.awaiting_shared_feedback = false;
        panel.server_feedback = None;
        panel.feedback = None;
        panel.refresh_feedback = None;
        mailbox.refresh_party_summons();
    }
}

impl Mailbox {
    fn with_party_roster_change(&mut self, apply: impl FnOnce(&mut Mailbox) -> bool) -> bool {
        let members = |panel: &oteryn_client_ui::party::PartyPanel| {
            panel.state.as_ref().map(|state| {
                state
                    .members
                    .iter()
                    .map(|member| member.handle)
                    .collect::<std::collections::BTreeSet<_>>()
            })
        };
        let before = members(&self.party);
        let applied = apply(self);
        if applied {
            self.refresh_party_summons();
        }
        let after = members(&self.party);
        if let (Some(old), Some(new)) = (&before, &after)
            && old != new
            && self.ui_sounds.len() < 32
        {
            self.ui_sounds.push(crate::play::UiSound::Party);
        }
        let shown: std::collections::BTreeSet<_> = self
            .analyser
            .party
            .iter()
            .map(|member| member.handle)
            .collect();
        if (self.analyser.party_pending && before != after)
            || (!shown.is_empty() && after.as_ref().is_some_and(|members| members != &shown))
        {
            self.analyser.party.clear();
            self.analyser.party_revision = self.analyser.party_revision.saturating_add(1);
            self.analyser.party_feedback = Some(tr!("Party changed; refresh party accounting"));
        }
        applied
    }

    fn apply_party_response(&mut self, response: &PartyResponse) -> bool {
        let received_at = Instant::now();
        self.with_party_roster_change(|mailbox| {
            let query = mailbox
                .party
                .pending
                .as_ref()
                .is_some_and(|command| command.kind == COMMAND_TYPE_PARTY_QUERY);
            let feedback = mailbox.party.feedback;
            let applied = mailbox.party.pending.clone().is_some_and(|command| {
                let confirmed = oteryn_client_ui::party::apply_operation(
                    &mut mailbox.party,
                    &command,
                    response,
                );
                if let Some(state) = response
                    .view
                    .as_deref()
                    .and_then(|payload| party::decode_party_result(payload).ok())
                {
                    oteryn_client_ui::party::apply_roster_state(&mut mailbox.party, state)
                } else {
                    if confirmed {
                        oteryn_client_ui::party::unavailable_roster(&mut mailbox.party);
                    }
                    false
                }
            });
            if query {
                let accepted = applied
                    && matches!(
                        response.status,
                        CommandStatus::Accepted | CommandStatus::DuplicateReplay
                    );
                let reason = mailbox.party.feedback;
                if mailbox.party_notice_refresh.automatic_pending() {
                    mailbox.party.feedback = feedback;
                }
                let exhausted = mailbox
                    .party_notice_refresh
                    .finish_query(accepted, received_at);
                if accepted {
                    mailbox.party.refresh_feedback = None;
                } else if exhausted {
                    mailbox.party.refresh_feedback = Some(lfmt!(
                        "Automatic party refresh failed. Refresh the party window to retry. {}",
                        reason.unwrap_or(tr!("The server refused the party request"))
                    ));
                }
            }
            applied
        })
    }

    fn apply_party_reconciliation(&mut self, state: party::PartyResult) {
        self.with_party_roster_change(|mailbox| {
            oteryn_client_ui::party::apply_roster_state(&mut mailbox.party, state)
        });
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "registered_fixtures.rs"]
mod registered_fixtures;
