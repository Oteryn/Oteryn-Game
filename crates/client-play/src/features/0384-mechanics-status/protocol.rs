//! Native admitted query flow for Character effects.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, feature_0115_mail::view::form::Form, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::mechanics_status::{
    CAPABILITY_MECHANICS_STATUS_V1, COMMAND_TYPE_MECHANICS_STATUS_QUERY, MechanicsStatusPanel,
    open_key, panel_text, request,
};
use oteryn_input_actions::NormalizedInputEvent;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn mechanics_status_clock(&self) -> Option<(u64, Instant)> {
        let mailbox = lock(&self.mailbox);
        let status = &mailbox.mechanics_status;
        Some((
            status.snapshot.as_ref()?.observed_unix_ms.try_into().ok()?,
            status.received_at?,
        ))
    }

    pub fn mechanics_status_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        // The HUD and open form share the same cadence and pending request.
        if mailbox.shared_frontend
            && mailbox.mechanics_status.open
            && !refresh_due(&mailbox.mechanics_status)
        {
            return;
        }
        enqueue(&mut mailbox.mechanics_status, &self.commands);
    }

    pub fn mechanics_status_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.mechanics_status.open = true;
        enqueue(&mut mailbox.mechanics_status, &self.commands);
        true
    }
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn mechanics_status_panel(&self) -> MechanicsStatusPanel {
        lock(&self.mailbox).mechanics_status.clone()
    }
}
fn enqueue(panel: &mut MechanicsStatusPanel, commands: &UnboundedSender<PlayCommand>) {
    let Some(payload) = request(panel) else {
        return;
    };
    panel.last_query = Some(Instant::now());
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: CAPABILITY_MECHANICS_STATUS_V1,
            kind: COMMAND_TYPE_MECHANICS_STATUS_QUERY,
            payload,
        }))
        .is_err()
    {
        panel.pending = false;
        panel.error = Some(tr!("Session ended"));
    }
}

pub(in crate::play) fn form(_link: &PlayLink) -> Form {
    Form {
        title: tr!("Character effects — Ctrl+Alt+Shift+U"),
        labels: &[],
        buttons: &["Refresh"],
        snapshot: |mailbox| {
            let panel = &mailbox.mechanics_status;
            let open = panel.open && !mailbox.quest_shutdown;
            let text = if open {
                panel_text(panel)
            } else {
                String::new()
            };
            (open, panel.pending, Vec::new(), text)
        },
        set_open: |mailbox, open| mailbox.mechanics_status.open = open,
        submit: |mailbox, commands, _, _| enqueue(&mut mailbox.mechanics_status, commands),
    }
}

fn refresh_due(panel: &MechanicsStatusPanel) -> bool {
    panel
        .last_query
        .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
}

pub(in crate::play) fn tick(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    let panel = &mut mailbox.mechanics_status;
    if refresh_due(panel) {
        enqueue(panel, commands);
    }
}

impl Outbox {
    pub(in crate::play) fn mechanics_status_initialize(&self, selected: bool) {
        lock(&self.0).mechanics_status.selected = selected;
    }
    pub(in crate::play) fn mechanics_status_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        lock(&self.0)
            .mechanics_status
            .finish(accepted, &result.payload);
    }
}

// Publish the same view models read by the Bevy HUD without a network peer.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl PlayLink {
    pub fn bevy_status_fixture(
        &self,
        conditions: oteryn_client_ui::condition_status::ConditionStatusPanel,
        rest: oteryn_client_ui::rest_status::RestStatusPanel,
        battle: oteryn_client_ui::battle_instinct_status::BattleInstinctStatusPanel,
        mechanics: oteryn_client_ui::mechanics_status::MechanicsStatusPanel,
    ) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.condition_status = conditions;
        mailbox.rest_status = rest;
        mailbox.battle_instinct_status = battle;
        mailbox.mechanics_status = mechanics;
    }
}
