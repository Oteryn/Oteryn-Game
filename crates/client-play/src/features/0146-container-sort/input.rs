use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::container_sort::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.container_sort;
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
            if oteryn_client_ui::container_sort::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn seed_container_sort_recursive(&self, recursive: bool) {
        // The outgoing command owns its encoded fields. Reopening seeds the next request
        // even while the previous command is awaiting its acknowledgement.
        // Manual Sort Mode keeps the nested choice off.
        let mut mailbox = lock(&self.mailbox);
        let recursive = recursive && !mailbox.container_manual_sort.active();
        mailbox.properties.container_sort.fields[3] = u8::from(recursive).to_string();
    }

    pub fn container_sort_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.container_sort,
            field,
            value,
        );
    }
    pub fn container_sort_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn container_sort_open(&self) {
        lock(&self.mailbox).properties.container_sort.open = true;
    }
    pub fn container_sort_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::container_sort::open_key(events) {
            return false;
        }
        self.container_sort_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::container_sort::Panel,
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
