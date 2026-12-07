//! Retains the original submission key between play sessions for the same character.
use crate::play::{Outbox, Stepper, mailbox::lock};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
use oteryn_client_runtime::weapon_proficiency::{
    CAPABILITY_WEAPON_PROFICIENCY_V1, COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
};
use oteryn_client_runtime::weapon_proficiency_state::{
    CAPABILITY_WEAPON_PROFICIENCY_STATE_V1 as STATE_CAPABILITY,
    COMMAND_TYPE_WEAPON_PROFICIENCY_STATE as STATE,
};
use oteryn_session::SessionError;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Outstanding {
    key: [u8; 41],
    kind: u32,
    weapon: u32,
}

// A fresh admission creates a new mailbox, even when it admits the same character.
static OUTSTANDING: LazyLock<Mutex<BTreeMap<String, Outstanding>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

fn pending() -> MutexGuard<'static, BTreeMap<String, Outstanding>> {
    OUTSTANDING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn clear_outstanding(character: &str, outstanding: Outstanding) -> bool {
    let mut pending = pending();
    let Entry::Occupied(entry) = pending.entry(character.to_owned()) else {
        return false;
    };
    if *entry.get() != outstanding {
        return false;
    }
    entry.remove();
    true
}

pub(in crate::play) fn character(outbox: &Outbox) -> String {
    lock(&outbox.0).connection.channel_character.clone()
}

fn is_mutation(command: &FeatureCommand) -> bool {
    command.capability == CAPABILITY_WEAPON_PROFICIENCY_V1
        && GatedCommandResult::is_proficiency_mutation(command.kind)
}

fn accepted(result: &GatedCommandResult) -> bool {
    matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}

pub(in crate::play) fn handles<T: Stepper>(session: &T, command: &FeatureCommand) -> bool {
    session.feature_selected(GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY)
        && (is_mutation(command)
            || (command.capability == STATE_CAPABILITY && command.kind == STATE))
}

pub(in crate::play) async fn exchange<T: Stepper>(
    session: &mut T,
    character: &str,
    command: &FeatureCommand,
) -> Result<GatedCommandResult, SessionError> {
    if !is_mutation(command) {
        let mut result = session.feature(command).await?;
        if accepted(&result) {
            if result.proficiency_state_placement().is_some() {
                result.payload.truncate(result.payload.len() - 16);
            } else {
                result.payload.clear();
            }
        }
        return Ok(result);
    }

    let (weapon, _) = command
        .payload
        .split_at_checked(4)
        .ok_or(SessionError::SessionUnusable)?;
    let weapon = u32::from_be_bytes(
        weapon
            .try_into()
            .map_err(|_| SessionError::SessionUnusable)?,
    );
    // Observe the placement immediately before the mutation, including selections that
    // never opened shaping. A scope barrier here cancels the mutation before it is sent.
    // Session consumes consecutive IDs. This task owns the exchange, and the next
    // command after this correlated state reply is the mutation itself.
    let mut probe = session
        .feature(&FeatureCommand {
            capability: STATE_CAPABILITY,
            kind: STATE,
            payload: weapon.to_be_bytes().to_vec(),
        })
        .await?;
    let key = (|| {
        if character.is_empty() {
            return None;
        }
        let actor_placement = if accepted(&probe) {
            let (definition, placement) = probe.proficiency_state_placement()?;
            (definition == weapon).then_some(placement)?
        } else if command.kind == COMMAND_TYPE_PROFICIENCY_SELECT_PERK
            && probe.status == CommandStatus::Rejected
        {
            // Perks are available on some weapons without shaping. The negotiated
            // world-entity snapshot also names the player's current placement.
            session.own_identity()?
        } else {
            return None;
        };
        probe.next_proficiency_receipt_key(
            actor_placement,
            session.game_session_id()?,
            command.kind,
        )
    })();
    let Some(key) = key else {
        probe.status = CommandStatus::Rejected;
        probe.payload.clear();
        return Ok(probe);
    };

    let outstanding = Outstanding {
        key,
        kind: command.kind,
        weapon,
    };
    // The shell can abort the play task on disconnect while this exchange is suspended.
    pending().insert(character.to_owned(), outstanding);
    let result = session.feature(command).await;
    if result.is_ok()
        || matches!(
            result,
            Err(SessionError::CapabilityNotSelected { .. }
                | SessionError::CommandIdExhausted
                | SessionError::SessionUnusable)
        )
    {
        clear_outstanding(character, outstanding);
    }
    result
}

pub(in crate::play) async fn recover<T: Stepper>(
    session: &mut T,
    outbox: &Outbox,
    character: &str,
) -> Result<bool, SessionError> {
    let outstanding = {
        let mut outstanding = pending();
        if !session.feature_selected(GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY) {
            outstanding.remove(character);
            return Ok(true);
        }
        outstanding.get(character).copied()
    };
    let Some(outstanding) = outstanding else {
        return Ok(true);
    };

    {
        let mut mailbox = lock(&outbox.0);
        let panel = &mut mailbox.weapon_proficiency;
        if panel.pending {
            return Ok(false);
        }
        panel.pending = true;
        panel.command_kind = outstanding.kind;
        panel.weapon = outstanding.weapon;
    }

    let result = session
        .feature(&FeatureCommand {
            capability: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY,
            kind: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_COMMAND,
            payload: outstanding.key.to_vec(),
        })
        .await?;
    if !complete(outbox, character, outstanding, result) {
        lock(&outbox.0).weapon_proficiency.pending = false;
    }
    Ok(true)
}

fn complete(
    outbox: &Outbox,
    character: &str,
    outstanding: Outstanding,
    result: GatedCommandResult,
) -> bool {
    if !clear_outstanding(character, outstanding) {
        return false;
    }

    lock(&outbox.0).weapon_proficiency.mutation_uncertain = false;
    outbox.weapon_proficiency_result(&result.into_proficiency_submission_result(&outstanding.key));
    true
}

#[cfg(test)]
#[test]
fn proficiency_duplicate_receipt_completion_cannot_apply_again()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{
        GameSessionId,
        weapon_proficiency::{ModificationReply, ModificationResult},
        weapon_proficiency_receipt::{Reply, Request, Submission},
    };
    use std::num::NonZeroU64;

    let (link, _, outbox) = crate::play::play_channel();
    let mut session = [0; 16];
    session[6] = 0x70;
    session[8] = 0x80;
    let outstanding = Outstanding {
        key: Request {
            actor_placement: [42; 16],
            original_session: GameSessionId::decode(&session)?,
            original_command_id: NonZeroU64::MIN,
            submission: Submission::Modify,
        }
        .encode(),
        kind: 379,
        weapon: 258,
    };
    let character = "duplicate-receipt-completion";
    pending().insert(character.to_owned(), outstanding);
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.weapon_proficiency.pending = true;
        mailbox.weapon_proficiency.command_kind = outstanding.kind;
        mailbox.weapon_proficiency.weapon = outstanding.weapon;
    }
    let result = GatedCommandResult {
        command_id: 8,
        status: CommandStatus::Accepted,
        server_sequence: 43,
        payload: Reply::Modified(ModificationReply {
            result: ModificationResult::Accepted,
            slot: None,
        })
        .encode()
        .ok_or("modification receipt encoding")?,
    };

    assert!(complete(&outbox, character, outstanding, result.clone()));
    assert!(link.weapon_proficiency_panel().result.is_some());
    lock(&outbox.0).weapon_proficiency.result = None;
    assert!(!complete(&outbox, character, outstanding, result));
    assert!(link.weapon_proficiency_panel().result.is_none());
    Ok(())
}
