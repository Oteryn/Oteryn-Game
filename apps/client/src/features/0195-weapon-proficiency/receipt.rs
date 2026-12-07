//! Retains the original submission key between play sessions for the same character.
use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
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
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

const MAX_NON_DEFINITIVE_REPLIES: u8 = 3;
pub(in crate::play) type Character = ([u8; 16], String);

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
    notices: BTreeSet<Character>,
    outcomes: BTreeMap<Character, String>,
}

// New admissions create fresh mailboxes. Retain receipts only for this device login.
static OUTSTANDING: LazyLock<Mutex<Retained>> = LazyLock::new(|| Mutex::new(Retained::default()));

fn pending() -> MutexGuard<'static, Retained> {
    OUTSTANDING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn device_generation(retained: &Retained) -> u64 {
    #[cfg(all(test, bevy_shell))]
    {
        let generation = FORGET_GENERATION.with(|counter| {
            counter.load(std::sync::atomic::Ordering::Relaxed)
        });
        retained.device_generation.wrapping_add(generation)
    }
    #[cfg(not(all(test, bevy_shell)))]
    {
        retained.device_generation
    }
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

#[cfg(all(test, bevy_shell))]
thread_local! {
    // Share the test thread's fence with its device worker, isolated from other fixtures.
    static FORGET_GENERATION: std::sync::Arc<std::sync::atomic::AtomicU64> = std::sync::Arc::default();
    static FORGET_FIXTURE: std::cell::RefCell<Option<Character>> = const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, bevy_shell))]
pub(in crate::play) fn with_device_forget_fixture<R>(
    character: Character,
    action: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<Character>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FORGET_FIXTURE.with(|fixture| fixture.replace(self.0.take()));
        }
    }
    let _restore = Restore(FORGET_FIXTURE.with(|fixture| fixture.replace(Some(character))));
    action()
}

#[cfg(bevy_shell)]
pub(crate) fn device_receipt_retirement() -> impl FnOnce() + Send {
    #[cfg(test)]
    let fixture = FORGET_FIXTURE.with_borrow(Clone::clone);
    #[cfg(test)]
    let generation = FORGET_GENERATION.with(Clone::clone);
    move || {
        let mut retained = pending();
        #[cfg(not(test))]
        {
            retained.keys.clear();
            retained.notices.clear();
            retained.outcomes.clear();
            // Fence placement probes that started before the device was forgotten.
            retained.device_generation = retained.device_generation.wrapping_add(1);
        }
        #[cfg(test)]
        if let Some(character) = fixture {
            generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            retained.keys.remove(&character);
            retained.notices.remove(&character);
            retained.outcomes.remove(&character);
        }
    }
}

pub(in crate::play) fn character(mailbox: &Mailbox) -> Option<Character> {
    mailbox.connection.proficiency_character.clone()
}

#[cfg(any(test, bevy_shell))]
pub(in crate::play) fn notice_pending(character: &Character) -> bool {
    let retained = pending();
    retained.notices.contains(character) || retained.outcomes.contains_key(character)
}

#[cfg(bevy_shell)]
pub(in crate::play) fn take_notice(character: &Character) -> Option<&'static str> {
    pending()
        .notices
        .remove(character)
        .then_some(oteryn_client_ui::tr!(
            "The server refused the proficiency action"
        ))
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub(crate) fn weapon_proficiency_panel_for_presentation(
        &self,
    ) -> Option<oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel> {
        let mut retained = pending();
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.weapon_proficiency.open {
            return None;
        }
        if !retained.outcomes.is_empty()
            && let Some(character) = character(&mailbox)
            && let Some(outcome) = retained.outcomes.remove(&character)
        {
            mailbox.weapon_proficiency.result = Some(outcome);
        }
        Some(mailbox.weapon_proficiency.clone())
    }
}

pub(in crate::play) struct Admission {
    character: Option<Character>,
    lookup_sent: Option<[u8; 41]>,
}

impl Admission {
    pub(in crate::play) fn new(outbox: &Outbox) -> Self {
        let character = character(&lock(&outbox.0));
        Self {
            character,
            lookup_sent: None,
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
    // Snapshot before probing so a forget fences this submission even if play survives.
    let submission_generation = device_generation(&pending());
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
        if submission_generation != device_generation(&retained) {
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
    let Some(character) = admission.character.as_ref() else {
        return Ok(true);
    };
    if !session.feature_selected(GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY) {
        return Ok(true);
    }

    let (outstanding, lookup_generation) = {
        let retained = pending();
        let Some(outstanding) = retained.keys.get(character).copied() else {
            return Ok(true);
        };
        if admission.lookup_sent == Some(outstanding.key) {
            return Ok(true);
        }
        let mut mailbox = lock(&outbox.0);
        let panel = &mut mailbox.weapon_proficiency;
        if panel.pending {
            return Ok(false);
        }
        panel.pending = true;
        panel.command_kind = outstanding.kind;
        panel.weapon = outstanding.weapon;
        // A later handoff can interrupt a fresh mutation on the same admission.
        admission.lookup_sent = Some(outstanding.key);
        (outstanding, device_generation(&retained))
    };

    let result = session
        .feature(&FeatureCommand {
            capability: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY,
            kind: GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_COMMAND,
            payload: outstanding.key.to_vec(),
        })
        .await;
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            lock(&outbox.0).weapon_proficiency.pending = false;
            return Err(error);
        }
    };
    if complete(outbox, character, outstanding, &result) {
        return Ok(true);
    }

    lock(&outbox.0).weapon_proficiency.pending = false;
    let mut retained = pending();
    if lookup_generation == device_generation(&retained)
        && let Entry::Occupied(mut entry) = retained.keys.entry(character.clone())
        && entry.get().key == outstanding.key
    {
        entry.get_mut().attempts += 1;
        if entry.get().attempts == MAX_NON_DEFINITIVE_REPLIES {
            entry.remove();
            retained.notices.insert(character.clone());
            reset_observation(outbox);
        }
    }
    Ok(true)
}

fn reset_observation(outbox: &Outbox) {
    let mut mailbox = lock(&outbox.0);
    let panel = &mut mailbox.weapon_proficiency;
    panel.pending = false;
    panel.mutation_uncertain = false;
    panel.invalidate_observation();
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
        retained.notices.insert(character.clone());
        reset_observation(outbox);
        return true;
    }
    let submission = result
        .clone()
        .into_proficiency_submission_result(&outstanding.key);
    let mut outcome = None;
    if !accepted(&submission)
        || !outbox.apply_weapon_proficiency_result(&submission, |panel| {
            panel.mutation_uncertain = false;
            outcome.clone_from(&panel.result);
        })
    {
        return false;
    }
    entry.remove();
    if let Some(outcome) = outcome {
        retained.outcomes.insert(character.clone(), outcome);
    }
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
