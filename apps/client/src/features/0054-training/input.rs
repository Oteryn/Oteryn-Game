use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::training::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.training;
    if !panel.selected
        || (matches!(intent, Intent::CompareSkills | Intent::ChooseSkill(_))
            && !panel.choice_selected)
    {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    if matches!(intent, Intent::ChooseSkill(_)) && panel.skills.is_none() {
        panel.feedback = tr!("Invalid training action").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            if oteryn_client_ui::training::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    /// Keep the confirmed receipt readable after session shutdown, without owning a PlayLink.
    #[cfg(bevy_shell)]
    pub(crate) fn offline_training_confirmed(&self) -> bool {
        lock(&self.mailbox).properties.training.offline_confirmed
    }
    pub fn training_completion(&self) -> impl Fn() -> bool + Send + 'static {
        let shared = self.mailbox.clone();
        move || lock(&shared).properties.training.offline_confirmed
    }
    pub fn training_batch_label(&self, name: &str, remaining: usize) {
        lock(&self.mailbox).properties.training.batch_summary = format!(
            "Character: {name}; {remaining} remaining. Confirm offline training for each character; cancel the next login to stop the batch."
        );
    }
    pub fn training_edit(&self, field: usize, value: String) {
        edit(&mut lock(&self.mailbox).properties.training, field, value);
    }
    pub fn training_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn training_open(&self) {
        lock(&self.mailbox).properties.training.open = true;
    }
    pub fn training_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::training::open_key(events) {
            return false;
        }
        self.training_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::training::Panel,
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
