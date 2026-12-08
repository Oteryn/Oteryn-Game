#[path = "input/atlas.rs"]
pub(in crate::play) mod atlas;
#[path = "input/raid_warnings.rs"]
mod raid_warnings;
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::cyclopedia_map::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.cyclopedia_map;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending || panel.speed_pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            if intent == Intent::Donate {
                panel.speed_bonus = None;
                panel.speed_unavailable = false;
            }
            if oteryn_client_ui::cyclopedia_map::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            } else if matches!(
                intent,
                Intent::Query | Intent::Start | Intent::Shuffle | Intent::Find | Intent::Atlas
            ) {
                panel.speed_pending = true;
                panel.speed_bonus = None;
                panel.speed_unavailable = false;
                if commands.send(PlayCommand::Feature(oteryn_client_runtime::raw_feature::FeatureCommand {
                    capability: 57,
                    kind: oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY,
                    payload: Vec::new(),
                })).is_err() {
                    panel.speed_pending = false;
                    panel.failed(tr!("The session has ended"));
                }
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn cyclopedia_map_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.cyclopedia_map,
            field,
            value,
        );
    }
    pub fn cyclopedia_map_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    #[cfg(bevy_shell)]
    pub(crate) fn cyclopedia_map_atlas_next(&self, displayed: &oteryn_client_ui::cyclopedia_map::Panel) {
        let mut mailbox = lock(&self.mailbox);
        let live = &mailbox.properties.cyclopedia_map;
        let shown = displayed.region_atlas.as_ref().and_then(|page| page.next);
        if !mailbox.world_input_blocked() && !mailbox.scope_initialize && !mailbox.activity_reset_commands
            && live.geometry.open
            && shown.is_some()
            && live.region_atlas.as_ref().and_then(|page| page.next) == shown
        {
            submit(&mut mailbox, &self.commands, Intent::AtlasNext);
        }
    }

    /// Shows the previous or next floor of the confirmed exploration result and region atlas.
    pub fn cyclopedia_map_floor(&self, previous: bool) {
        lock(&self.mailbox)
            .properties
            .cyclopedia_map
            .select_floor(previous);
    }
    pub fn cyclopedia_map_open(&self) {
        lock(&self.mailbox).properties.cyclopedia_map.open = true;
    }
    pub fn cyclopedia_map_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::cyclopedia_map::open_key(events) {
            return false;
        }
        self.cyclopedia_map_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::cyclopedia_map::Panel,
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

#[cfg(test)]
#[path = "input/tests/atlas.rs"]
mod atlas_tests;
