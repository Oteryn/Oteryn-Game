#[path = "controller.rs"]
pub(in crate::play) mod controller;
use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn item_forge_request(&self, payload: Vec<u8>) {
        let mut mailbox = lock(&self.mailbox);
        let command = oteryn_client_ui::item_forge::command(payload);
        if let Some(command) =
            oteryn_client_ui::item_forge::request(&mut mailbox.item_forge, command)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            mailbox.item_forge.pending = false;
            mailbox.item_forge.feedback = Some(tr!("The session has ended").into());
        }
    }
    pub fn item_forge_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::item_forge::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) = open(&mut mailbox)
            && self.commands.send(PlayCommand::Feature(command)).is_err()
        {
            mailbox.item_forge.preview.pending = None;
            mailbox.item_forge.feedback = Some(tr!("The session has ended").into());
        }
        true
    }
}

pub(super) fn open(
    mailbox: &mut crate::play::mailbox::Mailbox,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    let panel = &mut mailbox.item_forge;
    // OTClient's window opens on an empty Fusion tab; an unresolved attempt keeps its choice.
    // An outcome that came while the window was closed is told now, with its own choice.
    if panel.retry.is_none() && !panel.pending && !panel.forged() {
        panel.operation = oteryn_client_runtime::cui3::item_forge::Operation::Fusion;
        panel.first_item = 0;
        panel.second_item = 0;
        panel.boost = false;
        panel.protect = false;
        if !panel.paid_feedback {
            panel.feedback = None;
            panel.resource_dialog.reset();
        }
    }
    panel.open = true;
    controller::preview_command(panel, controller::Action::Refresh)
}
