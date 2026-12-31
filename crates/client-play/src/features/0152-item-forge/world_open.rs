//! Open the retained Forge panel from an authoritative world-item use reply.
use super::super::input;
use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::{
    server_mechanic::{CommandStatus, ServerMechanicCommand},
    world_interaction::{Action, Command, Target},
};
use oteryn_session::{
    SessionError,
    forge_world_open::{
        CAPABILITY_FORGE_WORLD_OPEN_V1, COMMAND_TYPE_FORGE_WORLD_OPEN, FORGE_ITEM_TYPE_IDS, Request,
        Status,
    },
    item_forge::CAPABILITY_ITEM_FORGE_V1,
    world_map::{MapDefinition, MapOrigin},
};
use std::time::Instant;

pub(in crate::play) enum UseOutcome {
    Ordinary,
    Handled,
}

pub(in crate::play) async fn try_open(
    outbox: &Outbox,
    session: &mut impl Stepper,
    command: &Command,
) -> Result<UseOutcome, SessionError> {
    if command.action != Action::Use
        || !session.server_mechanic_selected(CAPABILITY_FORGE_WORLD_OPEN_V1)
        || !session.server_mechanic_selected(CAPABILITY_ITEM_FORGE_V1)
    {
        return Ok(UseOutcome::Ordinary);
    }
    let Some(request) = request(&lock(&outbox.0), command) else {
        return Ok(UseOutcome::Ordinary);
    };
    let reply = session
        .server_mechanic(&ServerMechanicCommand {
            capability: CAPABILITY_FORGE_WORLD_OPEN_V1,
            command_type: COMMAND_TYPE_FORGE_WORLD_OPEN,
            payload: request.encode().to_vec(),
        })
        .await;
    let preview = {
        let mut mailbox = lock(&outbox.0);
        if mailbox.world_input_blocked() {
            mailbox.world_context.pending = false;
            return reply.map(|_| UseOutcome::Handled);
        }
        let status = reply
            .as_ref()
            .ok()
            .filter(|reply| reply.status == CommandStatus::Accepted)
            .and_then(|reply| decode_status(&reply.payload));
        mailbox.world_context.pending = false;
        mailbox.bar_actions.item_cooldowns.clear();
        match status {
            Some(Status::Opened) => {
                mailbox.world_context.feedback = None;
                mailbox.world_context.feedback_at = None;
                input::open(&mut mailbox)
            }
            status => {
                let message = match status {
                    Some(Status::NotAForge) => tr!("That object is not a Forge."),
                    Some(Status::OutOfReach) => tr!("The Forge is out of reach."),
                    Some(Status::Busy) => tr!("The Forge is busy. You may try again."),
                    Some(Status::Unavailable) => tr!("The Forge is unavailable in this session."),
                    _ => match &reply {
                        Ok(reply)
                            if reply.status == CommandStatus::Rejected
                                && reply.payload.is_empty() =>
                        {
                            tr!("Server refused")
                        }
                        Ok(_) => tr!("Invalid forge reply; refresh to retry"),
                        Err(_) => tr!("Session unavailable"),
                    },
                };
                mailbox
                    .world_context
                    .set_feedback(message.into(), Instant::now());
                None
            }
        }
    };
    reply?;
    if let Some(command) = preview {
        let result = match session.feature(&command).await {
            Ok(result) => result,
            Err(error) => {
                if let SessionError::LogoutInterrupted { sent } = &error {
                    // The worker settles only the object use.
                    outbox.settle_interrupted(PlayCommand::Feature(command), *sent);
                }
                return Err(error);
            }
        };
        outbox.properties_result(&command, &result);
    }
    Ok(UseOutcome::Handled)
}

fn request(mailbox: &Mailbox, command: &Command) -> Option<Request> {
    if mailbox.world_input_blocked() {
        return None;
    }
    let selection = command.selection.as_ref()?;
    let map = mailbox.map.as_ref()?;
    let header = map.header;
    if selection.binding
        != Some((
            header.content_generation,
            header.bundle_digest,
            header.reset_epoch,
        ))
    {
        return None;
    }
    let position = selection.position;
    let x = u16::try_from(position.x).ok()?;
    let y = u16::try_from(position.y).ok()?;
    let z = u8::try_from(position.floor).ok()?;
    let tile = map.tiles.iter().find(|tile| tile.position == position)?;
    let (index, item) = tile.items.iter().enumerate().find(|(_, item)| {
        matches!(item.definition, MapDefinition::Item(_))
            && match (&command.target, item.origin) {
                (Target::Item(handle), MapOrigin::Handle(current)) => *handle == current,
                (
                    Target::Object(object),
                    MapOrigin::BaseOrdinal {
                        ordinal,
                        object_revision,
                    },
                ) => {
                    let key = (u64::from(x) << 32)
                        | (u64::from(y) << 16)
                        | (u64::from(z) << 8)
                        | u64::from(ordinal);
                    object.expected_revision == object_revision
                        && object.placement.len() == 40
                        && object.placement[..32] == header.bundle_digest
                        && object.placement[32..] == key.to_be_bytes()
                }
                _ => false,
            }
    })?;
    if !FORGE_ITEM_TYPE_IDS.contains(&item.appearance_id) {
        return None;
    }
    Some(Request {
        x,
        y,
        z,
        stack_index: u8::try_from(index).ok()?,
        item_type_id: item.appearance_id,
    })
}

fn decode_status(payload: &[u8]) -> Option<Status> {
    match payload {
        [0] => Some(Status::Opened),
        [1] => Some(Status::NotAForge),
        [2] => Some(Status::OutOfReach),
        [3] => Some(Status::Busy),
        [4] => Some(Status::Unavailable),
        _ => None,
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn forge_world_open_status_decoder_accepts_only_exact_status_bytes() {
    for status in [
        Status::Opened,
        Status::NotAForge,
        Status::OutOfReach,
        Status::Busy,
        Status::Unavailable,
    ] {
        assert_eq!(decode_status(&status.encode()), Some(status));
    }
    for unknown in 5..=u8::MAX {
        assert_eq!(decode_status(&[unknown]), None);
    }
    assert_eq!(decode_status(&[]), None);
    assert_eq!(decode_status(&[0, 0]), None);
}
