//! Retains the original submission key between play sessions for the same character.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use crate::play::Stepper;
use crate::play::{
    Outbox,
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
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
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
#[derive(Clone, Copy, Debug)]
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
pub struct RecoveryGuidance {
    generation: SubmissionStamp,
    key: [u8; 41],
}

#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryPresentation {
    generation: SubmissionStamp,
    weapon: u32,
    // The validated lookup payload, or None when the outcome is unknown.
    outcome: Option<Arc<[u8]>>,
    key: [u8; 41],
    pub text: Arc<str>,
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl RecoveryPresentation {
    pub fn receipt_key(&self) -> [u8; 41] {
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
        let mut notices = queue
            .iter()
            .enumerate()
            .filter(|(_, (owner, _))| owner == character);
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

    #[cfg(any(test, feature = "test-support", bevy_shell))]
    fn presentation_index(&self, character: &Character) -> Option<usize> {
        let generation = SubmissionStamp(device_generation(self));
        self.presentations
            .iter()
            .position(|(owner, record)| owner == character && record.generation == generation)
    }

    #[cfg(any(test, feature = "test-support", bevy_shell))]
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
    #[cfg(any(test, feature = "test-support"))]
    {
        let generation =
            FORGET_GENERATION.with(|counter| counter.load(std::sync::atomic::Ordering::Relaxed));
        retained.device_generation.wrapping_add(generation)
    }
    #[cfg(not(any(test, feature = "test-support")))]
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

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // Share the test thread's fence with its device worker, isolated from other fixtures.
    static FORGET_GENERATION: std::sync::Arc<std::sync::atomic::AtomicU64> = std::sync::Arc::default();
    static FORGET_FIXTURE: std::cell::RefCell<Option<Character>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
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

pub fn device_receipt_retirement() -> impl FnOnce() + Send {
    #[cfg(any(test, feature = "test-support"))]
    let fixture = FORGET_FIXTURE.with_borrow(Clone::clone);
    #[cfg(any(test, feature = "test-support"))]
    let generation = FORGET_GENERATION.with(Clone::clone);
    move || {
        let mut retained = pending();
        #[cfg(not(any(test, feature = "test-support")))]
        {
            retained.keys.clear();
            retained.presentations.clear();
            // Fence submissions from the forgotten device login.
            retained.device_generation = retained.device_generation.wrapping_add(1);
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(character) = fixture {
            generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            retained.keys.remove(&character);
            retained
                .presentations
                .retain(|(owner, _)| owner != &character);
        }
    }
}

pub(in crate::play) fn character(mailbox: &Mailbox) -> Option<Character> {
    mailbox.connection.proficiency_character.clone()
}

#[cfg(any(test, feature = "test-support"))]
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
    let mut mailbox = lock(&link.mailbox);
    let retained = pending();
    clear_stale_guidance(&retained, &mut mailbox);
    mailbox.weapon_proficiency.clone()
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::PlayLink {
    pub(in crate::play) fn test_proficiency_retained_notice_keys(&self) -> Vec<[u8; 41]> {
        let Some(character) = character(&lock(&self.mailbox)) else {
            return Vec::new();
        };
        let retained = pending();
        let generation = SubmissionStamp(device_generation(&retained));
        retained
            .presentations
            .iter()
            .filter(|(owner, record)| owner == &character && record.generation == generation)
            .map(|(_, record)| record.key)
            .collect()
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub fn weapon_proficiency_presentation(
        &self,
    ) -> Option<(
        oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
        Option<RecoveryPresentation>,
        Option<RecoveryGuidance>,
    )> {
        let mut mailbox = lock(&self.mailbox);
        let retained = pending();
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

    pub fn weapon_proficiency_recovery_guidance_is_current(
        &self,
        observed: RecoveryGuidance,
    ) -> bool {
        let mailbox = lock(&self.mailbox);
        let retained = pending();
        mailbox.weapon_proficiency.open
            && observed.generation.0 == device_generation(&retained)
            && guided_key(&retained, &mailbox)
                .is_some_and(|outstanding| outstanding.key == observed.key)
    }

    pub fn acknowledge_weapon_proficiency_recovery(&self, observed: &RecoveryPresentation) {
        let Some(character) = character(&lock(&self.mailbox)) else {
            return;
        };
        pending().acknowledge(character, observed);
    }

    pub fn close_weapon_proficiency(
        &self,
        expected: &oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
        observed: Option<&RecoveryPresentation>,
    ) {
        if self
            .weapon_proficiency_action_bound(expected, super::super::view::ProficiencyAction::Close)
            && let Some(observed) = observed
            && let Some(character) = character(&lock(&self.mailbox))
        {
            pending().acknowledge(character, observed);
        }
    }
}

#[path = "registered.rs"]
pub(in crate::play) mod registered;

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub(in crate::play) struct Admission {
    outbox: Outbox,
    registry: registered::RecoveryAdmission,
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Admission {
    pub(in crate::play) fn new(outbox: &Outbox) -> Self {
        Self {
            outbox: outbox.clone(),
            registry: registered::RecoveryAdmission::new(outbox),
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

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
fn fixture_selection(session: &impl Stepper, outbox: &Outbox) {
    let mut mailbox = lock(&outbox.0);
    mailbox.connection.proficiency_receipts_selected =
        session.feature_selected(GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY);
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub(in crate::play) async fn exchange(
    session: &mut impl Stepper,
    admission: &Admission,
    command: &FeatureCommand,
    stamp: SubmissionStamp,
) -> Result<GatedCommandResult, SessionError> {
    use crate::play::mailbox::logout::ExchangeReply;
    let outbox = &admission.outbox;
    fixture_selection(session, outbox);
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.scope_session = session.game_session_id().or(mailbox.scope_session);
        mailbox.own_identity(session.own_identity());
    }
    outbox.register_raw_proficiency(command.clone(), stamp);
    let Some(mut attempt) = outbox.next_registered_exchange() else {
        return Ok(GatedCommandResult {
            command_id: 0,
            status: CommandStatus::Rejected,
            server_sequence: 0,
            payload: Vec::new(),
        });
    };
    loop {
        let reply = session
            .feature_exchange(
                match &attempt.command {
                    crate::play::mailbox::logout::ExchangeCommand::Feature(command) => command,
                    _ => return Err(SessionError::SessionUnusable),
                },
                attempt.stamp,
                &attempt.progress,
            )
            .await;
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                outbox.hold_registered_reply(attempt.id, Err(error))?;
                return Err(SessionError::SessionUnusable);
            }
        };
        outbox.hold_registered_reply(attempt.id, Ok(ExchangeReply::Feature(reply.clone())))?;
        let (_, next) = outbox.publish_exchange_reply_and_next(attempt.id);
        if let Some(next) = next {
            attempt = next;
        } else {
            return Ok(reply);
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub(in crate::play) async fn recover(
    session: &mut impl Stepper,
    outbox: &Outbox,
    admission: &mut Admission,
) -> Result<bool, SessionError> {
    fixture_selection(session, outbox);
    if let Some(attempt) = admission
        .registry
        .register(outbox)
        .and_then(|id| outbox.take_worker_exchange(id))
    {
        let reply = crate::play::session_loop::registered_exchange(session, &attempt).await;
        outbox.hold_registered_reply(attempt.id, reply)?;
        outbox.publish_exchange_reply_and_next(attempt.id);
    }
    Ok(true)
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub(in crate::play) fn block_unresolved_mutation(
    outbox: &Outbox,
    _: &Admission,
    command: &FeatureCommand,
    stamp: SubmissionStamp,
) -> bool {
    let mut mailbox = lock(&outbox.0);
    let panel = mailbox.weapon_proficiency.clone();
    !registered::register(&mut mailbox, None, command.clone(), panel, stamp)
        && mailbox.weapon_proficiency.recovery_guidance.is_some()
}

fn finish_recovery(mailbox: &mut Mailbox, outstanding: Outstanding, outcome_unknown: bool) {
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
    mailbox: &mut Mailbox,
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
        finish_recovery(mailbox, outstanding, true);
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
    finish_recovery(mailbox, outstanding, false);
    entry.remove();
    if let Some(outcome) = historical.result {
        mailbox.connection.notices.confirm(crate::play::mailbox::logout::ExchangeSlot::Proficiency, &outcome);
        retained.record_recovery(character, outstanding, Some(&result.payload), outcome);
    }
    true
}

#[cfg(any(test, feature = "test-support"))]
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
            &mut lock(&outbox.0),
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
            &mut lock(&outbox.0),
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
