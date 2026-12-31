use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::character_info::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let command = super::protocol::command(&mailbox.properties.character_info, intent);
    send(mailbox, commands, command);
}
fn send(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: Result<FeatureCommand, String>,
) {
    let panel = &mut mailbox.properties.character_info;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match command {
        Ok(command) => {
            if oteryn_client_ui::character_info::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
/// Reads the player's own titles; the fields belong to the character information window.
fn request_own_title(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    if !mailbox.properties.character_info.pending {
        refresh_titles(mailbox, commands);
    }
}
pub(super) fn refresh_titles(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    let command = super::protocol::own_titles().map(super::protocol::sent);
    send(mailbox, commands, command);
}

impl PlayLink {
    pub fn character_info_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.character_info,
            field,
            value,
        );
    }
    pub fn character_info_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn character_info_open(&self) {
        lock(&self.mailbox).properties.character_info.open = true;
    }
    #[cfg(bevy_shell)]
    pub fn request_own_character_title(&self) {
        request_own_title(&mut lock(&self.mailbox), &self.commands);
    }
    /// Reads the loaded titles again without touching what the windows last told the player.
    #[cfg(bevy_shell)]
    pub fn refresh_own_character_titles(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.properties.character_info;
        if panel.pending {
            return;
        }
        let feedback = panel.feedback.clone();
        request_own_title(&mut mailbox, &self.commands);
        let panel = &mut mailbox.properties.character_info;
        if panel.pending {
            panel.refreshing = true;
            panel.feedback = feedback;
        }
    }
    pub fn character_titles_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::CharacterTitles, &self.commands, |mailbox, commands| {
            request_own_title(mailbox, commands);
        });
    }
    pub fn character_info_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::character_info::titles_key(events) {
            self.character_titles_open();
            return true;
        }
        if !oteryn_client_ui::character_info::open_key(events) {
            return false;
        }
        self.character_info_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::character_info::Panel,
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
