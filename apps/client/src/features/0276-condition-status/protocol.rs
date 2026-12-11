//! Native admitted query flow for Conditions.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, feature_0115_mail::view::form::Form, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::condition_status::{
    CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatusPanel,
    open_key, panel_text, request,
};
use oteryn_input_actions::NormalizedInputEvent;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn condition_status_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        // The HUD and open form share the same cadence and pending request.
        if mailbox.shared_frontend
            && mailbox.condition_status.open
            && !refresh_due(&mailbox.condition_status)
        {
            return;
        }
        enqueue(&mut mailbox.condition_status, &self.commands);
    }

    pub fn condition_status_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.condition_status.open = true;
        enqueue(&mut mailbox.condition_status, &self.commands);
        true
    }
    pub fn condition_status_panel(&self) -> ConditionStatusPanel {
        lock(&self.mailbox).condition_status.clone()
    }
}
fn enqueue(panel: &mut ConditionStatusPanel, commands: &UnboundedSender<PlayCommand>) {
    let Some(payload) = request(panel) else {
        return;
    };
    panel.last_query = Some(Instant::now());
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: CAPABILITY_CONDITION_STATUS_V1,
            kind: COMMAND_TYPE_CONDITION_STATUS_QUERY,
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
        title: tr!("Conditions — Ctrl+Alt+Shift+C"),
        labels: &[],
        buttons: &["Refresh"],
        snapshot: |mailbox| {
            let panel = &mailbox.condition_status;
            let open = panel.open && !mailbox.quest_shutdown;
            let text = if open {
                panel_text(panel)
            } else {
                String::new()
            };
            (open, panel.pending, Vec::new(), text)
        },
        set_open: |mailbox, open| mailbox.condition_status.open = open,
        submit: |mailbox, commands, _, _| enqueue(&mut mailbox.condition_status, commands),
    }
}

fn refresh_due(panel: &ConditionStatusPanel) -> bool {
    panel
        .last_query
        .is_none_or(|last| last.elapsed() >= Duration::from_secs(1))
}

pub(in crate::play) fn tick(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    let panel = &mut mailbox.condition_status;
    if refresh_due(panel) {
        enqueue(panel, commands);
    }
}

impl Outbox {
    pub(in crate::play) fn condition_status_initialize(&self, selected: bool) {
        lock(&self.0).condition_status.selected = selected;
    }
    pub(in crate::play) fn condition_status_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        lock(&self.0)
            .condition_status
            .finish(accepted, &result.payload);
    }
}

#[cfg(all(test, bevy_shell))]
#[path = "tests/support.rs"]
pub(crate) mod test_support;
