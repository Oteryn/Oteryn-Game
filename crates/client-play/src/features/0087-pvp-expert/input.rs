use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::pvp_expert::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let battle_pending = mailbox.battle.pending;
    let panel = &mut mailbox.properties.pvp_expert;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending || battle_pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            if oteryn_client_ui::pvp_expert::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    /// The modes of a request that waits for its answer; its fields stay as they were sent.
    pub(in crate::play) fn pending_pvp_modes(&self) -> Option<oteryn_session::FightModes> {
        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.properties.pvp_expert;
        let command = panel
            .pending
            .then(|| super::protocol::command(panel, Intent::Apply).ok())
            .flatten()?;
        oteryn_client_runtime::pvp_expert::decode_expert_fight_modes(&command.payload)
            .ok()
            .map(|sent| sent.modes)
    }
    pub fn pvp_expert_edit(&self, field: usize, value: String) {
        edit(&mut lock(&self.mailbox).properties.pvp_expert, field, value);
    }
    pub fn pvp_expert_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn pvp_expert_open(&self) {
        lock(&self.mailbox).properties.pvp_expert.open = true;
    }
    pub fn pvp_expert_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::pvp_expert::open_key(events) {
            return false;
        }
        self.pvp_expert_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::pvp_expert::Panel,
    field: usize,
    value: String,
) {
    if panel.pending || value.len() > 7996 || value.contains('\0') {
        return;
    }
    if let Some(slot) = panel.fields.get_mut(field) {
        if *slot == value {
            return;
        }
        *slot = value;
    }
}
