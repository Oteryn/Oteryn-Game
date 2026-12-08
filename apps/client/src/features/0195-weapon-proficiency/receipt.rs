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
use oteryn_client_ui::weapon_proficiency::{WeaponProficiencyPanel, apply_result};
use oteryn_session::SessionError;
use std::{
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

const MAX_NON_DEFINITIVE_REPLIES: u8 = 3;
const MAX_NOTICES_PER_CHARACTER: usize = 8;
const MAX_RETAINED_NOTICES: usize = 128;
pub(in crate::play) type Character = ([u8; 16], String);

/// Lifecycle of a key retained for the original proficiency mutation.
///
/// | Event | Retained key |
/// | --- | --- |
/// | Mutation prepared with capability 736 | Store the original key before sending. |
/// | Admission with capability 736 | Look up the key once per admission. Retire on a decoded match, `NotFound`, or the third inconclusive reply. |
/// | Admission without capability 736 | Retire the admitted character's key. |
/// | Original reply accepted and decoded | Retire the key. |
/// | Original reply accepted but undecodable | Keep the key for receipt recovery. |
/// | Original reply refused | Retire the key. |
/// | Transport error | Keep the key for receipt recovery. |
/// | Capability refusal, command ID exhaustion, or `SessionUnusable` | Retire the key. |
/// | Logout interrupts submission before any bytes are sent | Retire the unsent key. |
/// | Configured device forget | Retire all keys once remembered sign-in is fenced. |
/// | Device forget without login configuration | Retire all keys once local opt-out is recorded, or immediately if there is no preferences store. |
/// | Game logout | Keep the key for the next admission. |
#[derive(Clone, Copy)]
struct Outstanding {
    key: [u8; 41],
    kind: u32,
    weapon: u32,
    attempts: u8,
    guidance: Option<SubmissionStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubmissionStamp(u64);

impl SubmissionStamp {
    pub(in crate::play) fn acquire(self) -> Option<impl Drop> {
        let retained = pending();
        (self.0 == device_generation(&retained)).then_some(retained)
    }
}

#[cfg(bevy_shell)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecoveryGuidance {
    generation: SubmissionStamp,
    key: [u8; 41],
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RecoveryPresentation {
    generation: SubmissionStamp,
    weapon: u32,
    // The validated lookup payload, or None when the outcome is unknown.
    outcome: Option<Arc<[u8]>>,
    key: [u8; 41],
    pub(crate) text: Arc<str>,
}

#[cfg(all(test, bevy_shell))]
impl RecoveryPresentation {
    pub(crate) fn receipt_key(&self) -> [u8; 41] {
        self.key
    }
}

#[derive(Default)]
struct Retained {
    device_generation: u64,
    keys: BTreeMap<Character, Outstanding>,
    presentations: VecDeque<(Character, RecoveryPresentation)>,
}

impl Retained {
    fn record_recovery(
        &mut self,
        character: &Character,
        outstanding: Outstanding,
        outcome: Option<&[u8]>,
        text: impl Into<Arc<str>>,
    ) {
        let generation = SubmissionStamp(device_generation(self));
        let queue = &mut self.presentations;
        queue.retain(|(owner, record)| owner != character || record.generation == generation);
        let mut notices = queue.iter().enumerate().filter(|(_, (owner, _))| owner == character);
        if notices.clone().any(|(_, (_, record))| {
            record.weapon == outstanding.weapon && record.outcome.as_deref() == outcome
        }) {
            return;
        }
        // Preserve the newest outcomes, even when older notices go unacknowledged.
        if let Some((oldest, _)) = notices.next()
            && notices.count() >= MAX_NOTICES_PER_CHARACTER - 1
        {
            queue.remove(oldest);
        }
        if queue.len() == MAX_RETAINED_NOTICES {
            queue.pop_front();
        }
        queue.push_back((
            character.clone(),
            RecoveryPresentation {
                generation,
                weapon: outstanding.weapon,
                outcome: outcome.map(Arc::from),
                key: outstanding.key,
                text: text.into(),
            },
        ));
    }

    #[cfg(any(test, bevy_shell))]
    fn presentation_index(&self, character: &Character) -> Option<usize> {
        let generation = SubmissionStamp(device_generation(self));
        self.presentations
            .iter()
            .position(|(owner, record)| owner == character && record.generation == generation)
    }

    #[cfg(any(test, bevy_shell))]
    fn presentation(&self, character: &Character) -> Option<&RecoveryPresentation> {
        self.presentation_index(character)
            .map(|index| &self.presentations[index].1)
    }

    #[cfg(bevy_shell)]
    fn acknowledge(&mut self, character: Character, observed: &RecoveryPresentation) {
        if let Some(index) = self.presentation_index(&character)
            && &self.presentations[index].1 == observed
        {
            self.presentations.remove(index);
        }
    }
}

fn unknown_outcome() -> &'static str {
    oteryn_client_ui::tr!("The server refused the proficiency action")
}

// New admissions create fresh mailboxes. Retain receipts only for this device login.
static OUTSTANDING: LazyLock<Mutex<Retained>> = LazyLock::new(|| Mutex::new(Retained::default()));

fn pending() -> MutexGuard<'static, Retained> {
    OUTSTANDING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn device_generation(retained: &Retained) -> u64 {
    #[cfg(test)]
    {
        let generation = FORGET_GENERATION.with(|counter| {
            counter.load(std::sync::atomic::Ordering::Relaxed)
        });
        retained.device_generation.wrapping_add(generation)
    }
    #[cfg(not(test))]
    {
        retained.device_generation
    }
}

pub(in crate::play) fn submission_stamp() -> SubmissionStamp {
    SubmissionStamp(device_generation(&pending()))
}

fn clear_outstanding(character: &Character, outstanding: Outstanding) -> bool {
    let mut pending = pending();
    let Entry::Occupied(entry) = pending.keys.entry(character.clone()) else {
        return false;
    };
    if entry.get().key != outstanding.key {
        return false;
    }
    entry.remove();
    true
}

#[cfg(test)]
thread_local! {
    // Share the test thread's fence with its device worker, isolated from other fixtures.
    static FORGET_GENERATION: std::sync::Arc<std::sync::atomic::AtomicU64> = std::sync::Arc::default();
    static FORGET_FIXTURE: std::cell::RefCell<Option<Character>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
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
            retained.presentations.clear();
            // Fence submissions from the forgotten device login.
            retained.device_generation = retained.device_generation.wrapping_add(1);
        }
        #[cfg(test)]
        if let Some(character) = fixture {
            generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            retained.keys.remove(&character);
            retained.presentations.retain(|(owner, _)| owner != &character);
        }
    }
}

pub(in crate::play) fn character(mailbox: &Mailbox) -> Option<Character> {
    mailbox.connection.proficiency_character.clone()
}

#[cfg(test)]
pub(in crate::play) fn recovery_presentation(
    character: &Character,
) -> Option<RecoveryPresentation> {
    pending().presentation(character).cloned()
}

fn guided_key(retained: &Retained, mailbox: &Mailbox) -> Option<Outstanding> {
    let character = mailbox.connection.proficiency_character.as_ref()?;
    let outstanding = retained.keys.get(character)?;
    (mailbox.weapon_proficiency.recovery_guidance.is_some()
        && outstanding.guidance == Some(SubmissionStamp(device_generation(retained))))
    .then_some(*outstanding)
}

fn clear_stale_guidance(retained: &Retained, mailbox: &mut Mailbox) {
    if guided_key(retained, mailbox).is_none() {
        mailbox.weapon_proficiency.recovery_guidance = None;
    }
}

pub(in crate::play) fn panel(
    link: &crate::play::PlayLink,
) -> oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel {
    let retained = pending();
    let mut mailbox = lock(&link.mailbox);
    clear_stale_guidance(&retained, &mut mailbox);
    mailbox.weapon_proficiency.clone()
}

#[cfg(all(test, bevy_shell))]
impl crate::play::PlayLink {
    pub(in crate::play) fn test_proficiency_retained_notice_keys(&self) -> Vec<[u8; 41]> {
        let Some(character) = character(&lock(&self.mailbox)) else {
            return Vec::new();
        };
        let retained = pending();
        let generation = SubmissionStamp(device_generation(&retained));
        retained.presentations.iter()
            .filter(|(owner, record)| owner == &character && record.generation == generation)
            .map(|(_, record)| record.key)
            .collect()
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub(crate) fn weapon_proficiency_presentation(
        &self,
    ) -> Option<(
        oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
        Option<RecoveryPresentation>,
        Option<RecoveryGuidance>,
    )> {
        let retained = pending();
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.weapon_proficiency.open {
            return None;
        }
        let record = mailbox
            .connection
            .proficiency_character
            .as_ref()
            .and_then(|character| retained.presentation(character))
            .cloned();
        clear_stale_guidance(&retained, &mut mailbox);
        let guidance = guided_key(&retained, &mailbox).map(|outstanding| RecoveryGuidance {
            generation: SubmissionStamp(device_generation(&retained)),
            key: outstanding.key,
        });
        Some((mailbox.weapon_proficiency.clone(), record, guidance))
    }

    pub(crate) fn weapon_proficiency_recovery_guidance_is_current(
        &self,
        observed: RecoveryGuidance,
    ) -> bool {
        let retained = pending();
        let mailbox = lock(&self.mailbox);
        mailbox.weapon_proficiency.open
            && observed.generation.0 == device_generation(&retained)
            && guided_key(&retained, &mailbox)
                .is_some_and(|outstanding| outstanding.key == observed.key)
    }

    pub(crate) fn acknowledge_weapon_proficiency_recovery(&self, observed: &RecoveryPresentation) {
        let Some(character) = character(&lock(&self.mailbox)) else {
            return;
        };
        pending().acknowledge(character, observed);
    }

    pub(crate) fn close_weapon_proficiency(
        &self,
        expected: &oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
        observed: Option<&RecoveryPresentation>,
    ) {
        let mut retained = pending();
        if self.weapon_proficiency_action_bound(expected, super::super::view::ProficiencyAction::Close)
            && let Some(observed) = observed
            && let Some(character) = character(&lock(&self.mailbox))
        {
            retained.acknowledge(character, observed);
        }
    }
}

pub(in crate::play) struct Admission {
    outbox: Outbox,
    character: Option<Character>,
    lookup_sent: Option<[u8; 41]>,
}

impl Admission {
    pub(in crate::play) fn new(outbox: &Outbox) -> Self {
        let character = character(&lock(&outbox.0));
        Self {
            outbox: outbox.clone(),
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

/// A retained key still needs a definitive outcome before another mutation can be sent.
pub(in crate::play) fn block_unresolved_mutation(
    outbox: &Outbox,
    admission: &Admission,
    command: &FeatureCommand,
    stamp: SubmissionStamp,
) -> bool {
    if !is_mutation(command) {
        return false;
    }
    let mut retained = pending();
    if stamp.0 != device_generation(&retained) {
        return false;
    }
    let blocked = admission
        .character
        .as_ref()
        .and_then(|character| retained.keys.get_mut(character));
    let blocked = if let Some(outstanding) = blocked {
        outstanding.guidance = Some(stamp);
        true
    } else {
        false
    };
    let mut mailbox = lock(&outbox.0);
    let panel = &mut mailbox.weapon_proficiency;
    panel.recovery_guidance = blocked.then(|| {
        oteryn_client_ui::tr!("A previous proficiency action is still unresolved. Log out and reconnect to check its outcome.")
    });
    if blocked {
        panel.pending = false;
        panel.clear_confirmation = None;
        panel.result = None;
    }
    blocked
}

pub(in crate::play) async fn exchange<T: Stepper>(
    session: &mut T,
    admission: &Admission,
    command: &FeatureCommand,
    stamp: SubmissionStamp,
) -> Result<GatedCommandResult, SessionError> {
    if stamp != submission_stamp() {
        return Ok(GatedCommandResult {
            command_id: 0,
            status: CommandStatus::Rejected,
            server_sequence: 0,
            payload: Vec::new(),
        });
    }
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
        .await
        .map_err(|error| match error {
            SessionError::LogoutInterrupted { .. } => SessionError::LogoutInterrupted { sent: false },
            error => error,
        })?;
    if admission.outbox.logout_pending() {
        return Err(SessionError::LogoutInterrupted { sent: false });
    }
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
            guidance: None,
        };
        let mut retained = pending();
        if stamp.0 != device_generation(&retained) {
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

    let result = session.proficiency_mutation(command, stamp).await;
    let definitive = match &result {
        Ok(reply) if accepted(reply) => apply_result(
            &mut WeaponProficiencyPanel {
                command_kind: command.kind,
                ..Default::default()
            },
            reply,
        ),
        Ok(_) => true,
        Err(error) => matches!(
            error,
            SessionError::CapabilityNotSelected { .. }
                | SessionError::CommandIdExhausted
                | SessionError::SessionUnusable
                | SessionError::LogoutInterrupted { sent: false }
        ),
    };
    if definitive {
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
        pending().keys.remove(character);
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
    if complete(outbox, character, outstanding, lookup_generation, &result) {
        return Ok(true);
    }

    let mut retained = pending();
    if lookup_generation == device_generation(&retained)
        && let Entry::Occupied(mut entry) = retained.keys.entry(character.clone())
        && entry.get().key == outstanding.key
    {
        entry.get_mut().attempts += 1;
        if entry.get().attempts == MAX_NON_DEFINITIVE_REPLIES {
            entry.remove();
            retained.record_recovery(character, outstanding, None, unknown_outcome());
            finish_recovery(outbox, outstanding, true);
            return Ok(true);
        }
    }
    lock(&outbox.0).weapon_proficiency.pending = false;
    Ok(true)
}

fn finish_recovery(outbox: &Outbox, outstanding: Outstanding, outcome_unknown: bool) {
    let mut mailbox = lock(&outbox.0);
    let panel = &mut mailbox.weapon_proficiency;
    panel.pending = false;
    panel.mutation_uncertain = false;
    panel.recovery_guidance = None;
    if outstanding.kind == COMMAND_TYPE_PROFICIENCY_SELECT_PERK {
        if outcome_unknown {
            panel.invalidate_observation();
        }
    } else if panel.weapon == outstanding.weapon {
        panel.clear_confirmation = None;
        panel.shaping = None;
        panel.revision = 0;
        panel.state_refresh_needed = panel.state_selected;
    }
}

fn complete(
    outbox: &Outbox,
    character: &Character,
    outstanding: Outstanding,
    lookup_generation: u64,
    result: &GatedCommandResult,
) -> bool {
    if !accepted(result) {
        return false;
    }
    let mut retained = pending();
    if lookup_generation != device_generation(&retained) {
        return false;
    }
    let Entry::Occupied(entry) = retained.keys.entry(character.clone()) else {
        return false;
    };
    if entry.get().key != outstanding.key {
        return false;
    }
    if result.proficiency_receipt_not_found() {
        entry.remove();
        retained.record_recovery(character, outstanding, None, unknown_outcome());
        finish_recovery(outbox, outstanding, true);
        return true;
    }
    let submission = result
        .clone()
        .into_proficiency_submission_result(&outstanding.key);
    if !accepted(&submission) {
        return false;
    }
    // A recovered reply supplies notice text. The live panel owns its selection.
    let mut historical = WeaponProficiencyPanel {
        command_kind: outstanding.kind,
        ..Default::default()
    };
    if !apply_result(&mut historical, &submission) {
        return false;
    }
    finish_recovery(outbox, outstanding, false);
    entry.remove();
    if let Some(outcome) = historical.result {
        retained.record_recovery(character, outstanding, Some(&result.payload), outcome);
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
        let character = (session, format!("duplicate-receipt-completion-{kind}"));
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
            guidance: None,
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
        let generation = submission_stamp().0;
        assert!(complete(
            &outbox,
            &character,
            outstanding,
            generation,
            &result
        ));
        let presentation = recovery_presentation(&character).ok_or("matched outcome")?;
        assert_eq!(presentation.key, outstanding.key);
        assert!(!pending().keys.contains_key(&character));
        assert!(link.weapon_proficiency_panel().result.is_none());
        assert!(!complete(
            &outbox,
            &character,
            outstanding,
            generation,
            &result
        ));
        assert!(recovery_presentation(&character) == Some(presentation));
        assert!(link.weapon_proficiency_panel().result.is_none());
    }
    Ok(())
}
