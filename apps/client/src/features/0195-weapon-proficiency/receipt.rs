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

const MAX_LOOKUP_ADMISSIONS: u8 = 3;
type Character = ([u8; 16], String);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Outstanding {
    key: [u8; 41],
    kind: u32,
    weapon: u32,
    attempts: u8,
}

#[derive(Default)]
struct Retained {
    device_generation: u64,
    keys: BTreeMap<Character, Outstanding>,
}

// New admissions create fresh mailboxes. Retain receipts only for this device login.
static OUTSTANDING: LazyLock<Mutex<Retained>> = LazyLock::new(|| Mutex::new(Retained::default()));

fn pending() -> MutexGuard<'static, Retained> {
    OUTSTANDING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn clear_outstanding(character: &Character, outstanding: Outstanding) -> bool {
    let mut pending = pending();
    let Entry::Occupied(entry) = pending.keys.entry(character.clone()) else {
        return false;
    };
    if *entry.get() != outstanding {
        return false;
    }
    entry.remove();
    true
}

#[cfg(bevy_shell)]
pub(crate) fn clear_for_device_sign_out() {
    let mut retained = pending();
    retained.keys.clear();
    // A former play task can still be unwinding a pending placement probe.
    retained.device_generation = retained.device_generation.wrapping_add(1);
}

pub(in crate::play) struct Admission {
    character: Option<Character>,
    device_generation: u64,
    lookup_sent: bool,
    deferred_refusal: bool,
}

impl Admission {
    pub(in crate::play) fn new(outbox: &Outbox) -> Self {
        let character = {
            let mailbox = lock(&outbox.0);
            // start_play seeds this field with the admitted World, independently of Channel.
            oteryn_platform_client::native_login::parse_uuid_v7(&mailbox.properties.house.fields[0])
                .filter(|_| !mailbox.connection.channel_character.is_empty())
                .map(|world| (world, mailbox.connection.channel_character.clone()))
        };
        Self {
            character,
            device_generation: pending().device_generation,
            lookup_sent: false,
            deferred_refusal: false,
        }
    }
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
    admission: &Admission,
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
        let character = admission.character.as_ref()?;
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
        let key = probe.next_proficiency_receipt_key(
            actor_placement,
            session.game_session_id()?,
            command.kind,
        )?;
        let outstanding = Outstanding {
            key,
            kind: command.kind,
            weapon,
            attempts: 0,
        };
        let mut retained = pending();
        if admission.device_generation != retained.device_generation {
            return None;
        }
        // Preserve an unresolved submission even if the destination panel was reset.
        let Entry::Vacant(entry) = retained.keys.entry(character.clone()) else {
            return None;
        };
        entry.insert(outstanding);
        Some((character, outstanding))
    })();
    let Some((character, outstanding)) = key else {
        probe.status = CommandStatus::Rejected;
        probe.payload.clear();
        return Ok(probe);
    };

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
    admission: &mut Admission,
) -> Result<bool, SessionError> {
    if std::mem::take(&mut admission.deferred_refusal) {
        refusal(outbox);
    }
    let Some(character) = admission.character.as_ref() else {
        return Ok(true);
    };
    if admission.lookup_sent
        || !session.feature_selected(GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY)
    {
        return Ok(true);
    }

    let outstanding = {
        let mut retained = pending();
        if admission.device_generation != retained.device_generation {
            return Ok(true);
        }
        let Entry::Occupied(mut entry) = retained.keys.entry(character.clone()) else {
            return Ok(true);
        };
        if entry.get().attempts >= MAX_LOOKUP_ADMISSIONS {
            // The preceding admission may have ended before its final reply arrived.
            entry.remove();
            refusal(outbox);
            return Ok(true);
        }
        let mut mailbox = lock(&outbox.0);
        let panel = &mut mailbox.weapon_proficiency;
        if panel.pending {
            return Ok(false);
        }
        panel.pending = true;
        panel.command_kind = entry.get().kind;
        panel.weapon = entry.get().weapon;
        entry.get_mut().attempts += 1;
        admission.lookup_sent = true;
        *entry.get()
    };

    let result = session
        .feature(&FeatureCommand {
            capability: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY,
            kind: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_COMMAND,
            payload: outstanding.key.to_vec(),
        })
        .await;
    let result = match result {
        Ok(result) if complete(outbox, character, outstanding, &result) => return Ok(true),
        Ok(_) => Ok(true),
        Err(error) => Err(error),
    };

    lock(&outbox.0).weapon_proficiency.pending = false;
    if outstanding.attempts == MAX_LOOKUP_ADMISSIONS && clear_outstanding(character, outstanding) {
        if matches!(
            result,
            Err(SessionError::ScopeChanged | SessionError::ActivityScopeChanged)
        ) {
            admission.deferred_refusal = true;
        } else {
            refusal(outbox);
        }
    }
    result
}

fn refusal(outbox: &Outbox) {
    let mut mailbox = lock(&outbox.0);
    let panel = &mut mailbox.weapon_proficiency;
    panel.pending = false;
    panel.mutation_uncertain = false;
    panel.invalidate_observation();
    panel.feedback = Some(oteryn_client_ui::tr!(
        "The server refused the proficiency action"
    ));
}

fn complete(
    outbox: &Outbox,
    character: &Character,
    outstanding: Outstanding,
    result: &GatedCommandResult,
) -> bool {
    if !accepted(result) {
        return false;
    }
    let mut retained = pending();
    let Entry::Occupied(entry) = retained.keys.entry(character.clone()) else {
        return false;
    };
    if entry.get().key != outstanding.key {
        return false;
    }
    if result.proficiency_receipt_not_found() {
        entry.remove();
        refusal(outbox);
        return true;
    }
    let submission = result
        .clone()
        .into_proficiency_submission_result(&outstanding.key);
    if !accepted(&submission) || !outbox.apply_weapon_proficiency_result(&submission) {
        return false;
    }
    entry.remove();
    lock(&outbox.0).weapon_proficiency.mutation_uncertain = false;
    true
}

#[cfg(test)]
#[test]
fn proficiency_matching_receipt_completes_once_for_each_submission_kind()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{
        GameSessionId,
        weapon_proficiency::{
            ModificationReply, ModificationResult, SelectPerkReply, SelectPerkResult,
        },
        weapon_proficiency_receipt::{Reply, Request, Submission},
    };
    use std::num::NonZeroU64;

    let mut session = [0; 16];
    session[6] = 0x70;
    session[8] = 0x80;
    let character = (session, "duplicate-receipt-completion".into());
    for (submission, kind, reply) in [
        (
            Submission::Select,
            378,
            Reply::Selected(SelectPerkReply {
                result: SelectPerkResult::Accepted,
                selections: vec![Some(0)],
            }),
        ),
        (
            Submission::Modify,
            379,
            Reply::Modified(ModificationReply {
                result: ModificationResult::Accepted,
                slot: None,
            }),
        ),
    ] {
        let (link, _, outbox) = crate::play::play_channel();
        let outstanding = Outstanding {
            key: Request {
                actor_placement: [42; 16],
                original_session: GameSessionId::decode(&session)?,
                original_command_id: NonZeroU64::MIN,
                submission,
            }
            .encode(),
            kind,
            weapon: 258,
            attempts: 1,
        };
        pending().keys.insert(character.clone(), outstanding);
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
            payload: reply.encode().ok_or("receipt encoding")?,
        };
        assert!(complete(&outbox, &character, outstanding, &result));
        assert!(link.weapon_proficiency_panel().result.is_some());
        assert!(!pending().keys.contains_key(&character));
        lock(&outbox.0).weapon_proficiency.result = None;
        assert!(!complete(&outbox, &character, outstanding, &result));
        assert!(link.weapon_proficiency_panel().result.is_none());
    }
    Ok(())
}
