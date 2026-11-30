//! Native admitted query flow for Rest and food.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, feature_0115_mail::view::form::Form, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::rest_status::{
    CAPABILITY_REST_STATUS_V1, COMMAND_TYPE_REST_STATUS_QUERY, RestStatusPanel, open_key,
    panel_text, request,
};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn rest_status_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        enqueue(&mut mailbox.rest_status, &self.commands);
    }

    pub fn rest_status_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.rest_status.open = true;
        enqueue(&mut mailbox.rest_status, &self.commands);
        true
    }
    pub fn rest_status_panel(&self) -> RestStatusPanel {
        lock(&self.mailbox).rest_status.clone()
    }
}
fn enqueue(panel: &mut RestStatusPanel, commands: &UnboundedSender<PlayCommand>) {
    let Some(payload) = request(panel) else {
        return;
    };
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: CAPABILITY_REST_STATUS_V1,
            kind: COMMAND_TYPE_REST_STATUS_QUERY,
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
        title: tr!("Rest and stamina"),
        labels: &[],
        buttons: &["Refresh"],
        snapshot: |mailbox| {
            let panel = &mailbox.rest_status;
            let open = panel.open && !mailbox.quest_shutdown;
            let text = if open {
                panel_text(panel)
            } else {
                String::new()
            };
            (open, panel.pending, Vec::new(), text)
        },
        set_open: |mailbox, open| mailbox.rest_status.open = open,
        submit: |mailbox, commands, _, _| enqueue(&mut mailbox.rest_status, commands),
    }
}

impl Outbox {
    pub(in crate::play) fn rest_status_initialize(&self, selected: bool) {
        lock(&self.0).rest_status.selected = selected;
    }
    pub(in crate::play) fn rest_status_result(&self, result: &oteryn_session::GatedCommandResult) {
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        lock(&self.0).rest_status.finish(accepted, &result.payload);
    }
}
