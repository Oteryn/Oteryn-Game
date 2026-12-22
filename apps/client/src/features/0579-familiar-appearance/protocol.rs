//! Familiar requests use the existing sequenced session command channel.
#[cfg(bevy_shell)]
use crate::{
    combat_input::PlayCommand,
    play::PlayLink,
};
use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::{CommandStatus, GatedCommandResult};
use oteryn_session::familiar::{self, Change, View};

pub(crate) const CAPABILITY: u32 = familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1;

#[derive(Debug, Default)]
pub(in crate::play) struct Exchange {
    pub(in crate::play) selected: bool,
    pending: Option<u32>,
    reply: Option<Result<View, &'static str>>,
}

impl Exchange {
    /// The request was dropped unanswered; the window that waits for it can ask again.
    pub(in crate::play) fn request_dropped(&mut self) {
        if self.pending.take().is_some() {
            self.reply = Some(Err("Owned familiars are unavailable"));
        }
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn familiar_selected(&self) -> bool {
        lock(&self.mailbox).familiar_appearance.selected
    }

    pub(crate) fn familiar_request(&self, change: Option<Change>) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.properties.appearance.open
            || mailbox.scope_pending
            || !mailbox.familiar_appearance.selected
            || mailbox.familiar_appearance.pending.is_some()
        {
            return false;
        }

        let (kind, payload) = if let Some(mut change) = change {
            if let Some(catalogue) = &mailbox.properties.appearance.catalogue {
                change.root_revision = change.root_revision.max(catalogue.root_revision);
            }
            let Ok(payload) = serde_json::to_vec(&change) else {
                return false;
            };
            (familiar::CHANGE, payload)
        } else {
            (familiar::QUERY, Vec::new())
        };
        let exchange = &mut mailbox.familiar_appearance;
        if self
            .commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: CAPABILITY,
                kind,
                payload,
            }))
            .is_err()
        {
            exchange.selected = false;
            return false;
        }
        exchange.pending = Some(kind);
        exchange.reply = None;
        true
    }

    pub(crate) fn familiar_reply(&self) -> Option<Result<View, &'static str>> {
        lock(&self.mailbox).familiar_appearance.reply.take()
    }
}

impl Outbox {
    pub(in crate::play) fn familiar_result(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        if mailbox.familiar_appearance.pending != Some(command.kind) {
            return;
        }
        let reply = decode_reply(command, result);
        if let Ok(view) = &reply
            && let Some(catalogue) = &mut mailbox.properties.appearance.catalogue
        {
            // The familiar and outfit writes share the character's root revision.
            // The outfit command still sends its own confirmed selection as its prior.
            catalogue.root_revision = catalogue.root_revision.max(view.root_revision);
        }
        mailbox.familiar_appearance.pending = None;
        mailbox.familiar_appearance.reply = Some(reply);
    }
}

fn decode_reply(
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> Result<View, &'static str> {
    if result.status != CommandStatus::Accepted {
        return Err(if command.kind == familiar::CHANGE {
            "The server refused the familiar change"
        } else {
            "Owned familiars are unavailable"
        });
    }
    let invalid = "Invalid familiar appearance reply";
    if result.payload.len() > familiar::MAX_VIEW_BYTES {
        return Err(invalid);
    }
    let view: View = serde_json::from_slice(&result.payload).map_err(|_| invalid)?;
    view.encode().ok_or(invalid)?;
    if command.kind == familiar::CHANGE {
        let change = Change::decode(&command.payload).ok_or(invalid)?;
        if view.root_revision < change.root_revision
            || view
                .selected
                .as_ref()
                .is_none_or(|choice| choice.key != change.key)
        {
            return Err(invalid);
        }
    }
    Ok(view)
}
