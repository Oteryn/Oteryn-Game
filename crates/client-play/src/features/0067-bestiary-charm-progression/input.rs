#[path = "input/catalogue.rs"]
pub(in crate::play) mod catalogue;
#[path = "input/charm_browser.rs"]
pub(in crate::play) mod charm_browser;
#[path = "input/selector.rs"]
pub(in crate::play) mod selector;
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::charm_progression::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.charm_progression;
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
            // The answer of this request replaces the notice of an older screenshot refresh.
            panel.capture_feedback = None;
            if oteryn_client_ui::charm_progression::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn charm_progression_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.charm_progression,
            field,
            value,
        );
    }
    pub fn charm_progression_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub(crate) fn capture_bestiary_stages(
        &self,
    ) -> Option<oteryn_client_ui::charm_progression::BestiaryStages> {
        lock(&self.mailbox)
            .properties
            .charm_progression
            .capture_stages
            .clone()
    }
    pub(crate) fn invalidate_capture_bestiary(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        panel.capture_stages = None;
        panel.capture_feedback = None;
        panel.discard_capture = panel.capture_pending;
    }
    pub fn refresh_capture_bestiary(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        if panel.selected
            && !panel.pending
            && !panel.capture_pending
            && let Ok(query) = super::protocol::command(panel, Intent::Query)
        {
            panel.capture_pending = self.commands.send(PlayCommand::Feature(query)).is_ok();
            return panel.capture_pending;
        }
        false
    }
    pub fn bestiary_close(&self) {
        lock(&self.mailbox).properties.charm_progression.open = false;
    }
    pub fn charm_progression_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        panel.open = true;
        // A window opened again asks again for a creature list the server refused.
        panel.catalogue.index_refusals = 0;
    }
    pub fn charm_progression_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::charm_progression::open_key(events) {
            return false;
        }
        self.charm_progression_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::charm_progression::Panel,
    field: usize,
    value: String,
) {
    if panel.pending || value.len() > 7996 || value.contains('\0') {
        return;
    }
    let value = oteryn_client_ui::charm_progression::charm_browser::resolve(panel, field, &value)
        .unwrap_or(value);
    if let Some(slot) = panel.fields.get_mut(field) {
        if *slot == value {
            return;
        }
        *slot = value;
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_bestiary_initialize(&self) {
        lock(&self.0).properties.charm_progression.selected = true;
    }
    pub fn bevy_bestiary_result(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        result: &oteryn_client_runtime::raw_feature::GatedCommandResult,
    ) {
        self.properties_result(command, result);
    }
}
