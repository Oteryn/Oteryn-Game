use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::animus_mastery::{AnimusPanel, Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use oteryn_session::animus_mastery as wire;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn animus_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox).animus, &self.commands, intent);
    }

    pub fn animus_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::animus_mastery::open_key(events) {
            return false;
        }
        self.animus_request(Intent::Refresh);
        lock(&self.mailbox).animus.open = true;
        true
    }
}

pub(super) fn submit(
    panel: &mut AnimusPanel,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let Some(payload) = request(panel, intent) else {
        return;
    };
    let command = if panel.xp_selected {
        PlayCommand::Feature(FeatureCommand {
            capability: wire::CAPABILITY_ANIMUS_MASTERY_XP_V1,
            kind: wire::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
            payload,
        })
    } else {
        PlayCommand::Animus(payload)
    };
    if commands.send(command).is_err() {
        panel.pending = None;
        panel.error = Some(tr!("Session ended"));
    }
}
