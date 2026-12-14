use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::house_furniture_rotation::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.house_furniture_rotation;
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
            if oteryn_client_ui::house_furniture_rotation::request(panel, command.payload.clone())
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.pending = false;
                panel.feedback = tr!("The session has ended").into();
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn house_rotation_edit(&self, value: String) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.house_furniture_rotation;
        if !panel.pending && value.len() <= 3 && value.chars().all(|ch| ch.is_ascii_digit()) {
            panel.choice = value;
        }
    }
    pub fn house_rotation_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    #[cfg(bevy_shell)]
    pub(crate) fn rotate_house_context(
        &self,
        target: &oteryn_session::world_context::world_object::WorldObjectTarget,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() {
            return false;
        }
        let panel = &mut mailbox.properties.house_furniture_rotation;
        if !panel.selected || panel.pending {
            return false;
        }
        let wire = oteryn_client_runtime::raw_feature::house_rotation::Request::Rotate(
            oteryn_client_runtime::raw_feature::house_rotation::Target::Base(target.clone()),
        );
        let Ok(command) = super::protocol::encode_request(&wire) else {
            return false;
        };
        if !oteryn_client_ui::house_furniture_rotation::request(panel, command.payload.clone()) {
            return false;
        }
        if self.commands.send(PlayCommand::Feature(command)).is_err() {
            panel.pending = false;
            panel.pending_payload.clear();
            panel.feedback = tr!("The session has ended").into();
            return false;
        }
        true
    }

    pub fn house_rotation_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::HouseRotation, &self.commands, |mailbox, commands| {
            submit(mailbox, commands, Intent::Refresh);
        });
    }
    pub fn house_rotation_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::house_furniture_rotation::open_key(events) {
            return false;
        }
        self.house_rotation_open();
        true
    }
}
