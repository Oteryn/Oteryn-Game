#[path = "input/configuration.rs"]
pub(in crate::play) mod configuration;
use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::hireling_management::{Intent, Panel, request};
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn hireling_management_request(&self, intent: Intent) {
        submit(
            &mut lock(&self.mailbox).hireling_management,
            &self.commands,
            intent,
        );
    }
}

pub(in crate::play) fn submit(
    panel: &mut Panel,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if let Some(command) = request(panel, intent)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        panel.pending = None;
        panel.projection_target = None;
        panel.feedback = Some(tr!("The session has ended"));
    }
}
