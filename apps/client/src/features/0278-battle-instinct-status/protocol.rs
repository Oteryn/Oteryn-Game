//! Native admitted query flow for Battle Instinct.
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, feature_0115_mail::view::form::Form, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::battle_instinct_status::{
    BattleInstinctStatusPanel, CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
    COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY, open_key, panel_text, request,
};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn battle_instinct_status_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        enqueue(&mut mailbox.battle_instinct_status, &self.commands);
    }

    pub fn battle_instinct_status_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.battle_instinct_status.open = true;
        enqueue(&mut mailbox.battle_instinct_status, &self.commands);
        true
    }
    pub fn battle_instinct_status_panel(&self) -> BattleInstinctStatusPanel {
        lock(&self.mailbox).battle_instinct_status.clone()
    }
}
fn enqueue(panel: &mut BattleInstinctStatusPanel, commands: &UnboundedSender<PlayCommand>) {
    let Some(payload) = request(panel) else {
        return;
    };
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            kind: COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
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
        title: tr!("Battle Instinct — Ctrl+Alt+Shift+B"),
        labels: &[],
        buttons: &["Refresh"],
        snapshot: |mailbox| {
            let panel = &mailbox.battle_instinct_status;
            let open = panel.open && !mailbox.quest_shutdown;
            let text = if open {
                panel_text(panel)
            } else {
                String::new()
            };
            (open, panel.pending, Vec::new(), text)
        },
        set_open: |mailbox, open| mailbox.battle_instinct_status.open = open,
        submit: |mailbox, commands, _, _| enqueue(&mut mailbox.battle_instinct_status, commands),
    }
}

impl Outbox {
    pub(in crate::play) fn battle_instinct_status_initialize(&self, selected: bool) {
        lock(&self.0).battle_instinct_status.selected = selected;
    }
    pub(in crate::play) fn battle_instinct_status_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        lock(&self.0)
            .battle_instinct_status
            .finish(accepted, &result.payload);
    }
}
