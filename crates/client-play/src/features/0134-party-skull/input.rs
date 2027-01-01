use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::party_skull::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.party_skull;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            let held = (panel.open && intent == Intent::Query).then(|| panel.feedback.clone());
            if oteryn_client_ui::party_skull::request(panel, command.kind) {
                if let Some(held) = held {
                    panel.feedback = held;
                }
                if commands.send(PlayCommand::Feature(command)).is_err() {
                    panel.failed(tr!("The session has ended"));
                } else if panel.situation_attacker
                    && intent == Intent::PvpStatus
                    && let Some(reports) = &mut mailbox.capture_pvp_reports
                {
                    reports.requested = true;
                }
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn party_skull_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.party_skull,
            field,
            value,
        );
    }
    pub fn party_skull_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn party_skull_close(&self) {
        lock(&self.mailbox).properties.party_skull.open = false;
    }
    pub fn party_skull_open(&self) {
        lock(&self.mailbox).properties.party_skull.open = true;
    }
    pub fn party_skull_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::party_skull::open_key(events) {
            return false;
        }
        self.party_skull_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::party_skull::Panel,
    field: usize,
    value: String,
) {
    if panel.pending || value.len() > 64 || value.contains('\0') {
        return;
    }
    if let Some(slot) = panel.fields.get_mut(field) {
        if *slot == value {
            return;
        }
        *slot = value;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_pvp_initialize(&self) {
        lock(&self.0).properties.party_skull.selected = true;
    }
    pub fn bevy_own_identity(&self, identity: [u8; 16]) {
        self.own_identity(Some(identity));
    }
    pub fn bevy_pvp_id_selected(&self) {
        lock(&self.0).properties.party_skull.situation_identity = true;
    }
    pub fn bevy_pvp_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        super::protocol::apply_to_mailbox(&mut lock(&self.0), command, result);
    }
    pub fn bevy_pvp_attacker_selected(&self, entities: Vec<oteryn_session::WorldSpatialEntity>) {
        self.entities(entities);
        self.bevy_pvp_id_selected();
        lock(&self.0).properties.party_skull.situation_attacker = true;
    }
}
