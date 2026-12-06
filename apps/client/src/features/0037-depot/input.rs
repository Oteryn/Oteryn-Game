use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::depot::{Intent, open_key, request_in_mode};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn depot_open_container(&self, handle: oteryn_session::ItemHandle) {
        enqueue_container(&mut lock(&self.mailbox), &self.commands, handle);
    }
    pub fn depot_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn depot_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !open_key(events) {
            return false;
        }
        self.open_depot();
        true
    }
}

pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let manual_sort = mailbox.container_manual_sort.active();
    let Some((command, slot)) = request_in_mode(&mut mailbox.depot, intent, manual_sort) else {
        return;
    };
    let cross_town = mailbox.depot.cross_town_selected
        && command.town.is_some()
        && (matches!(intent, Intent::BrowseTown(_)) || mailbox.depot.cross_town_active);
    let command = if cross_town {
        use oteryn_session::{
            CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT, DepotRequest, encode_depot_request,
        };
        let Ok(payload) = encode_depot_request(DepotRequest {
            intent: command,
            slot,
            cross_town,
        }) else {
            mailbox.depot.pending = false;
            mailbox.depot.feedback = tr!("The depot or item changed; refresh and try again");
            return;
        };
        PlayCommand::Feature(oteryn_client_runtime::raw_feature::FeatureCommand {
            capability: CAPABILITY_DEPOT_V1,
            kind: COMMAND_TYPE_DEPOT_INTENT,
            payload,
        })
    } else {
        PlayCommand::Depot(command, slot)
    };
    if commands.send(command).is_err() {
        mailbox.depot.pending = false;
        mailbox.depot.feedback = tr!("The session has ended");
    } else {
        mailbox.depot.cross_town_active = cross_town;
    }
}

pub(in crate::play) fn enqueue_container(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    handle: oteryn_session::ItemHandle,
) {
    if let Some(handle) = oteryn_client_ui::depot::request_container(&mut mailbox.depot, handle)
        && commands.send(PlayCommand::DepotContainer(handle)).is_err()
    {
        mailbox.depot.pending = false;
        mailbox.depot.feedback = tr!("The session has ended");
    }
}

#[cfg(bevy_shell)]
pub(in crate::play) fn enqueue_inbox(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    use oteryn_session::container_tree::{
        CAPABILITY_INBOX_CONTAINER_V1, COMMAND_TYPE_INBOX_CONTAINER_OPEN,
    };
    let panel = &mut mailbox.depot;
    if !panel.selected || !panel.inbox_selected || panel.pending {
        return;
    }
    let command = PlayCommand::Feature(oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: CAPABILITY_INBOX_CONTAINER_V1,
        kind: COMMAND_TYPE_INBOX_CONTAINER_OPEN,
        payload: Vec::new(),
    });
    if commands.send(command).is_ok() {
        panel.pending = true;
        panel.feedback = tr!("Waiting for server");
    } else {
        panel.feedback = tr!("The session has ended");
    }
}
