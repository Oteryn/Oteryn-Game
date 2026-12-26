//! Actual familiar source casts in the Channel's existing player/physical/timer owners.
//! Prepared intent survives an uncertain database outcome; history never grants fresh authority.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::super::{AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission};
use super::{ChannelSpellStates, SpellCastIntent, SpellCastOutcome};
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentError;
use crate::durability::character_familiar::{
    CommittedCharacterFamiliar, FamiliarCleanEndResolution, FamiliarStateRequest,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::SpellAnchor;
use crate::spell::companion_lifecycle::PreparedFamiliar;
use crate::spell::owned_cast_facts::{
    AccessProjections, CastFactsBinding, CurrentProjection, OwnedCastFacts,
};
use std::num::NonZeroU32;
#[path = "familiar_cast_dispatch.rs"]
mod dispatch;
// Observability only. This duration grants no gameplay/DB/timer authority.
static FAMILIAR_LAST_OWNER_LOCK_MICROS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static FAMILIAR_MAX_OWNER_LOCK_MICROS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
struct FamiliarOwnerTurnMeasurement(std::time::Instant);
#[cfg(test)]
tokio::task_local! {
    static FAMILIAR_CLEAN_END_FAULT: Option<bool>;
    static FAMILIAR_CLEAN_END_WRITES: std::cell::Cell<usize>;
}
impl Drop for FamiliarOwnerTurnMeasurement {
    fn drop(&mut self) {
        let elapsed = u64::try_from(self.0.elapsed().as_micros()).unwrap_or(u64::MAX);
        FAMILIAR_LAST_OWNER_LOCK_MICROS.store(elapsed, std::sync::atomic::Ordering::Relaxed);
        FAMILIAR_MAX_OWNER_LOCK_MICROS.fetch_max(elapsed, std::sync::atomic::Ordering::Relaxed);
    }
}
pub fn familiar_owner_lock_measurement() -> (u64, u64) {
    (
        FAMILIAR_LAST_OWNER_LOCK_MICROS.load(std::sync::atomic::Ordering::Relaxed),
        FAMILIAR_MAX_OWNER_LOCK_MICROS.load(std::sync::atomic::Ordering::Relaxed),
    )
}

/// Source config/account projection. A registered owner supplies actual authenticated VIP/God
/// and server configuration with its independent revision and expiry; missing is unavailable.
#[derive(Debug, Clone, PartialEq)]
pub struct FamiliarSourceSettings {
    benefit_use: FamiliarBenefitUse,
    pub account_at_least_god: bool,
    pub premium: bool,
    pub premium_revision: u64,
    pub familiar_minutes: i64,
    pub vip: bool,
    pub vip_reduction_minutes: i64,
    pub cooldown_rate: f32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FamiliarBenefitUse {
    CurrentEligibility,
    RestoreDenied,
    RestoreWithoutPremium,
    NotApplicableEnd,
}
#[derive(Debug, Clone)]
pub struct PreparedFamiliarCast {
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    intent: SpellCastIntent,
    spell_index: NonZeroU32,
    fence: CurrentCharacterGameplayFence,
    request: FamiliarStateRequest,
    familiar: PreparedFamiliar,
    before: PlayerSpellState,
    paid: PlayerSpellState,
    anchor: SpellAnchor,
    facts_binding: CastFactsBinding,
    settings: CurrentProjection<FamiliarSourceSettings>,
    training: PreparedPlayerTraining,
    touches: Option<crate::foundation::QualifiedCompanionTouches>,
    physical: Option<crate::foundation::StagedSpellBatch>,
}
/// Exact genuine actor-end intent retained before a possibly ambiguous durable write.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedFamiliarLogout {
    actor: ExactActorRef,
    session: GameSessionId,
    end: FamiliarActorEnd,
    fence: CurrentCharacterGameplayFence,
    request: FamiliarStateRequest,
    before: PlayerSpellState,
}
impl PreparedFamiliarLogout {
    pub(in crate::gameplay_transport) fn belongs_to(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> bool {
        self.actor == actor && self.session == session && self.end == end
    }
}
#[cfg(test)]
impl PreparedFamiliarLogout {
    pub(in crate::gameplay_transport) fn test_original(
        &self,
    ) -> (
        FamiliarActorEnd,
        CurrentCharacterGameplayFence,
        FamiliarStateRequest,
    ) {
        (self.end, self.fence, self.request.clone())
    }

    pub(in crate::gameplay_transport) fn test_set_fence(
        &mut self,
        fence: CurrentCharacterGameplayFence,
    ) {
        self.fence = fence;
    }
}
#[cfg(test)]
impl PreparedFamiliarLogout {
    /// The retained save of an earlier actor end whose outcome stayed unknown.
    pub(in crate::gameplay_transport) fn retained(
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
        fence: CurrentCharacterGameplayFence,
        before: PlayerSpellState,
        policy_digest: [u8; 32],
    ) -> Result<Self, String> {
        use crate::durability::character_familiar::{
            DurableFamiliarState, FamiliarStateOccurrence,
        };
        let after = DurableFamiliarState {
            last_logout_unix: 1,
            ..DurableFamiliarState::default()
        };
        Ok(Self {
            actor,
            session,
            end,
            fence,
            request: FamiliarStateRequest {
                occurrence: FamiliarStateOccurrence::from_bytes(end.occurrence(actor, session))
                    .map_err(|error| format!("{error:?}"))?,
                before: DurableFamiliarState::default(),
                after,
                content_revision: "content:1".into(),
                policy_revision: "policy:1".into(),
                policy_digest,
            },
            before,
        })
    }
}
/// The genuine actor end a familiar save belongs to: the expired grace of the exact control-loss
/// epoch, or LOGOUT-WIRE-1's own logout of an ACTIVE session on its exact current transport.
/// A logout is keyed by its release's transition id too: an attempt answered `BUSY` after its
/// save committed leaves the session running, and the next attempt saves under its own
/// occurrence (#2127 Codex P2 4279467193).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum FamiliarActorEnd {
    GraceExpiry(u64),
    Logout(crate::foundation::AuthenticatedTransportRefV1, u64),
}
impl FamiliarActorEnd {
    pub(in crate::gameplay_transport) fn occurrence(
        self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> [u8; 16] {
        match self {
            Self::GraceExpiry(epoch) => nonce(b"oteryn:familiar-logout:v1", actor, session, epoch),
            Self::Logout(transport, attempt) => {
                let mut key = transport.to_bytes().to_vec();
                key.extend_from_slice(&attempt.to_be_bytes());
                nonce_bytes(b"oteryn:familiar-logout-intent:v1", actor, session, &key)
            }
        }
    }
}
/// Whether the durable session row read for a familiar save proves `end`: a non-terminal row at
/// the exact control-loss epoch for a grace expiry, an ACTIVE row on the exact current transport
/// for a logout. A resumed ACTIVE row keeps its last control-loss epoch, so a logout ignores it.
pub(in crate::gameplay_transport) fn familiar_end_proven(
    end: FamiliarActorEnd,
    state: GameSessionState,
    loss_epoch: Option<u64>,
    transport: Option<crate::foundation::AuthenticatedTransportRefV1>,
) -> bool {
    match end {
        FamiliarActorEnd::GraceExpiry(epoch) => {
            state != GameSessionState::Terminal && loss_epoch == Some(epoch)
        }
        FamiliarActorEnd::Logout(current, _) => {
            state == GameSessionState::Active && transport == Some(current)
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum FamiliarLogoutSave {
    Saved,
    NotApplicable,
    FencedOut,
    /// The holder refused checkout before any clean-end write was issued.
    CheckoutBusy,
    Unknown,
}
/// What the durable reads behind a familiar actor-end save proved. A failed read proves
/// nothing, so it is `Unavailable` and the save is `Unknown` (the release retries); only a row
/// that disproves the actor end is `Mismatch`, a `FencedOut` save (#2127 Codex P1 4280143976).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum FamiliarFenceRead<T> {
    Proven(T),
    Mismatch,
    Unavailable,
}
impl<T> FamiliarFenceRead<T> {
    pub(in crate::gameplay_transport) fn into_save(self) -> Result<T, FamiliarLogoutSave> {
        match self {
            Self::Proven(value) => Ok(value),
            Self::Mismatch => Err(FamiliarLogoutSave::FencedOut),
            Self::Unavailable => Err(FamiliarLogoutSave::Unknown),
        }
    }
}
/// Classifies the durable session row read for a familiar save; `None` is a failed read.
pub(in crate::gameplay_transport) fn familiar_end_read(
    end: FamiliarActorEnd,
    row: Option<(
        GameSessionState,
        Option<u64>,
        Option<crate::foundation::AuthenticatedTransportRefV1>,
    )>,
) -> FamiliarFenceRead<()> {
    match row {
        None => FamiliarFenceRead::Unavailable,
        Some((state, loss_epoch, transport)) => {
            if familiar_end_proven(end, state, loss_epoch, transport) {
                FamiliarFenceRead::Proven(())
            } else {
                FamiliarFenceRead::Mismatch
            }
        }
    }
}
/// Moves a parked familiar attempt into its caster's marker for the resolution (§1.6).
pub fn restore_parked_familiar(
    states: &mut ChannelSpellStates,
    attempt: PreparedFamiliarCast,
) -> super::native_combat_cast::ParkedMarker {
    let (actor, session, intent) = (attempt.actor, attempt.session, attempt.intent);
    let command = attempt.familiar.binding().command;
    super::PendingSpellMarker::restore(
        &mut states.pending_familiars,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    super::native_combat_cast::ParkedMarker {
        kind: super::native_combat_cast::ParkedMarkerKind::Familiar,
        actor,
        session,
    }
}
/// Drops stored familiar returns of actors this Channel no longer admits; their rows stay
/// waiting for their next Login.
pub(in crate::gameplay_transport) fn prune_familiar_returns(
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
) {
    let Some(timers) = states.spell_timers.as_ref() else {
        return;
    };
    let gone: Vec<_> = timers
        .familiar_return_actors()
        .into_iter()
        .filter(|(actor, session)| states.get(runtime, *actor, *session).is_none())
        .collect();
    if let Some(timers) = states.spell_timers.as_mut() {
        for (actor, session) in gone {
            timers.clear_familiar_return(actor, session);
        }
    }
}
impl ChannelSpellStates {
    pub fn has_pending_familiar(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.has_pending_familiar_cast(actor, session)
            || self.has_retained_familiar_logout(actor, session)
    }
    /// A paid or lifecycle familiar commit whose outcome is unknown.
    pub(super) fn has_pending_familiar_cast(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.pending_familiars
            .iter()
            .any(|v| v.is_for(actor, session))
            || self
                .pending_familiar_lifecycle
                .iter()
                .any(|v| v.actor == actor && v.session == session)
    }
    /// An actor-end save whose outcome is unknown. Only the next actor end resolves it: a later
    /// logout attempt's release or the grace expiry supersedes it (`save_familiar_logout`).
    pub(in crate::gameplay_transport) fn has_retained_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.pending_familiar_logouts
            .iter()
            .any(|v| v.actor == actor && v.session == session)
    }
}

// Only a matched private original uses this absence-preserving adapter. An access
// failure supplies no Premium/learning/Wheel facts; the source writer then resolves
// history only. Independently current SQL/actor/content checks are never bypassed.
struct FamiliarRetryAccess<'a, A> {
    owner: &'a A,
    original_retained: bool,
}
impl<A> super::super::spell_access_facts::owner_registration::Registered
    for FamiliarRetryAccess<'_, A>
{
}
impl<A: super::super::spell_access_facts::CurrentSpellAccessOwner>
    super::super::spell_access_facts::CurrentSpellAccessOwner for FamiliarRetryAccess<'_, A>
{
    fn account_id(&self) -> Option<[u8; 16]> {
        self.owner.account_id()
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, super::super::spell_access_facts::AccessFactsError> {
        match self.owner.read_current(binding, now) {
            Err(_) if self.original_retained => Ok(AccessProjections::default()),
            result => result,
        }
    }
}

pub mod source_registration {
    pub trait Registered {}
}
pub trait CurrentFamiliarSourceOwner: source_registration::Registered {
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now_micros: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>>;

    fn read_for_restore(
        &self,
        binding: &CastFactsBinding,
        now_micros: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        self.read_current(binding, now_micros)
    }
}
use super::native_combat_cast::UnresolvedSpellCommit;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_familiar::FamiliarStateOccurrence;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::spell_items_abi::SpellItemTransactionRequest;
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellWriterPass};
use crate::foundation::{CommandId, CommandRef, GameSessionState};
use crate::spell::companion_lifecycle::{
    FamiliarOwnerFacts, check_commit_familiar, familiar_cost_binding, finish_familiar_payment,
    install_familiar, prepare_familiar,
};
use crate::spell::delayed_execution::{
    CastBinding, ScheduleRequest, SpellTimerOccurrence, TimerPayload,
};
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::{Execution, OperationalCastFacts};
use oteryn_gameplay_spell_rules::native_companions::{CompanionFacts, FamiliarEvent};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use sha2::{Digest, Sha256};
fn nonce(tag: &[u8], actor: ExactActorRef, session: GameSessionId, command: u64) -> [u8; 16] {
    nonce_bytes(tag, actor, session, &command.to_be_bytes())
}
fn nonce_bytes(tag: &[u8], actor: ExactActorRef, session: GameSessionId, key: &[u8]) -> [u8; 16] {
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(key)
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}
fn current_owner(
    runtime: &crate::foundation::ChannelRuntimeV1,
    fence: &CurrentCharacterGameplayFence,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    let b = runtime.binding();
    fence.game_session_id == session
        && fence.runtime_scope == b.runtime_scope()
        && fence.scope_ownership_generation == b.scope_generation()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|v| v.control_loss.is_none())
}
fn definite_familiar_rejection(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> bool {
    // These typed semantic refusals return before the sole COMMIT boundary.
    // Database/deadline/commit errors carry Unavailable and remain ambiguous.
    !matches!(
        error,
        crate::durability::character_progression::CharacterProgressionError::Unavailable(_)
    )
}
fn logout_owner(
    runtime: &crate::foundation::ChannelRuntimeV1,
    fence: &CurrentCharacterGameplayFence,
    actor: ExactActorRef,
    session: GameSessionId,
    end: FamiliarActorEnd,
) -> bool {
    let binding = runtime.binding();
    fence.game_session_id == session
        && fence.runtime_scope == binding.runtime_scope()
        && fence.scope_ownership_generation == binding.scope_generation()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|v| match end {
                FamiliarActorEnd::GraceExpiry(epoch) => {
                    v.control_loss.is_some_and(|mark| mark.epoch == epoch)
                }
                // A logging-out actor is still controlled: no control-loss mark.
                FamiliarActorEnd::Logout(..) => v.control_loss.is_none(),
            })
}

/// Separates the durability failure that a read-only retry classifies from every other refusal.
fn familiar_read<T>(
    read: Result<T, CharacterProgressionError>,
) -> Result<Result<T, CharacterProgressionError>, DurabilityError> {
    match read {
        Err(CharacterProgressionError::Unavailable(error)) => Err(error),
        read => Ok(read),
    }
}

fn same_familiar_writer(
    original: CurrentCharacterGameplayFence,
    mut current: CurrentCharacterGameplayFence,
) -> bool {
    // Compare writer identity only. This value is never sent to a writer: a
    // receipt's old global revision cannot replace the independent current read.
    current.expected_character_revision = original.expected_character_revision;
    current == original
}
/// Retry checkout misses under the Login owner's one foreground window. Each operation
/// returns before waiting, so it releases any runtime guards it took for that attempt.
async fn familiar_login_checkout<T, E: From<DurabilityError>>(
    budget: Option<&AdmissionRetryBudget<'_>>,
    mut step: impl AsyncFnMut() -> Result<T, E>,
    is_checkout_unavailable: impl Fn(&E) -> bool,
) -> Result<T, E> {
    loop {
        if let Some(budget) = budget {
            budget.check_deadline()?;
        }
        let result = step().await;
        if let Some(budget) = budget
            && result.as_ref().is_err_and(&is_checkout_unavailable)
            && budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        return result;
    }
}

fn familiar_checkout_unavailable(error: &DurabilityError) -> bool {
    error.is_holder_unavailable()
}

fn familiar_progression_checkout_unavailable(error: &CharacterProgressionError) -> bool {
    matches!(error, CharacterProgressionError::Unavailable(error) if familiar_checkout_unavailable(error))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod login_checkout_tests {
    use super::*;
    #[test]
    fn familiar_login_distinguishes_preparation_from_retained_finish_retry() {
        for error in [
            DurabilityError::RootNotReady,
            DurabilityError::Unavailable,
            DurabilityError::RootPassDeadlineExceeded,
        ] {
            let preparation = FamiliarLoginError::Preparation("fence", error);
            assert!(preparation.retryable());
            assert!(!preparation.retry_retained_finish());
        }
        let final_fence = FamiliarLoginError::FinalFence(DurabilityError::RootNotReady);
        assert!(!final_fence.retryable());
        assert!(final_fence.retry_retained_finish());

        let reserved = FamiliarLoginError::OwnerReserved;
        assert!(reserved.unavailable());
        assert!(!reserved.retryable());
        assert!(reserved.retry_retained_finish());

        let unknown = FamiliarLoginError::Write(CharacterProgressionError::Unavailable(
            DurabilityError::CommitOutcomeUnknown,
        ));
        assert!(unknown.unavailable());
        assert!(!unknown.retryable());
        assert!(!unknown.retry_retained_finish());
        assert!(!FamiliarLoginError::Refused("fence").unavailable());
    }

    #[test]
    fn a_login_reads_again_when_premium_was_confirmed_between_its_two_reads() {
        let login = FamiliarLoginError::premium_differs(true);
        assert!(login.retryable() && login.unavailable());
        let cast = FamiliarLoginError::premium_differs(false);
        assert!(!cast.retryable() && !cast.unavailable());
    }

    #[test]
    fn familiar_login_retries_busy_preparation_checkout() -> Result<(), Box<dyn std::error::Error>>
    {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?
            .block_on(async {
                let mut id = [0x40; 16];
                id[6] = 0x70;
                id[8] = 0x80;
                let session = GameSessionId::decode(&id)?;
                let budget = AdmissionRetryBudget::new(&session);
                let ready_at = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
                let mut attempts = 0;
                let result = familiar_login_checkout(
                    Some(&budget),
                    async || {
                        attempts += 1;
                        if tokio::time::Instant::now() < ready_at {
                            Err(DurabilityError::RootNotReady)
                        } else {
                            Ok(())
                        }
                    },
                    familiar_checkout_unavailable,
                )
                .await;
                assert!(result.is_ok(), "{result:?}");
                assert!(attempts > 1);

                let before_refusal = tokio::time::Instant::now();
                let refused = familiar_login_checkout(
                    Some(&budget),
                    async || Err::<(), _>(CharacterProgressionError::AuthorityRejected),
                    familiar_progression_checkout_unavailable,
                )
                .await;
                assert!(matches!(
                    refused,
                    Err(CharacterProgressionError::AuthorityRejected)
                ));
                assert_eq!(tokio::time::Instant::now(), before_refusal);

                let still_busy = familiar_login_checkout(
                    Some(&budget),
                    async || Err::<(), _>(DurabilityError::RootNotReady),
                    familiar_checkout_unavailable,
                )
                .await;
                assert!(matches!(still_busy, Err(DurabilityError::RootNotReady)));
                assert!(tokio::time::Instant::now() + budget.backoff >= budget.deadline);
                tokio::time::sleep_until(budget.deadline).await;
                let mut expired_attempts = 0;
                let expired = familiar_login_checkout(
                    Some(&budget),
                    async || {
                        expired_attempts += 1;
                        Ok(())
                    },
                    familiar_checkout_unavailable,
                )
                .await;
                assert_eq!(
                    expired_attempts, 0,
                    "expired Familiar Login operation started"
                );
                assert!(matches!(
                    expired,
                    Err(DurabilityError::RootPassDeadlineExceeded)
                ));
                Ok(())
            })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Source Login composition after the real first-entry owners have been installed.
    /// Reads the actual noncast admission/lifecycle owners with no manufactured cast
    /// command. Unknown commercial access stays unavailable.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn initialize_familiar_login(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        actor: ExactActorRef,
        session: GameSessionId,
        admission: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
        content: &NativeGameplayState,
        access: &impl super::super::spell_access_facts::CurrentSpellAccessOwner,
        config: &crate::content::spell_familiar_config::CompiledFamiliarConfig,
    ) -> Result<
        Option<crate::spell::companion_lifecycle::LifecycleFamiliarApplyReceipt>,
        FamiliarLoginError,
    > {
        if config.source_digest() != content.source_digest() {
            return Err(FamiliarLoginError::Refused("config"));
        }
        let (fence, owned) = self
            .read_familiar_lifecycle_inputs_with_budget(
                actor,
                session,
                content,
                access,
                Some(budget),
            )
            .await?;
        let vocation = crate::spell::Vocation::from_key(owned.durable_build().vocation())
            .ok_or(FamiliarLoginError::Refused("vocation"))?;
        let Some(index) = self.active_familiar_index(base_familiar_vocation(vocation)) else {
            return Ok(None);
        };
        // Group initialization validates the same fence in its transaction.
        let group = familiar_login_checkout(
            Some(budget),
            async || {
                let runtime = self.runtime.lock().await;
                if !current_owner(&runtime, &fence, actor, session)
                    || runtime.content_pin().server_artifact_digest() != content.source_digest()
                {
                    return Err(CharacterProgressionError::AuthorityRejected);
                }
                budget.check_deadline()?;
                self.root
                    .initialize_familiar_group(self.character, self.holder, fence)
                    .await
            },
            familiar_progression_checkout_unavailable,
        )
        .await
        .map_err(|error| FamiliarLoginError::progression("group", error))?;
        let administrative = PersistedFamiliarGroupOwner::from_observed(group);
        let source = FamiliarSourceAdapter {
            config,
            premium: access,
            administrative: &administrative,
        };
        let receipt = match self
            .apply_familiar_owner_event(
                actor,
                session,
                index,
                FamiliarOwnerEvent::Login(admission, fence),
                content,
                &owned,
                &source,
                Some(budget),
            )
            .await
        {
            Ok(receipt) => receipt,
            Err(FamiliarLoginError::RespawnDeferred) => return Ok(None),
            Err(error) => return Err(error),
        };
        // #2199 Codex P2 4302041461: no free tile kept the stored familiar waiting; the
        // owner cadence returns it once a tile frees (`retry_waiting_familiar_return`).
        if crate::spell::companion_lifecycle::login_left_familiar_waiting(
            receipt.creature(),
            receipt.owner_operations(),
        ) {
            let now = self.owner_now().get();
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            prune_familiar_returns(&runtime, &mut states);
            if let Some(timers) = states.spell_timers.as_mut() {
                // An unstored entry loses nothing: the row stays waiting for the next Login.
                let _ = timers.schedule_familiar_return(actor, session, index, now);
            }
        }
        Ok(Some(receipt))
    }
    /// One genuine full-fenced SQL producer followed by actual Channel/Player comparison.
    /// The returned data grants no current authority; the mutation independently checks it.
    pub(in crate::gameplay_transport) async fn read_familiar_lifecycle_inputs(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        content: &NativeGameplayState,
        access: &impl super::super::spell_access_facts::CurrentSpellAccessOwner,
    ) -> Result<OwnedCastFacts, ()> {
        self.read_familiar_lifecycle_inputs_with_budget(actor, session, content, access, None)
            .await
            .map(|(_, facts)| facts)
            .map_err(|_| ())
    }

    async fn read_familiar_lifecycle_inputs_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        content: &NativeGameplayState,
        access: &impl super::super::spell_access_facts::CurrentSpellAccessOwner,
        login_budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<(CurrentCharacterGameplayFence, OwnedCastFacts), FamiliarLoginError> {
        let fence = self.familiar_lifecycle_fence(session, login_budget).await?;
        let raw = familiar_login_checkout(
            login_budget,
            async || {
                self.root
                    .read_lifecycle_durable_facts(
                        self.character,
                        self.holder,
                        &fence,
                        content.source_digest(),
                    )
                    .await
            },
            |error| matches!(error, EquipmentError::Durability(error) if familiar_checkout_unavailable(error)),
        )
        .await
        .map_err(|error| FamiliarLoginError::equipment("equipment", error))?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or(())?;
        if !current_owner(&runtime, &fence, actor, session)
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || raw.equipment.character_revision != fence.expected_character_revision.get()
            || access.account_id().is_some_and(|v| v != raw.account)
        {
            return Err(FamiliarLoginError::Refused("current_owner"));
        }
        let binding = CastFactsBinding {
            actor,
            session,
            character: *fence.character_id.as_bytes(),
            character_revision: fence.expected_character_revision.get(),
            lease_generation: fence.character_lease_generation,
            connection_generation: fence.connection_generation.get(),
            player_revision: state.revision(),
            content_digest: content.source_digest(),
            equipment_revision: raw.equipment.revision,
        };
        let retry_access = FamiliarRetryAccess {
            owner: access,
            original_retained: states
                .pending_familiar_lifecycle
                .iter()
                .any(|p| p.actor == actor && p.session == session),
        };
        if let Some(budget) = login_budget {
            budget
                .check_deadline()
                .map_err(|error| FamiliarLoginError::Preparation("access", error))?;
        }
        let projections = super::super::spell_access_facts::CurrentSpellAccessOwner::read_current(
            &retry_access,
            &binding,
            self.owner_now().get(),
        )
        .map_err(|error| {
            use super::super::spell_access_facts::AccessFactsError;
            match error {
                AccessFactsError::Durability(error) => {
                    FamiliarLoginError::Preparation("access", error)
                }
                AccessFactsError::Database(error) => {
                    FamiliarLoginError::Preparation("access", error.into())
                }
                AccessFactsError::Equipment(error) => {
                    FamiliarLoginError::equipment("access", error)
                }
                _ => FamiliarLoginError::Refused("access"),
            }
        })?;
        // Training that waits in the list of the Channel is not stored yet.
        let build = state.played_build(&raw.build).clone();
        OwnedCastFacts::from_owner_reads(binding, build, raw.level, raw.equipment, projections)
            .map(|facts| (fence, facts))
            .map_err(|_| FamiliarLoginError::Refused("owned_facts"))
    }
    async fn familiar_lifecycle_fence(
        &self,
        session: GameSessionId,
        login_budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<CurrentCharacterGameplayFence, FamiliarLoginError> {
        familiar_login_checkout(
            login_budget,
            async || {
                use crate::durability::character_authority::CharacterAuthorityError;
                match self
                    .root
                    .read_gameplay_fence_matching(self.character, session, |current| {
                        current.session_state() == GameSessionState::Active
                    })
                    .await
                {
                    Ok(fence) => Ok(fence),
                    Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
                    Err(_) => Ok(None),
                }
            },
            familiar_checkout_unavailable,
        )
        .await
        .map_err(|error| FamiliarLoginError::Preparation("fence", error))?
        .ok_or(FamiliarLoginError::Refused("fence"))
    }

    pub(in crate::gameplay_transport) fn active_familiar_index(
        &self,
        vocation: &str,
    ) -> Option<NonZeroU32> {
        let mut raw = 1;
        loop {
            let index = NonZeroU32::new(raw)?;
            let (spell, active) = self.spells.source_indexed(index)?;
            if active
                && let Execution::NativeProfile(profile) = &spell.execution
                && profile.spell()["execution"]["native_behavior"]["key"] == "familiar_summon"
                && profile.spell()["execution"]["native_behavior"]["parameters"]["vocation"]
                    .as_str()
                    == Some(vocation)
            {
                return Some(index);
            }
            raw = raw.checked_add(1)?;
        }
    }
    /// Save paused reference-spell cooldowns at the real final actor-end boundary.
    /// The caller supplies the actual actor end: for a grace expiry both the live Channel mark
    /// and the independently reread durable session must prove the same control-loss epoch; for
    /// a logout both must prove an ACTIVE session on the exact current transport.
    /// This method performs no periodic save, caster payment or training mutation.
    pub(in crate::gameplay_transport) async fn save_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> FamiliarLogoutSave {
        use crate::durability::character_familiar::{FamiliarCleanEndProof, FamiliarStateOutcome};
        use crate::durability::character_progression::CharacterProgressionError;
        let retained = self
            .states
            .spell_states
            .lock()
            .await
            .pending_familiar_logouts
            .iter()
            .find(|p| p.actor == actor && p.session == session)
            .cloned();
        if let Some(original) = retained {
            // Grace expiry owns only its exact epoch; a new logout cannot
            // discard or replay an earlier actor end's uncertain write.
            if original.end != end {
                return FamiliarLogoutSave::Unknown;
            }
            return match self.reconcile_familiar_actor_end(original).await {
                Some(FamiliarCleanEndResolution::Committed(_)) => FamiliarLogoutSave::Saved,
                // A later legal attempt may prepare a new snapshot only after
                // this read proved that the original did not commit.
                Some(FamiliarCleanEndResolution::Absent) => FamiliarLogoutSave::CheckoutBusy,
                None => FamiliarLogoutSave::Unknown,
            };
        }
        let Some(content) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return FamiliarLogoutSave::NotApplicable;
        };
        let Some(profile) = self.first_active_familiar_profile() else {
            return FamiliarLogoutSave::NotApplicable;
        };
        // Nothing is written yet, and no lane or runtime lock is held. The previous release step
        // still returns the holder when these reads start, so each waits for it: a refused read
        // restarted the whole release attempt, which met the same return again until the logout
        // deadline cut an attempt short.
        let (fence, progression, loaded, unix) = {
            let budget = AdmissionRetryBudget::for_command(self.root);
            let budget = AdmissionRetryBudget {
                deadline: budget
                    .deadline
                    .min(tokio::time::Instant::now() + super::super::COMMAND_HOLDER_WINDOW),
                ..budget
            };
            let fence = match budget
                .retry_durability("familiar_logout_fence", || {
                    self.read_familiar_logout_fence(session, end)
                })
                .await
                .unwrap_or(FamiliarFenceRead::Unavailable)
                .into_save()
            {
                Ok(fence) => fence,
                Err(save) => return save,
            };
            let Ok(Ok(Some(progression))) = budget
                .retry_durability("familiar_logout_progression", || async {
                    familiar_read(
                        self.root
                            .read_character_progression(self.character, fence.character_id)
                            .await,
                    )
                })
                .await
            else {
                return FamiliarLogoutSave::Unknown;
            };
            let Ok(Ok(loaded)) = budget
                .retry_durability("familiar_logout_state", || async {
                    familiar_read(
                        self.root
                            .read_character_familiar_state(self.character, fence.character_id)
                            .await,
                    )
                })
                .await
            else {
                return FamiliarLogoutSave::Unknown;
            };
            let Ok(Ok(unix)) = budget
                .retry_durability("familiar_logout_clock", || async {
                    familiar_read(self.root.read_familiar_unix_time(self.character).await)
                })
                .await
            else {
                return FamiliarLogoutSave::Unknown;
            };
            (fence, progression, loaded, unix)
        };
        let runtime = self.runtime.lock().await;
        let _measurement = FamiliarOwnerTurnMeasurement(std::time::Instant::now());
        let mut states = self.states.spell_states.lock().await;
        if !logout_owner(&runtime, &fence, actor, session, end)
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
        {
            return FamiliarLogoutSave::FencedOut;
        }
        let prepared = {
            // A pending paid/lifecycle cast must resolve before actor-end can snapshot it.
            if states.has_pending_familiar(actor, session) {
                return FamiliarLogoutSave::Unknown;
            }
            let Some(before) = states.get(&runtime, actor, session) else {
                return FamiliarLogoutSave::NotApplicable;
            };
            let Ok(writer) =
                crate::durability::character_familiar::FamiliarLifecycleWriter::from_fence(&fence)
            else {
                return FamiliarLogoutSave::Unknown;
            };
            // F-I11 / FAMILIARS0 §5: once this session's clean end is durable (a lost response
            // that did commit), it writes nothing more; the actor end has nothing to save.
            if loaded
                .state()
                .lifecycle
                .as_ref()
                .and_then(|l| l.clean_end_game_session_id.as_ref())
                == Some(&writer.game_session_id)
            {
                return FamiliarLogoutSave::Saved;
            }
            let now = self.owner_now();
            let Ok(owned) = runtime.owned_companions(actor, session) else {
                return FamiliarLogoutSave::Unknown;
            };
            let mut familiars = owned
                .iter()
                .filter(|snapshot| snapshot.state.policy.is_familiar);
            // `None`: no physical familiar. The close keeps a waiting clean row's stored time
            // and stores zero only for an open row whose familiar already ended here.
            let physical_remaining_ms = match familiars.next() {
                None => None,
                Some(snapshot) => {
                    if familiars.next().is_some()
                        || snapshot.state.lifecycle_epoch != loaded.state().lifecycle_epoch
                    {
                        return FamiliarLogoutSave::Unknown;
                    }
                    let Some(due) = states.spell_timers.as_ref().and_then(|timers| {
                        timers.familiar_expiry_due(
                            actor,
                            session,
                            snapshot.actor,
                            snapshot.state.lifecycle_epoch,
                        )
                    }) else {
                        return FamiliarLogoutSave::Unknown;
                    };
                    // Both real runtime/timer owner guards are held. Never persist their origin.
                    Some(due.get().saturating_sub(now.get()) / 1000)
                }
            };
            let Ok(after) = crate::spell::companion_lifecycle::familiar_logout_snapshot(
                loaded.state(),
                before,
                profile,
                self.spells,
                now,
                unix,
                loaded.checkpoint_committed_at_ms(),
                &writer,
                physical_remaining_ms,
            ) else {
                return FamiliarLogoutSave::Unknown;
            };
            if &after == loaded.state() {
                return FamiliarLogoutSave::NotApplicable;
            }
            let Ok(occurrence) =
                FamiliarStateOccurrence::from_bytes(end.occurrence(actor, session))
            else {
                return FamiliarLogoutSave::Unknown;
            };
            let prepared = PreparedFamiliarLogout {
                actor,
                session,
                end,
                fence,
                request: FamiliarStateRequest {
                    occurrence,
                    before: loaded.state().clone(),
                    after,
                    content_revision: progression.context.content,
                    policy_revision: progression.policy_revision,
                    policy_digest: content.source_digest(),
                },
                before: before.clone(),
            };
            if states
                .pending_familiar_logouts
                .iter()
                .any(|pending| pending.actor == actor && pending.session == session)
                || states.pending_familiar_logouts.try_reserve(1).is_err()
            {
                return FamiliarLogoutSave::Unknown;
            }
            states.pending_familiar_logouts.push(prepared.clone());
            prepared
        };
        drop((states, runtime, _measurement));
        // Both actor ends are clean ends (FAMILIARS0 §5): the transaction re-proves the logout's
        // ACTIVE exact transport, or the grace expiry's RECONNECTABLE control-loss epoch past
        // its deadline, before it writes the clean-end marker.
        let proof = match end {
            FamiliarActorEnd::Logout(transport, _) => FamiliarCleanEndProof::Logout(transport),
            FamiliarActorEnd::GraceExpiry(epoch) => FamiliarCleanEndProof::GraceExpiry(epoch),
        };
        #[cfg(test)]
        let held_for_test = FAMILIAR_CLEAN_END_FAULT
            .try_with(|fault| {
                (*fault == Some(false)).then(|| {
                    match crate::gameplay_transport::fixture_checkout(
                        self.root.checkout_semantic_pass(),
                    ) {
                        Ok(holder) => holder,
                        Err(error) => unreachable!("fixture could not reserve its holder: {error}"),
                    }
                })
            })
            .ok()
            .flatten();
        #[cfg(test)]
        let _ = FAMILIAR_CLEAN_END_WRITES.try_with(|writes| writes.set(writes.get() + 1));
        // A checkout that meets a busy holder wrote nothing, so the same request waits for it here.
        // Refused at once, it answered the player's logout with `Busy`.
        let outcome = AdmissionRetryBudget::for_command(self.root)
            .retry_durability("familiar_logout_save", || async {
                familiar_read(
                    self.root
                        .commit_character_familiar_clean_end(
                            self.character,
                            self.holder,
                            prepared.fence,
                            prepared.request.clone(),
                            proof,
                        )
                        .await,
                )
            })
            .await
            .unwrap_or_else(|error| Err(CharacterProgressionError::Unavailable(error)));
        #[cfg(test)]
        if let Some(held) = held_for_test {
            assert!(matches!(
                &outcome,
                Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
                    crate::durability::DurabilityError::RootNotReady
                ))
            ));
            assert!(held.run(|_, _| Box::pin(async { Ok(()) })).await.is_ok());
        }
        #[cfg(test)]
        if matches!(&outcome, Ok(FamiliarStateOutcome::Committed(_)))
            && FAMILIAR_CLEAN_END_FAULT
                .try_with(|fault| *fault == Some(true))
                .unwrap_or(false)
        {
            return FamiliarLogoutSave::Unknown;
        }
        let committed = match outcome {
            Ok(
                FamiliarStateOutcome::Committed(value)
                | FamiliarStateOutcome::AlreadyCommitted(value),
            ) => value,
            Err(
                CharacterProgressionError::AuthorityRejected
                | CharacterProgressionError::RespawnPending,
            ) => {
                // A definite refusal wrote no clean end. Login reconciles the familiar.
                self.states
                    .spell_states
                    .lock()
                    .await
                    .pending_familiar_logouts
                    .retain(|v| v != &prepared);
                return FamiliarLogoutSave::FencedOut;
            }
            Err(CharacterProgressionError::Unavailable(
                crate::durability::DurabilityError::RootNotReady,
            )) => return FamiliarLogoutSave::CheckoutBusy,
            Err(_) => return FamiliarLogoutSave::Unknown,
        };
        if !committed.matches_request(&prepared.fence, &prepared.request) {
            return FamiliarLogoutSave::Unknown;
        }
        #[cfg(test)]
        crate::gameplay_transport::logout::pause_durability_retry("familiar_logout_committed")
            .await;
        // The write is committed. A busy checkout during verification can wait
        // within the existing release budget without replaying the clean end.
        let budget = AdmissionRetryBudget::for_command(self.root);
        let Ok(FamiliarFenceRead::Proven(fresh)) = budget
            .retry_durability("familiar_logout_verify", || {
                self.read_familiar_logout_fence(session, end)
            })
            .await
        else {
            return FamiliarLogoutSave::Unknown;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let mut expected = prepared.fence;
        expected.expected_character_revision = committed.committed_character_revision();
        if fresh != expected
            || !logout_owner(&runtime, &fresh, actor, session, end)
            || !states.current_cooldown_transport(actor, session, fresh.connection_generation.get())
            || states.get(&runtime, actor, session) != Some(&prepared.before)
            || !states.pending_familiar_logouts.contains(&prepared)
        {
            return FamiliarLogoutSave::Unknown;
        }
        states.pending_familiar_logouts.retain(|v| v != &prepared);
        FamiliarLogoutSave::Saved
    }

    /// Logout preflight and control loss resolve only an ACTIVE transport's
    /// retained logout. A grace-expiry marker belongs to its existing epoch owner.
    pub(in crate::gameplay_transport) async fn reconcile_pending_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let original = self
            .states
            .spell_states
            .lock()
            .await
            .pending_familiar_logouts
            .iter()
            .find(|p| p.actor == actor && p.session == session)
            .cloned();
        let Some(original) = original else {
            return true;
        };
        matches!(original.end, FamiliarActorEnd::Logout(..))
            && self.reconcile_familiar_actor_end(original).await.is_some()
    }

    async fn reconcile_familiar_actor_end(
        &self,
        original: PreparedFamiliarLogout,
    ) -> Option<FamiliarCleanEndResolution> {
        let (actor, session, end) = (original.actor, original.session, original.end);
        let fresh = self
            .familiar_logout_fence(session, end)
            .await
            .into_save()
            .ok()?;
        if !same_familiar_writer(original.fence, fresh) {
            return None;
        }
        let resolution = self
            .root
            .reconcile_familiar_clean_end(self.character, original.fence, original.request.clone())
            .await
            .ok()?;
        // The historical receipt is never current authority. Re-read the
        // session/lease/scope independently; unrelated Character writes may have
        // advanced its global revision without changing this familiar result.
        let fresh = self
            .familiar_logout_fence(session, end)
            .await
            .into_save()
            .ok()?;
        let minimum_revision = match &resolution {
            FamiliarCleanEndResolution::Committed(revision) => *revision,
            FamiliarCleanEndResolution::Absent => original.fence.expected_character_revision,
        };
        if !same_familiar_writer(original.fence, fresh)
            || fresh.expected_character_revision.get() < minimum_revision.get()
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !logout_owner(&runtime, &fresh, actor, session, end)
            || !states.current_cooldown_transport(actor, session, fresh.connection_generation.get())
            || runtime.content_pin().server_artifact_digest() != original.request.policy_digest
            || states.get(&runtime, actor, session).is_none()
        {
            return None;
        }
        let index = states
            .pending_familiar_logouts
            .iter()
            .position(|p| p == &original)?;
        // Consume only the proven outcome of this exact original. In particular,
        // never install its old PlayerSpellState over the current live state.
        states.pending_familiar_logouts.remove(index);
        Some(resolution)
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn test_familiar_clean_end_probe<
        F: std::future::Future,
    >(
        &self,
        future: F,
        unknown_after_commit: Option<bool>,
    ) -> (F::Output, usize) {
        FAMILIAR_CLEAN_END_WRITES
            .scope(
                std::cell::Cell::new(0),
                FAMILIAR_CLEAN_END_FAULT.scope(unknown_after_commit, async {
                    let result = future.await;
                    let writes = FAMILIAR_CLEAN_END_WRITES.with(std::cell::Cell::get);
                    (result, writes)
                }),
            )
            .await
    }
    fn first_active_familiar_profile(&self) -> Option<&crate::spell::native::CompiledNativeSpell> {
        let mut index = 1;
        loop {
            let (spell, active) = self.spells.source_indexed(NonZeroU32::new(index)?)?;
            if active
                && let Execution::NativeProfile(profile) = &spell.execution
                && profile.spell()["execution"]["native_behavior"]["key"] == "familiar_summon"
            {
                return Some(profile);
            }
            index = index.checked_add(1)?;
        }
    }
    async fn familiar_logout_fence(
        &self,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> FamiliarFenceRead<CurrentCharacterGameplayFence> {
        self.read_familiar_logout_fence(session, end)
            .await
            .unwrap_or(FamiliarFenceRead::Unavailable)
    }

    async fn read_familiar_logout_fence(
        &self,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> Result<FamiliarFenceRead<CurrentCharacterGameplayFence>, DurabilityError> {
        use crate::durability::character_authority::CharacterAuthorityError;

        let fence = self
            .root
            .read_gameplay_fence_matching(self.character, session, move |current| {
                let row = (
                    current.session_state(),
                    current
                        .current_control_loss_epoch()
                        .map(|epoch| epoch.get()),
                    current.current_transport(),
                );
                familiar_end_read(end, Some(row)) == FamiliarFenceRead::Proven(())
            })
            .await
            .map_err(|error| match error {
                CharacterAuthorityError::Unavailable(error) => error,
                _ => DurabilityError::Unavailable,
            })?;
        Ok(fence.map_or(FamiliarFenceRead::Mismatch, FamiliarFenceRead::Proven))
    }
    async fn read_familiar_equipment_speed(
        &self,
        fence: &CurrentCharacterGameplayFence,
        owned: &OwnedCastFacts,
        content: &NativeGameplayState,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<
        super::super::equipment_move::equipment_effects_owner::WornEquipmentSpeed,
        FamiliarLoginError,
    > {
        let item_fence = fence.item_fence();
        let read = loop {
            if let Some(budget) = budget {
                budget
                    .check_deadline()
                    .map_err(|error| FamiliarLoginError::Preparation("equipment_speed", error))?;
            }
            match self
                .root
                .read_movement_equipment(
                    self.character,
                    self.holder,
                    &item_fence,
                    content.source_digest(),
                )
                .await
            {
                Ok(read) => break read,
                Err(EquipmentError::Durability(error))
                    if familiar_checkout_unavailable(&error)
                        && let Some(budget) = budget
                        && budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await => {}
                Err(error) => return Err(FamiliarLoginError::equipment("equipment_speed", error)),
            }
        };
        // Both are stored rows: a stored cast begins once the gear is saved.
        if read.fence() != &item_fence || read.equipment() != owned.equipment() {
            return Err(FamiliarLoginError::Refused("equipment_speed"));
        }
        super::super::equipment_move::equipment_effects_owner::speed_term_with_imbuements(
            read.equipment(),
            content,
            read.imbuements(),
            self.imbuement_availability(Some(fence.game_session_id)),
        )
        .ok_or(FamiliarLoginError::Refused("equipment_speed"))
    }

    /// Real Cast path. Its facts/config ports must be registered current owner reads. External
    /// Premium/VIP/God input cannot be invented by this adapter. Locks stay runtime→states across
    /// only bounded SQL passes, never an external API call; existing DB fences are rechecked in TX.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn cast_durable_familiar(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        content: &NativeGameplayState,
        owned: &OwnedCastFacts,
        source: &impl CurrentFamiliarSourceOwner,
    ) -> Option<SpellCastOutcome> {
        let (spell, active) = self.spells.source_indexed(intent.spell)?;
        let Execution::NativeProfile(profile) = &spell.execution else {
            return None;
        };
        if profile.spell()["execution"]["native_behavior"]["key"] != "familiar_summon" {
            return None;
        }
        if !active || intent.target != SpellTarget::None || intent.aim_at_target || command_id == 0
        {
            return Some(SpellCastOutcome::rejected());
        }
        let Some(fence) =
            crate::gameplay_transport::character_gameplay_fence::current(self, session, false)
                .await
        else {
            return Some(SpellCastOutcome::rejected());
        };
        let Ok(Some(progression)) = self
            .root
            .read_character_progression(self.character, fence.character_id)
            .await
        else {
            return Some(SpellCastOutcome::rejected());
        };
        let Ok(loaded) = self
            .root
            .read_character_familiar_state(self.character, fence.character_id)
            .await
        else {
            return Some(SpellCastOutcome::rejected());
        };
        let Ok(unix) = self.root.read_familiar_unix_time(self.character).await else {
            return Some(SpellCastOutcome::rejected());
        };
        let speed = self
            .read_familiar_equipment_speed(&fence, owned, content, None)
            .await;
        let now = self.owner_now();
        let runtime = self.runtime.lock().await;
        let _measurement = FamiliarOwnerTurnMeasurement(std::time::Instant::now());
        let mut states = self.states.spell_states.lock().await;
        if !current_owner(&runtime, &fence, actor, session)
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || owned.binding().actor != actor
            || owned.binding().session != session
            || owned.binding().character != *fence.character_id.as_bytes()
            || owned.binding().character_revision != fence.expected_character_revision.get()
            || owned.binding().lease_generation != fence.character_lease_generation
            || owned.binding().connection_generation != fence.connection_generation.get()
        {
            return Some(SpellCastOutcome::rejected());
        }
        let command = CommandRef::new(session, CommandId::new(command_id).ok()?);
        let retained = states
            .pending_familiars
            .iter()
            .position(|marker| marker.is_for(actor, session));
        let prepared = if let Some(index) = retained {
            let marker = &mut states.pending_familiars[index];
            if marker.command != command || marker.intent != *intent {
                return Some(SpellCastOutcome::rejected());
            }
            // The lane is held and resolved, so only a writer's own pass can hold the attempt.
            let prepared = marker.attempt.take()?;
            if states.get(&runtime, actor, session) != Some(&prepared.before) {
                states.pending_familiars[index].attempt = Some(prepared);
                return Some(SpellCastOutcome::rejected());
            }
            prepared
        } else {
            let Some(state) = states.get(&runtime, actor, session) else {
                return Some(SpellCastOutcome::rejected());
            };
            let Ok(caster) = owned.caster(
                state,
                spell,
                content,
                crate::spell::harmony::HarmonyMultiplier::ONE,
                now.get(),
            ) else {
                return Some(SpellCastOutcome::rejected());
            };
            let Ok(position) = runtime.read_actor_position(actor) else {
                return Some(SpellCastOutcome::rejected());
            };
            let pos = position.position();
            let cell = crate::spell::chain::TilePosition {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            };
            let operational = OperationalCastFacts {
                caster_position: cell,
                target_position: None,
                target: None,
                line_of_sight_clear: None,
                direction_available: false,
                wheel_unlocked: None,
                in_protection_zone: false,
                target_tile_solid: None,
                target_tile_creature: None,
            };
            // Engine cooldown and cost gates run before the summon callback,
            // even when a currently active summon would fill the slot.
            if let Err(disposition) = crate::spell::cast::admit_condition_gates(state, spell, now)
                .and_then(|()| {
                    crate::spell::resolve_native_callback_common(
                        spell,
                        &caster,
                        &state.cooldowns,
                        now,
                        &operational,
                    )
                    .map(|_| ())
                    .map_err(|error| crate::spell::cast::disposition(&error))
                })
            {
                return Some(SpellCastOutcome {
                    disposition,
                    ..SpellCastOutcome::rejected()
                });
            }
            let Some(settings) = source
                .read_current(owned.binding(), now.get())
                .filter(|p| p.current(owned.binding(), now.get()))
            else {
                return Some(SpellCastOutcome::rejected());
            };
            if settings.value.benefit_use != FamiliarBenefitUse::CurrentEligibility {
                return Some(SpellCastOutcome::rejected());
            }
            let raw = nonce(b"oteryn:familiar-cast:v1", actor, session, command_id);
            let revisions = crate::ability::RevisionSet::new(
                &progression.context.ruleset,
                &progression.context.content,
                &progression.policy_revision,
                "source:familiar-r20",
                &progression.context.simulation,
            )
            .ok()?;
            let occurrence_id: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
            let occurrence = crate::ability::AbilityOccurrence::new(
                &format!("familiar:{occurrence_id}"),
                revisions,
            )
            .ok()?;
            let binding = CastBinding {
                spell: profile.clone(),
                caster: actor,
                attacker: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .ok()?,
                command,
                occurrence,
                parent_binding: serde_json::to_vec(profile.spell()).ok()?,
                cast_at: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
                cast_position: cell,
                cast_snapshot: None,
            };
            let value = &settings.value;
            if value.premium != caster.premium.is_current() {
                return Some(SpellCastOutcome::rejected());
            }
            let Ok(equipment_speed) = speed else {
                return Some(SpellCastOutcome::rejected());
            };
            let facts = FamiliarOwnerFacts {
                vocation: base_familiar_vocation(caster.vocation).to_owned(),
                premium: Some(caster.premium.is_current()),
                level: caster.level,
                account_at_least_god: value.account_at_least_god,
                current_speed: i32::from(
                    crate::spell::actor_conditions::movement_speed_with_worn_equipment(
                        state,
                        now.get(),
                        0,
                        equipment_speed.current(),
                    ),
                ),
                familiar_minutes: value.familiar_minutes,
                vip: value.vip,
                vip_reduction_minutes: value.vip_reduction_minutes,
                cooldown_rate: value.cooldown_rate,
                state: loaded.state().clone(),
                checkpoint_committed_at_ms: loaded.checkpoint_committed_at_ms(),
                lifecycle_writer:
                    crate::durability::character_familiar::FamiliarLifecycleWriter::from_fence(
                        &fence,
                    )
                    .ok()?,
                lever_boss_room:
                    crate::spell::companion_lifecycle::LeverBossRoomMembership::of_current_scope(
                        &fence.runtime_scope,
                    ),
            };
            let Ok(mut familiar) = prepare_familiar(
                &runtime,
                self.movement_cells(),
                binding,
                FamiliarEvent::Cast,
                &facts,
                unix,
                None,
            ) else {
                return Some(SpellCastOutcome::rejected());
            };
            let Ok(mut paid) = crate::spell::cast::prepare_native_owner_cast_with_caster(
                state,
                spell,
                &operational,
                crate::spell::native::Facts::Companion(&CompanionFacts::Familiar(
                    familiar.facts().clone(),
                )),
                now,
                &mut |_, _| 0,
                &caster,
            ) else {
                return Some(SpellCastOutcome::rejected());
            };
            let Ok(anchor) =
                finish_familiar_payment(state, &mut paid.next, &mut familiar, self.spells, now)
            else {
                return Some(SpellCastOutcome::rejected());
            };
            let digest: [u8; 32] = Sha256::digest(serde_json::to_vec(profile.spell()).ok()?).into();
            let request = familiar.state_request(
                FamiliarStateOccurrence::from_bytes(raw).ok()?,
                progression.context.content.clone(),
                progression.policy_revision.clone(),
                digest,
            )?;
            let Some(formula) = content.training_formula() else {
                return Some(SpellCastOutcome::rejected());
            };
            let Ok(training) = state.prepare_paid_training(
                &paid.next,
                &anchor,
                formula,
                BuildOccurrence::from_bytes(nonce(
                    b"oteryn:familiar-training:v1",
                    actor,
                    session,
                    command_id,
                ))
                .ok()?,
                now.get(),
            ) else {
                return Some(SpellCastOutcome::rejected());
            };
            let prepared = PreparedFamiliarCast {
                actor,
                session,
                command_id,
                intent: *intent,
                spell_index: intent.spell,
                fence,
                request,
                familiar,
                before: state.clone(),
                paid: paid.next,
                anchor,
                facts_binding: owned.binding().clone(),
                settings,
                training,
                touches: None,
                physical: None,
            };
            if states.pending_familiars.try_reserve(1).is_err() {
                return Some(SpellCastOutcome::rejected());
            }
            // The marker exists from preparation on; the attempt itself travels with the pass.
            states.pending_familiars.push(super::PendingSpellMarker {
                actor,
                session,
                command,
                intent: *intent,
                attempt: None,
            });
            prepared
        };
        let intent = prepared.intent;
        // A cancelled pass parks what it holds, so the marker is always settled (§1.6). The
        // pass takes `prepared` with no await before its commit window.
        let mut writer = SpellWriterPass::new(
            permit,
            None,
            UnresolvedSpellCommit::park_familiar,
            UnresolvedSpellCommit::park_vacant(
                super::native_combat_cast::ParkedMarkerKind::Familiar,
                actor,
                session,
            ),
        );
        let (outcome, leftover) = self
            .finish_familiar_cast(
                &mut writer,
                runtime,
                states,
                prepared,
                content,
                source,
                owned.binding(),
            )
            .await;
        *writer.parts().1 = leftover;
        let mut states = self.states.spell_states.lock().await;
        let (leftover, parked) = writer.finish();
        super::PendingSpellMarker::settle(
            &mut states.pending_familiars,
            actor,
            session,
            command,
            intent,
            leftover,
            parked,
        );
        Some(outcome)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    /// One writer pass (§1.6): S under the held guards, which it then releases; COMMIT with only
    /// the lane held; a fallible phase 1 and an infallible phase 2 under re-taken guards. It
    /// returns the attempt it still holds, or `None` once installed, released or parked. Across
    /// an await outside a commit window, the attempt stays in the writer pass.
    async fn finish_familiar_cast(
        &self,
        writer: &mut SpellWriterPass<'_, PreparedFamiliarCast>,
        mut runtime_guard: tokio::sync::MutexGuard<'_, crate::foundation::ChannelRuntimeV1>,
        mut states_guard: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        mut prepared: PreparedFamiliarCast,
        content: &NativeGameplayState,
        source: &impl CurrentFamiliarSourceOwner,
        actual_binding: &CastFactsBinding,
    ) -> (SpellCastOutcome, Option<PreparedFamiliarCast>) {
        macro_rules! keep {
            () => {
                return (SpellCastOutcome::rejected(), Some(prepared))
            };
        }
        let now = self.owner_now();
        let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
        if states.get(runtime, prepared.actor, prepared.session) != Some(&prepared.before)
            || !current_owner(runtime, &prepared.fence, prepared.actor, prepared.session)
            || prepared
                .familiar
                .validate_current(runtime, prepared.familiar.owner_facts())
                .is_err()
        {
            keep!();
        }
        let mut expected_binding = prepared.facts_binding.clone();
        expected_binding.character_revision = actual_binding.character_revision;
        if actual_binding != &expected_binding {
            keep!();
        }
        let settings = source
            .read_current(actual_binding, now.get())
            .filter(|v| v.current(actual_binding, now.get()));
        // Eligibility is required for a NEW mutation. A genuine already-paid original
        // completes under current actor/session/lease/scope/Content without a second grant.
        let allow_new_mutation = settings.as_ref().is_some_and(|settings| {
            settings.value == prepared.settings.value
                && settings.authority_revision == prepared.settings.authority_revision
        });
        let binding = prepared.familiar.binding();
        let mut batch = crate::spell::combat_batch::OwnerCombatBatch {
            caster: prepared.actor,
            attacker: binding.attacker,
            current_lease_generation: prepared.fence.character_lease_generation,
            command: binding.command,
            occurrence: binding.occurrence.clone().into(),
            binding: binding.parent_binding.clone(),
            anchor: Some(prepared.anchor.clone()),
            now_us: Some(
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                    binding.cast_at.get(),
                ),
            ),
            now_ms: binding.cast_at.get() / 1000,
            effects: Vec::new(),
            deferred: None,
        };
        let touches = match prepared.touches.as_ref() {
            Some(touches) => {
                let Some(physical) = prepared.physical.as_ref() else {
                    keep!();
                };
                batch = physical.batch().clone();
                touches.clone()
            }
            None => match crate::foundation::QualifiedCompanionTouches::bind(
                &mut batch,
                prepared.familiar.reservation_snapshots(),
            ) {
                Ok(touches) => touches,
                Err(_) => keep!(),
            },
        };
        // Reserve all physical batch/timer capacity while these same owners remain held.
        // The genuine training receipt can update only the paid successor after COMMIT.
        let Ok(mut base_preflight) =
            super::stage_player_batch(runtime, states, &batch, Some(prepared.paid.clone()))
        else {
            keep!();
        };
        if base_preflight.validate_current(runtime, states).is_err() {
            keep!();
        }
        let Ok(mut staged) = runtime.stage_spell_batch_with_companion_touches(&batch, &touches)
        else {
            keep!();
        };
        if !staged.will_apply() {
            keep!();
        }
        let Ok(stamp) = runtime.issue_owner_work() else {
            keep!();
        };
        let Ok(schedules) = prepared.familiar.schedules(binding.cast_at, 0) else {
            keep!();
        };
        let requests = schedules
            .into_iter()
            .map(|schedule| ScheduleRequest {
                occurrence: SpellTimerOccurrence {
                    command: binding.command,
                    phase: schedule.phase,
                },
                due: schedule.due,
                payload: TimerPayload::Familiar(schedule.saved),
            })
            .collect();
        let Some(timers) = states.spell_timers.as_ref() else {
            keep!();
        };
        let Ok(owner_fence) = runtime.owner_fence() else {
            keep!();
        };
        let Ok(reservation) = timers.schedule_reservation(owner_fence, stamp, requests) else {
            keep!();
        };
        let Ok(timer_preflight) =
            timers.preflight_familiar_install(owner_fence, stamp, reservation, &prepared.familiar)
        else {
            keep!();
        };
        let profile = binding.spell.spell();
        let (Some(key), Some(revision)) = (
            profile["identity"]["key"].as_str(),
            profile["identity"]["revision"].as_str(),
        ) else {
            keep!();
        };
        let Ok(cost_binding) =
            familiar_cost_binding(&prepared.before, &prepared.paid, &prepared.anchor)
        else {
            keep!();
        };
        let cost = SpellItemTransactionRequest {
            swing_ordinal: None,
            command: binding.command,
            spell: TypedDefinitionRef {
                family: "Spell".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            },
            catalog_digest: content.source_digest(),
            transaction_id: nonce(
                b"oteryn:familiar-cost-tx:v1",
                prepared.actor,
                prepared.session,
                prepared.command_id,
            ),
            event_id: nonce(
                b"oteryn:familiar-cost-event:v1",
                prepared.actor,
                prepared.session,
                prepared.command_id,
            ),
            cost: cost_binding,
            caster_origin: None,
            operations: Vec::new(),
            companion: None,
            direct_companion: None,
        };
        let Some(formula) = content.training_formula() else {
            keep!();
        };
        let training_request = prepared
            .training
            .request()
            .cloned()
            .map(|request| (request, formula.clone()));
        if let Some(original) = prepared.physical.as_ref() {
            if runtime.validate_staged_spell_batch(original).is_err() {
                keep!();
            }
        } else if prepared.familiar.reserve_physical(runtime).is_err() {
            keep!();
        }
        if runtime.reserve_spell_batch(&mut staged).is_err() {
            // No SQL has started. A matching new fixed-slot reservation may be returned.
            let _ = prepared.familiar.rollback_physical(runtime);
            keep!();
        }
        // Retain the exact real touched-slot seal BEFORE the first committing await.
        // These clones allocate only before SQL; the physical pending_owner data lives
        // in the actual caster and companion slots, and dropping this data releases none.
        prepared.touches = Some(touches);
        prepared.physical = Some(staged.clone());
        let fence = prepared.fence;
        let request = prepared.request.clone();
        let (actor, session) = (prepared.actor, prepared.session);
        // Lock order (§1.2): no Channel guard is held across COMMIT; the reservations above keep
        // the real fixed slots sealed, and phase 1 re-checks everything else.
        drop((runtime_guard, states_guard));
        let mut window = writer
            .permit()
            .open_commit_window(prepared, UnresolvedSpellCommit::park_familiar);
        let commit_result = if allow_new_mutation {
            self.root
                .commit_familiar_spell_in_window(
                    &mut window,
                    self.character,
                    self.holder,
                    fence,
                    request,
                    cost,
                    training_request,
                )
                .await
        } else {
            self.root
                .reconcile_familiar_spell_in_window(
                    &mut window,
                    self.character,
                    self.holder,
                    fence,
                    request,
                    cost,
                    training_request,
                )
                .await
        };
        let committed = match commit_result {
            Ok(value) => value,
            Err(error) => {
                let prepared = match window.reclaim_uncommitted() {
                    Ok(prepared) => prepared,
                    // COMMIT was called with an unknown outcome: the window parks the attempt.
                    Err(window) => {
                        window.park();
                        return (SpellCastOutcome::rejected(), None);
                    }
                };
                if !definite_familiar_rejection(&error) {
                    return (SpellCastOutcome::rejected(), Some(prepared));
                }
                let slot = writer.parts().1;
                let held = slot.insert(prepared);
                let mut runtime = self.runtime.lock().await;
                let released = held.familiar.rollback_physical(&mut runtime).is_ok()
                    && runtime
                        .release_definitely_uncommitted_spell_batch(&staged)
                        .is_ok();
                return (
                    SpellCastOutcome::rejected(),
                    slot.take().filter(|_| !released),
                );
            }
        };
        if matches!(
            committed,
            crate::durability::character_familiar::FamiliarSpellCommit::Reconciled { .. }
        ) {
            window.mark_already_committed();
        }
        // From here the decision is durable: every exit below parks the attempt in the lane.
        let Some(receipt) = committed.familiar() else {
            return (SpellCastOutcome::rejected(), None);
        };
        if committed.cost().is_none() || !receipt.matches_request(&fence, &window.attempt().request)
        {
            return (SpellCastOutcome::rejected(), None);
        }
        let expected_revision = committed
            .training()
            .map(|value| value.committed_character_revision)
            .unwrap_or_else(|| receipt.committed_character_revision());
        // History never renews authority. Re-read the independently current admission/root fence.
        let Some(fresh_fence) =
            crate::gameplay_transport::character_gameplay_fence::current(self, session, false)
                .await
        else {
            return (SpellCastOutcome::rejected(), None);
        };
        let mut expected_fence = fence;
        expected_fence.expected_character_revision = expected_revision;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let (runtime, states) = (&mut *runtime, &mut *states);
        // Phase 1: every fallible check, against the attempt the window still owns.
        let attempt = window.attempt();
        if fresh_fence != expected_fence
            || !current_owner(runtime, &fresh_fence, actor, session)
            || states.get(runtime, actor, session) != Some(&attempt.before)
        {
            return (SpellCastOutcome::rejected(), None);
        }
        // The genuine source COMMIT already accepted this exact original occurrence.
        // Commercial expiry now cannot retract its paid successor. Fresh full durable
        // and physical fences above still gate installation independently from history.
        let Ok(qualified_paid) = attempt
            .training
            .check_install(
                &attempt.before,
                &attempt.paid,
                &attempt.anchor,
                committed.training(),
            )
            .and_then(|()| attempt.training.qualified_preview(&attempt.paid))
        else {
            return (SpellCastOutcome::rejected(), None);
        };
        if base_preflight
            .check_rebind_training(runtime, states, &qualified_paid)
            .is_err()
            || runtime.check_companion_touch_release(&staged).is_err()
        {
            return (SpellCastOutcome::rejected(), None);
        }
        let Ok(checked_familiar) = check_commit_familiar(
            runtime,
            &attempt.familiar,
            attempt.familiar.owner_facts(),
            &attempt.fence,
            Some(&attempt.request),
            Some(receipt),
            Some(&staged),
        ) else {
            return (SpellCastOutcome::rejected(), None);
        };
        if timer_preflight
            .check_finalize(checked_familiar.receipt())
            .is_err()
        {
            return (SpellCastOutcome::rejected(), None);
        }
        let Ok(checked_batch) =
            super::check_committed_owner_batch(runtime, states, &staged, Some(&base_preflight))
        else {
            return (SpellCastOutcome::rejected(), None);
        };
        // Phase 2: no fallible step, allocation or await remains.
        let prepared = window.install();
        base_preflight.install_rebind_training(qualified_paid);
        runtime.install_companion_touch_release(&mut staged);
        install_familiar(runtime, prepared.familiar, checked_familiar);
        let validated_timer = timer_preflight.install_finalized();
        super::install_owner_batch(runtime, states, staged, Some(base_preflight), checked_batch);
        states
            .spell_timers
            .as_mut()
            .expect("held timer owner exists")
            .install_familiar_preflighted(validated_timer);
        let next = states
            .get(runtime, actor, session)
            .expect("same owner contains committed familiar caster");

        (
            SpellCastOutcome {
                refusal_detail: None,
                disposition: SpellCastDisposition::Cast,
                vitals: Some((next.revision(), next.vitals())),
            },
            None,
        )
    }
}

/// Administrative false is explicit current ordinary-group data. Missing group/God ownership
/// remains Unknown; no inferred player type or unauthenticated client flag supplies this port.
pub trait CurrentFamiliarAdministrativeOwner: source_registration::Registered {
    fn read_current_group(
        &self,
        binding: &CastFactsBinding,
        now_micros: u64,
    ) -> Option<CurrentProjection<bool>>;
}
/// Uses the same actual Premium producer as cast eligibility. Canary Player::isVip is the
/// qualified config flag AND current Premium, so this adapter creates no independent VIP grant.
pub struct FamiliarSourceAdapter<'a, P, A> {
    pub config: &'a crate::content::spell_familiar_config::CompiledFamiliarConfig,
    pub premium: &'a P,
    pub administrative: &'a A,
}
impl<P, A> source_registration::Registered for FamiliarSourceAdapter<'_, P, A> {}
impl<
    P: super::super::spell_access_facts::CurrentSpellAccessOwner,
    A: CurrentFamiliarAdministrativeOwner,
> CurrentFamiliarSourceOwner for FamiliarSourceAdapter<'_, P, A>
{
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        self.read_settings(binding, now, false)
    }

    fn read_for_restore(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        self.read_settings(binding, now, true)
    }
}

impl<
    P: super::super::spell_access_facts::CurrentSpellAccessOwner,
    A: CurrentFamiliarAdministrativeOwner,
> FamiliarSourceAdapter<'_, P, A>
{
    fn read_settings(
        &self,
        binding: &CastFactsBinding,
        now: u64,
        restoring: bool,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        if self.config.source_digest() != binding.content_digest {
            return None;
        }
        let premium = self
            .premium
            .read_current(binding, now)
            .ok()?
            .premium
            .filter(|proof| proof.current(binding, now));
        let group = self.administrative.read_current_group(binding, now)?;
        if !group.current(binding, now) {
            return None;
        }
        let (benefit_use, premium, premium_revision, valid_until_micros) = match premium {
            Some(proof) => (
                FamiliarBenefitUse::CurrentEligibility,
                proof.value,
                proof.authority_revision,
                proof.valid_until_micros.min(group.valid_until_micros),
            ),
            None if restoring => match self
                .premium
                .read_familiar_restore_denial(binding, now)
                .filter(|proof| proof.current(binding, now))
            {
                Some(proof) => (
                    FamiliarBenefitUse::RestoreDenied,
                    false,
                    proof.authority_revision,
                    proof.valid_until_micros.min(group.valid_until_micros),
                ),
                // Unresolved Premium leaves the durable look decision intact.
                None => (
                    FamiliarBenefitUse::RestoreWithoutPremium,
                    false,
                    0,
                    group.valid_until_micros,
                ),
            },
            None => return None,
        };
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: group.authority_revision,
            valid_until_micros,
            value: FamiliarSourceSettings {
                benefit_use,
                account_at_least_god: group.value,
                premium,
                premium_revision,
                familiar_minutes: self.config.familiar_minutes(),
                vip: self.config.vip_enabled() && premium,
                vip_reduction_minutes: self.config.vip_reduction_minutes(),
                cooldown_rate: self.config.cooldown_rate(),
            },
        })
    }
}

/// Retained actual owner-event intent. It contains immutable preparation/snapshots only,
/// never admission authority or a second creature owner; a retry revalidates current owners.
#[derive(Debug, Clone)]
pub struct PreparedFamiliarLifecycle {
    actor: ExactActorRef,
    session: GameSessionId,
    spell_index: NonZeroU32,
    fence: CurrentCharacterGameplayFence,
    request: Option<FamiliarStateRequest>,
    familiar: crate::spell::companion_lifecycle::PreparedLifecycleFamiliar,
    before: PlayerSpellState,
    login_successor: Option<PlayerSpellState>,
    facts_binding: CastFactsBinding,
    settings: CurrentProjection<FamiliarSourceSettings>,
    affected_actors: Vec<ExactActorRef>,
    source_event_id: [u8; 16],
    source_binding_digest: [u8; 32],
    reservation: Option<crate::foundation::SourceActorReservation>,
}
impl crate::foundation::source_reservation_seal::Sealed for PreparedFamiliarLifecycle {}
impl crate::foundation::SourceActorReservationProof for PreparedFamiliarLifecycle {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.session)
    }
    fn event_identity(&self) -> [u8; 16] {
        self.source_event_id
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.source_binding_digest
    }
    fn affected_actors(&self) -> &[ExactActorRef] {
        &self.affected_actors
    }
    fn current_for(&self, runtime: &crate::foundation::ChannelRuntimeV1) -> bool {
        current_owner(runtime, &self.fence, self.actor, self.session)
            && runtime.content_pin().server_artifact_digest() == self.facts_binding.content_digest
            && runtime
                .owner_fence()
                .is_ok_and(|f| f.accepts_stamp(self.familiar.binding().stamp()))
            && self
                .familiar
                .validate_current(runtime, self.familiar.owner_facts())
                .is_ok()
    }
}

/// Only server owner callbacks pass these actual source results. None is a wire command.
pub enum FamiliarOwnerEvent<'a> {
    Login(
        &'a crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
        CurrentCharacterGameplayFence,
    ),
    Advance(&'a crate::durability::character_progression::CommittedExperienceAward),
    Death(&'a crate::foundation::RuntimeCorpseProjection),
    /// #2199 Codex P2 4302041461: the Channel owner's return of the familiar this session's
    /// Login stored because no tile was free; its waiting row is re-proved under the fence.
    Return,
    /// #2199 Codex P2 4302737307: the due lifetime expiry of this live familiar, found in the
    /// actual timer lane. The fenced lifecycle write closes its row before the despawn.
    Expiry {
        creature: ExactActorRef,
        lifecycle_epoch: u64,
    },
    /// #2199 Codex P1 4303261095: the owner's settled death `occurrence` ends this live
    /// familiar before the respawn. The fenced lifecycle write closes its row (remaining 0)
    /// before the despawn.
    OwnerDeath {
        occurrence: crate::durability::character_death::PlayerDeathOccurrence,
        creature: ExactActorRef,
        lifecycle_epoch: u64,
    },
}
fn matches_owner_event(
    binding: &crate::spell::companion_lifecycle::FamiliarLifecycleBinding,
    event: &FamiliarOwnerEvent<'_>,
) -> bool {
    use crate::spell::companion_lifecycle::FamiliarLifecycleOrigin as Origin;
    match (binding.origin(), event) {
        (Origin::Login { session }, FamiliarOwnerEvent::Login(value, _)) => {
            *session == value.binding().candidate_session
        }
        (
            Origin::Advance {
                occurrence,
                committed_character_revision,
                ..
            },
            FamiliarOwnerEvent::Advance(value),
        ) => {
            *occurrence == value.occurrence
                && *committed_character_revision == value.committed_character_revision.get()
        }
        (Origin::Death { occurrence }, FamiliarOwnerEvent::Death(value)) => {
            occurrence == value.occurrence()
        }
        (Origin::Return { session, .. }, FamiliarOwnerEvent::Return) => {
            *session == binding.session()
        }
        (
            Origin::Expiry {
                creature,
                lifecycle_epoch,
            },
            FamiliarOwnerEvent::Expiry {
                creature: event_creature,
                lifecycle_epoch: event_epoch,
            },
        ) => creature == event_creature && lifecycle_epoch == event_epoch,
        (
            Origin::OwnerDeath {
                occurrence,
                creature,
                lifecycle_epoch,
            },
            FamiliarOwnerEvent::OwnerDeath {
                occurrence: event_occurrence,
                creature: event_creature,
                lifecycle_epoch: event_epoch,
            },
        ) => {
            occurrence == event_occurrence
                && creature == event_creature
                && lifecycle_epoch == event_epoch
        }
        _ => false,
    }
}
fn lifecycle_nonce(
    binding: &crate::spell::companion_lifecycle::FamiliarLifecycleBinding,
) -> [u8; 16] {
    use crate::spell::companion_lifecycle::FamiliarLifecycleOrigin as Origin;
    let mut hash = Sha256::new()
        .chain_update(b"oteryn:familiar-owner-event:v1")
        .chain_update(binding.owner().placement_identity())
        .chain_update(binding.session().as_bytes());
    match binding.origin() {
        Origin::Login { session } => {
            hash.update([0]);
            hash.update(session.as_bytes());
        }
        Origin::Advance {
            occurrence,
            committed_character_revision,
            ..
        } => {
            hash.update([1]);
            hash.update(occurrence.as_bytes());
            hash.update(committed_character_revision.to_be_bytes());
        }
        Origin::Death { occurrence } => {
            hash.update([2]);
            hash.update(occurrence.actor().placement_identity());
            hash.update(occurrence.commit_binding());
        }
        Origin::Return {
            session,
            waiting_epoch,
        } => {
            hash.update([3]);
            hash.update(session.as_bytes());
            hash.update(waiting_epoch.to_be_bytes());
        }
        Origin::Expiry {
            creature,
            lifecycle_epoch,
        } => {
            hash.update([4]);
            hash.update(creature.placement_identity());
            hash.update(lifecycle_epoch.to_be_bytes());
        }
        Origin::OwnerDeath {
            occurrence,
            creature,
            lifecycle_epoch,
        } => {
            hash.update([5]);
            hash.update(occurrence.as_bytes());
            hash.update(creature.placement_identity());
            hash.update(lifecycle_epoch.to_be_bytes());
        }
    }
    hash.update(
        binding.spell().spell()["identity"]["key"]
            .as_str()
            .unwrap_or("")
            .as_bytes(),
    );
    let value = hash.finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&value[..16]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}
/// A failed write may already have committed. Only its known pre-BEGIN
/// checkout miss can retry the retained intent.
#[derive(Debug)]
pub(in crate::gameplay_transport) enum FamiliarLoginError {
    Refused(&'static str),
    Preparation(&'static str, DurabilityError),
    ProgressionRefused(&'static str, CharacterProgressionError),
    Write(CharacterProgressionError),
    WriteCheckoutUnavailable,
    /// A PvP hit or spell batch holds the player; nothing was written for this attempt.
    OwnerReserved,
    RespawnDeferred,
    FinalFence(DurabilityError),
}

impl FamiliarLoginError {
    fn progression(stage: &'static str, error: CharacterProgressionError) -> Self {
        match error {
            CharacterProgressionError::Unavailable(error) => Self::Preparation(stage, error),
            error => Self::ProgressionRefused(stage, error),
        }
    }

    fn equipment(stage: &'static str, error: EquipmentError) -> Self {
        match error {
            EquipmentError::Durability(error) => Self::Preparation(stage, error),
            EquipmentError::Database(error) => Self::Preparation(stage, error.into()),
            EquipmentError::Rejected(_) => Self::Refused(stage),
        }
    }

    /// The Premium of the cast facts and that of the settings differ. A login reads the two one
    /// after the other, and Premium can be confirmed in between: a retry reads both again.
    fn premium_differs(restoring: bool) -> Self {
        if restoring {
            Self::Preparation("premium", DurabilityError::Unavailable)
        } else {
            Self::Refused("premium")
        }
    }

    pub(in crate::gameplay_transport) fn retryable(&self) -> bool {
        matches!(
            self,
            // The preparation reads, or repeats what is already stored. So a pass that ran out
            // of time on a busy database is asked again as well.
            Self::Preparation(_, error)
                if error.is_holder_unavailable()
                    || matches!(
                        error,
                        DurabilityError::Unavailable | DurabilityError::RootPassDeadlineExceeded
                    )
        )
    }

    fn retry_retained_finish(&self) -> bool {
        matches!(self, Self::WriteCheckoutUnavailable | Self::OwnerReserved)
            || matches!(
                self,
                Self::FinalFence(error)
                    if error.is_holder_unavailable() || matches!(error, DurabilityError::Unavailable)
            )
    }

    pub(in crate::gameplay_transport) fn unavailable(&self) -> bool {
        matches!(
            self,
            Self::Preparation(..)
                | Self::Write(CharacterProgressionError::Unavailable(_))
                | Self::WriteCheckoutUnavailable
                | Self::OwnerReserved
                | Self::FinalFence(_)
        )
    }

    pub(in crate::gameplay_transport) fn report(&self, attempt: u64) {
        // DurabilityError contains classified failures only, including for SQLx errors.
        let (stage, kind) = match self {
            Self::Refused(stage) => (*stage, "refused".to_owned()),
            Self::Preparation(stage, error) => (*stage, format!("{error:?}")),
            Self::Write(CharacterProgressionError::Unavailable(error)) => {
                ("write", format!("{error:?}"))
            }
            Self::ProgressionRefused(stage, error) => (*stage, format!("{error:?}")),
            Self::Write(error) => ("write", format!("{error:?}")),
            Self::WriteCheckoutUnavailable => ("write", "RootNotReady".to_owned()),
            Self::OwnerReserved => ("finish", "OwnerReserved".to_owned()),
            Self::RespawnDeferred => ("write", "RespawnPending".to_owned()),
            Self::FinalFence(error) => ("final_fence", format!("{error:?}")),
        };
        super::super::operator_event(&format!(
            "event=familiar_login_failure stage={stage} kind={kind} attempt={attempt}"
        ));
    }
}

impl From<()> for FamiliarLoginError {
    fn from((): ()) -> Self {
        Self::Refused("lifecycle")
    }
}

#[derive(Default)]
struct FamiliarFinishProgress {
    deadline: Option<tokio::time::Instant>,
    committed: Option<CommittedCharacterFamiliar>,
}

impl FamiliarFinishProgress {
    fn check_deadline(&self) -> Result<(), FamiliarLoginError> {
        if self
            .deadline
            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return Err(FamiliarLoginError::FinalFence(
                DurabilityError::RootPassDeadlineExceeded,
            ));
        }
        Ok(())
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Actual Login/XP/physical lethal callback composition. The root invokes this at those
    /// committed source sites, with its current account/config/equipment producers. Historical
    /// source identity and durable receipts never replace independently current owner checks.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn apply_familiar_owner_event(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        index: NonZeroU32,
        event: FamiliarOwnerEvent<'_>,
        content: &NativeGameplayState,
        owned: &OwnedCastFacts,
        source: &impl CurrentFamiliarSourceOwner,
        login_budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<crate::spell::companion_lifecycle::LifecycleFamiliarApplyReceipt, FamiliarLoginError>
    {
        use crate::spell::companion_lifecycle::{
            FamiliarLifecycleBinding, prepare_lifecycle_familiar, restore_familiar_cooldown,
        };
        let (spell, true) = self.spells.source_indexed(index).ok_or(())? else {
            return Err(().into());
        };
        let Execution::NativeProfile(profile) = &spell.execution else {
            return Err(().into());
        };
        if profile.spell()["execution"]["native_behavior"]["key"] != "familiar_summon" {
            return Err(().into());
        }
        let fence = match &event {
            FamiliarOwnerEvent::Login(_, fence) => *fence,
            _ => self.familiar_lifecycle_fence(session, login_budget).await?,
        };
        let (progression, loaded, unix) = familiar_login_checkout(
            login_budget,
            async || {
                self.root
                    .read_familiar_lifecycle_snapshot(self.character, fence.character_id)
                    .await
            },
            familiar_progression_checkout_unavailable,
        )
        .await
        .map_err(|error| FamiliarLoginError::progression("lifecycle_snapshot", error))?
        .ok_or(())?;
        // Terminal events need no equipment. Only fresh preparation uses this read.
        let is_end = matches!(
            event,
            FamiliarOwnerEvent::Death(_)
                | FamiliarOwnerEvent::Expiry { .. }
                | FamiliarOwnerEvent::OwnerDeath { .. }
        );
        let speed = if is_end {
            Ok(None)
        } else {
            self.read_familiar_equipment_speed(&fence, owned, content, login_budget)
                .await
                .map(Some)
        };
        let now = self.owner_now();
        let mut runtime = self.runtime.lock().await;
        let _measurement = FamiliarOwnerTurnMeasurement(std::time::Instant::now());
        let mut states = self.states.spell_states.lock().await;
        if !current_owner(&runtime, &fence, actor, session)
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || owned.binding().actor != actor
            || owned.binding().session != session
            || owned.binding().character != *fence.character_id.as_bytes()
            || owned.binding().character_revision != fence.expected_character_revision.get()
            || owned.binding().lease_generation != fence.character_lease_generation
            || owned.binding().connection_generation != fence.connection_generation.get()
        {
            return Err(().into());
        }
        let retained = states
            .pending_familiar_lifecycle
            .iter()
            .find(|p| p.actor == actor && p.session == session)
            .cloned();
        let mut prepared = if let Some(prepared) = retained {
            if prepared.spell_index != index
                || !matches_owner_event(prepared.familiar.binding(), &event)
                || states.get(&runtime, actor, session) != Some(&prepared.before)
            {
                return Err(().into());
            }
            prepared
        } else {
            let state = states.get(&runtime, actor, session).ok_or(())?;
            let restoring = matches!(
                event,
                FamiliarOwnerEvent::Login(..) | FamiliarOwnerEvent::Return
            );
            let caster = if is_end {
                None
            } else if restoring {
                Some(
                    owned
                        .numerical_caster(
                            state,
                            spell,
                            content,
                            crate::spell::harmony::HarmonyMultiplier::ONE,
                            now.get(),
                        )
                        .map_err(|_| ())?,
                )
            } else {
                Some(
                    owned
                        .caster(
                            state,
                            spell,
                            content,
                            crate::spell::harmony::HarmonyMultiplier::ONE,
                            now.get(),
                        )
                        .map_err(|_| ())?,
                )
            };
            let settings = if restoring {
                source.read_for_restore(owned.binding(), now.get())
            } else {
                source.read_current(owned.binding(), now.get())
            }
            .filter(|v| v.current(owned.binding(), now.get()))
            .ok_or(())?;
            let cast_premium = owned.current_premium(now.get()).map(|proof| proof.value);
            let premium = match settings.value.benefit_use {
                FamiliarBenefitUse::CurrentEligibility
                    if !is_end && cast_premium == Some(settings.value.premium) =>
                {
                    cast_premium
                }
                // The paid-cast port never projects the restore-only denial.
                FamiliarBenefitUse::RestoreDenied if restoring && cast_premium.is_none() => {
                    Some(false)
                }
                FamiliarBenefitUse::RestoreWithoutPremium
                    if restoring && cast_premium.is_none() =>
                {
                    None
                }
                FamiliarBenefitUse::NotApplicableEnd if is_end => None,
                _ => return Err(FamiliarLoginError::premium_differs(restoring)),
            };
            let equipment_speed = speed?;
            let vocation =
                crate::spell::Vocation::from_key(owned.durable_build().vocation()).ok_or(())?;
            let facts = FamiliarOwnerFacts {
                vocation: base_familiar_vocation(vocation).to_owned(),
                // The explicit NotApplicableEnd mode reaches only the source's Death and
                // Expiry branches, which never read benefit/level/speed/cooldown inputs. These
                // representation values grant no benefit; Cast/Login/Advance reject it.
                premium,
                level: caster.as_ref().map_or(0, |c| c.level),
                account_at_least_god: settings.value.account_at_least_god,
                current_speed: i32::from(
                    crate::spell::actor_conditions::movement_speed_with_worn_equipment(
                        state,
                        now.get(),
                        0,
                        equipment_speed.as_ref().map_or(0, |speed| speed.current()),
                    ),
                ),
                familiar_minutes: settings.value.familiar_minutes,
                vip: settings.value.vip,
                vip_reduction_minutes: settings.value.vip_reduction_minutes,
                cooldown_rate: settings.value.cooldown_rate,
                state: loaded.state().clone(),
                checkpoint_committed_at_ms: loaded.checkpoint_committed_at_ms(),
                lifecycle_writer:
                    crate::durability::character_familiar::FamiliarLifecycleWriter::from_fence(
                        &fence,
                    )
                    .map_err(|_| ())?,
                // #2199 Codex P1 4302326064: the current session scope resolves lever boss
                // room membership before the Login or delayed Return is prepared.
                lever_boss_room:
                    crate::spell::companion_lifecycle::LeverBossRoomMembership::of_current_scope(
                        &fence.runtime_scope,
                    ),
            };
            let stamp = runtime.issue_owner_work().map_err(|_| ())?;
            let at = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
            let binding = match &event {
                FamiliarOwnerEvent::Login(value, _) => FamiliarLifecycleBinding::from_admission(
                    &runtime,
                    profile.clone(),
                    actor,
                    fence,
                    stamp,
                    at,
                    value,
                ),
                FamiliarOwnerEvent::Advance(value) => FamiliarLifecycleBinding::from_level_advance(
                    &runtime,
                    profile.clone(),
                    actor,
                    fence,
                    stamp,
                    at,
                    value,
                ),
                FamiliarOwnerEvent::Death(value) => {
                    FamiliarLifecycleBinding::from_committed_lethal(
                        &runtime,
                        profile.clone(),
                        actor,
                        fence,
                        stamp,
                        at,
                        value,
                    )
                }
                FamiliarOwnerEvent::Return => FamiliarLifecycleBinding::from_waiting_return(
                    &runtime,
                    profile.clone(),
                    actor,
                    fence,
                    stamp,
                    at,
                    loaded.state().lifecycle_epoch,
                ),
                FamiliarOwnerEvent::Expiry {
                    creature,
                    lifecycle_epoch,
                } => FamiliarLifecycleBinding::from_due_expiry(
                    &runtime,
                    profile.clone(),
                    actor,
                    fence,
                    stamp,
                    at,
                    *creature,
                    *lifecycle_epoch,
                ),
                FamiliarOwnerEvent::OwnerDeath {
                    occurrence,
                    creature,
                    lifecycle_epoch,
                } => {
                    // The owner is still dead of this occurrence under the held owner lock.
                    if states
                        .player_death(&runtime, actor, session)
                        .map(|death| death.occurrence)
                        != Some(*occurrence)
                    {
                        return Err(().into());
                    }
                    FamiliarLifecycleBinding::from_owner_death(
                        &runtime,
                        profile.clone(),
                        actor,
                        fence,
                        stamp,
                        at,
                        *occurrence,
                        *creature,
                        *lifecycle_epoch,
                    )
                }
            }
            .map_err(|_| ())?;
            let familiar = prepare_lifecycle_familiar(
                &runtime,
                Some(self.movement_cells()),
                binding,
                &facts,
                unix,
            )
            .map_err(|_| ())?;
            let digest: [u8; 32] =
                Sha256::digest(serde_json::to_vec(profile.spell()).map_err(|_| ())?).into();
            let request = familiar.state_request(
                FamiliarStateOccurrence::from_bytes(lifecycle_nonce(familiar.binding()))
                    .map_err(|_| ())?,
                progression.context.content,
                progression.policy_revision,
                digest,
            );
            let login_successor = if matches!(event, FamiliarOwnerEvent::Login(..)) {
                let mut next = state.clone();
                restore_familiar_cooldown(&mut next, &familiar, self.spells, now)
                    .map_err(|_| ())?;
                if &next != state {
                    next.advance_batch_revision().map_err(|_| ())?;
                    Some(next)
                } else {
                    None
                }
            } else {
                None
            };
            let source_event_id = lifecycle_nonce(familiar.binding());
            // Private source event was issued from an actual admission/XP/lethal receipt.
            // Freeze its complete immutable binding before SQL, never rehash after COMMIT.
            let source_binding_digest: [u8; 32] = Sha256::new()
                .chain_update(b"oteryn:familiar-lifecycle-physical-binding:v1")
                .chain_update(format!("{:?}", familiar.binding()).as_bytes())
                .chain_update(format!("{facts:?}").as_bytes())
                .finalize()
                .into();
            let mut affected_actors: Vec<_> = familiar.reservation_actors().collect();
            affected_actors.sort_unstable_by_key(|actor| actor.placement_identity());
            affected_actors.dedup();
            let prepared = PreparedFamiliarLifecycle {
                actor,
                session,
                spell_index: index,
                fence,
                request,
                familiar,
                before: state.clone(),
                login_successor,
                facts_binding: owned.binding().clone(),
                settings,
                affected_actors,
                source_event_id,
                source_binding_digest,
                reservation: None,
            };
            states
                .pending_familiar_lifecycle
                .try_reserve(1)
                .map_err(|_| ())?;
            states.pending_familiar_lifecycle.push(prepared.clone());
            prepared
        };
        let mut finish = FamiliarFinishProgress {
            deadline: login_budget.map(|budget| budget.deadline),
            committed: None,
        };
        let event_id = prepared.source_event_id;
        let binding_digest = prepared.source_binding_digest;
        let mut finish_attempts = 0_u64;
        loop {
            finish_attempts = finish_attempts.saturating_add(1);
            match Box::pin(self.finish_familiar_lifecycle(
                &mut runtime,
                &mut states,
                prepared,
                owned.binding(),
                source,
                &mut finish,
            ))
            .await
            {
                Err(error)
                    if error.retry_retained_finish()
                        && let Some(budget) = login_budget =>
                {
                    drop(states);
                    drop(runtime);
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(error);
                    }
                    error.report(finish_attempts);
                    (runtime, states) = tokio::time::timeout_at(budget.deadline, async {
                        let runtime = self.runtime.lock().await;
                        let states = self.states.spell_states.lock().await;
                        (runtime, states)
                    })
                    .await
                    .map_err(|_| {
                        FamiliarLoginError::FinalFence(DurabilityError::RootPassDeadlineExceeded)
                    })?;
                    if tokio::time::Instant::now() >= budget.deadline {
                        return Err(FamiliarLoginError::FinalFence(
                            DurabilityError::RootPassDeadlineExceeded,
                        ));
                    }
                    // Recheck the live owner with the same pending operation and
                    // any already-observed receipt before physical installation.
                    prepared = states
                        .pending_familiar_lifecycle
                        .iter()
                        .find(|pending| {
                            pending.actor == actor
                                && pending.session == session
                                && pending.source_event_id == event_id
                                && pending.source_binding_digest == binding_digest
                        })
                        .cloned()
                        .ok_or(())?;
                }
                result => return result,
            }
        }
    }

    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    async fn finish_familiar_lifecycle(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        mut prepared: PreparedFamiliarLifecycle,
        actual_binding: &CastFactsBinding,
        source: &impl CurrentFamiliarSourceOwner,
        finish: &mut FamiliarFinishProgress,
    ) -> Result<crate::spell::companion_lifecycle::LifecycleFamiliarApplyReceipt, FamiliarLoginError>
    {
        use crate::durability::character_familiar::FamiliarStateOutcome;
        use crate::spell::companion_lifecycle::commit_lifecycle_familiar;
        use crate::spell::delayed_execution::LifecycleScheduleRequest;
        use FamiliarLoginError::{OwnerReserved, Refused, WriteCheckoutUnavailable};
        finish.check_deadline()?;
        let actor = prepared.actor;
        let session = prepared.session;
        let index = prepared.spell_index;
        let now = self.owner_now();
        // The guards stay held from here to the install, so no batch can reserve the player later.
        if prepared.login_successor.is_some() && runtime.spell_batch_pending(actor) {
            return Err(OwnerReserved);
        }
        if states.get(runtime, actor, session) != Some(&prepared.before)
            || !current_owner(runtime, &prepared.fence, actor, session)
        {
            return Err(Refused("finish"));
        }
        let mut expected_binding = prepared.facts_binding.clone();
        expected_binding.character_revision = actual_binding.character_revision;
        if actual_binding != &expected_binding {
            return Err(Refused("finish"));
        }
        // Revalidate with the sealed original event's authority, including a lost
        // response to a fenced Login or Return write.
        use crate::spell::companion_lifecycle::FamiliarLifecycleOrigin;
        let current = if matches!(
            prepared.familiar.binding().origin(),
            FamiliarLifecycleOrigin::Login { .. } | FamiliarLifecycleOrigin::Return { .. }
        ) {
            source.read_for_restore(actual_binding, now.get())
        } else {
            source.read_current(actual_binding, now.get())
        }
        .filter(|v| v.current(actual_binding, now.get()));
        // Settings carry the denial's authority revision and are read again from
        // the live latch, clock and consumer for the sealed restore occurrence.
        let allow_new_mutation = current.as_ref().is_some_and(|v| {
            v.value == prepared.settings.value
                && v.authority_revision == prepared.settings.authority_revision
        });
        if prepared.request.is_none() && !allow_new_mutation {
            return Err(Refused("finish"));
        }
        prepared
            .familiar
            .validate_current(runtime, prepared.familiar.owner_facts())
            .map_err(|_| ())?;
        let stamp = runtime.issue_owner_work().map_err(|_| ())?;
        let timers = states.spell_timers.as_ref().ok_or(())?;
        let requests = prepared
            .familiar
            .schedules(0)
            .map_err(|_| ())?
            .into_iter()
            .map(|v| LifecycleScheduleRequest {
                phase: v.phase,
                due: v.due,
                saved: v.saved,
            })
            .collect();
        let owner_fence = runtime.owner_fence().map_err(|_| ())?;
        let reservation = timers
            .schedule_lifecycle_reservation(owner_fence, stamp, requests)
            .map_err(|_| ())?;
        let timer_preflight = timers
            .preflight_lifecycle_install(owner_fence, reservation, &prepared.familiar)
            .map_err(|_| ())?;
        let facts = prepared.familiar.owner_facts().clone();
        let mut physical_reservation = if let Some(original) = prepared.reservation.as_ref() {
            runtime
                .validate_source_actor_reservation(original, &prepared)
                .map_err(|_| ())?;
            original.clone()
        } else {
            prepared
                .familiar
                .reserve_physical(runtime)
                .map_err(|_| ())?;
            runtime
                .prepare_source_actor_reservation(&prepared)
                .map_err(|_| ())?
        };
        runtime
            .reserve_source_actors(&mut physical_reservation, &prepared)
            .map_err(|_| ())?;
        prepared.reservation = Some(physical_reservation.clone());
        let original = states
            .pending_familiar_lifecycle
            .iter_mut()
            .find(|p| p.actor == actor && p.session == session)
            .ok_or(())?;
        *original = prepared.clone();
        if let Some(request) = &prepared.request
            && finish.committed.is_none()
        {
            // The earlier FirstEntry barriers cannot target this checkout: Familiar Login
            // has several durable reads after placement. Take the actual holder only here,
            // after preparation and source revalidation, and return it before classifying.
            #[cfg(test)]
            let held_for_test = if matches!(
                prepared.familiar.binding().origin(),
                FamiliarLifecycleOrigin::Login { .. }
            ) && super::super::composed_admission::FAMILIAR_LOGIN_CHECKOUT
                .try_with(|probe| {
                    assert!(
                        allow_new_mutation,
                        "current fenced restore must still authorize its write"
                    );
                    assert_eq!(
                        prepared.settings.value.benefit_use,
                        FamiliarBenefitUse::RestoreDenied
                    );
                    assert_eq!(prepared.settings.value.premium_revision, 8);
                    assert_eq!(prepared.familiar.owner_facts().premium, Some(false));
                    probe.writes.set(probe.writes.get() + 1);
                    probe.hold_first_write && probe.writes.get() == 1
                })
                .unwrap_or(false)
            {
                let held = match self.root.checkout_semantic_pass().checkout_outcome() {
                    super::super::CheckoutOutcome::Acquired(pass) => pass,
                    super::super::CheckoutOutcome::Busy(_) => return Err(WriteCheckoutUnavailable),
                    super::super::CheckoutOutcome::Failed(error) => {
                        return Err(FamiliarLoginError::Preparation("fixture_checkout", error));
                    }
                };
                assert!(
                    !self.root.is_ready(),
                    "the fixture must have exactly one holder"
                );
                Some(held)
            } else {
                None
            };
            finish.check_deadline()?;
            let result = if let Some(deadline) = finish.deadline {
                self.root
                    .write_familiar_owner_state_by(
                        self.character,
                        self.holder,
                        prepared.fence,
                        request.clone(),
                        allow_new_mutation,
                        deadline,
                    )
                    .await
            } else if allow_new_mutation {
                self.root
                    .commit_character_familiar_state(
                        self.character,
                        self.holder,
                        prepared.fence,
                        request.clone(),
                    )
                    .await
            } else {
                self.root
                    .reconcile_familiar_owner_state(
                        self.character,
                        self.holder,
                        prepared.fence,
                        request.clone(),
                    )
                    .await
            };
            #[cfg(test)]
            if let Some(held) = held_for_test {
                assert!(
                    matches!(
                        &result,
                        Err(CharacterProgressionError::Unavailable(
                            DurabilityError::RootNotReady
                        ))
                    ),
                    "the first real checkout must fail before BEGIN"
                );
                held.run(|_, _| Box::pin(async { Ok(()) }))
                    .await
                    .map_err(FamiliarLoginError::FinalFence)?;
                assert!(
                    self.root.is_ready(),
                    "the held connection must be idle again"
                );
                super::super::composed_admission::FAMILIAR_LOGIN_CHECKOUT.with(|probe| {
                    probe.checkout_misses.set(probe.checkout_misses.get() + 1);
                });
            }
            let outcome = match result {
                Ok(value) => value,
                // The Familiar writer emits RootNotReady only for checkout, before BEGIN.
                // Preserve the original reservation while the admission budget waits.
                Err(CharacterProgressionError::Unavailable(error))
                    if error.is_holder_unavailable() =>
                {
                    return Err(WriteCheckoutUnavailable);
                }
                Err(error) => {
                    if definite_familiar_rejection(&error)
                        && runtime
                            .release_source_actors_after_observed_outcome(
                                physical_reservation,
                                &prepared,
                            )
                            .is_ok()
                        && prepared.familiar.rollback_physical(runtime).is_ok()
                    {
                        states.pending_familiar_lifecycle.retain(|v| {
                            v.actor != actor || v.session != session || v.spell_index != index
                        });
                        // The writer refused before commit. With the placement
                        // rolled back, Login can continue without restoring the familiar.
                        if matches!(error, CharacterProgressionError::RespawnPending)
                            && matches!(
                                prepared.familiar.binding().origin(),
                                FamiliarLifecycleOrigin::Login { .. }
                            )
                        {
                            return Err(FamiliarLoginError::RespawnDeferred);
                        }
                    }
                    return Err(FamiliarLoginError::Write(error));
                }
            };
            finish.committed = Some(match outcome {
                FamiliarStateOutcome::Committed(value)
                | FamiliarStateOutcome::AlreadyCommitted(value) => value,
            });
        }
        finish.check_deadline()?;
        let fresh =
            crate::gameplay_transport::character_gameplay_fence::current_once(self, session, false)
                .await
                .map_err(FamiliarLoginError::FinalFence)?
                .ok_or(Refused("final_fence"))?;
        let mut expected = prepared.fence;
        if let Some(receipt) = &finish.committed {
            expected.expected_character_revision = receipt.committed_character_revision();
        }
        if fresh != expected
            || !current_owner(runtime, &fresh, actor, session)
            || states.get(runtime, actor, session) != Some(&prepared.before)
        {
            return Err(Refused("finish"));
        }
        prepared
            .familiar
            .validate_current(runtime, prepared.familiar.owner_facts())
            .map_err(|_| ())?;
        let timers = states.spell_timers.as_ref().ok_or(())?;
        timer_preflight
            .validate_current(timers, runtime.owner_fence().map_err(|_| ())?)
            .map_err(|_| ())?;
        // Genuine durable outcome/current successor is qualified above. The same held
        // owner turn now consumes exactly the original commandless reservations before
        // source party/despawn/player installation; no allocation or await follows.
        runtime
            .release_source_actors_after_observed_outcome(physical_reservation, &prepared)
            .map_err(|_| ())?;
        let applied = commit_lifecycle_familiar(
            runtime,
            prepared.familiar,
            &facts,
            &fresh,
            prepared.request.as_ref(),
            finish.committed.as_ref(),
        )
        .map_err(|_| ())?;
        let timers = timer_preflight
            .finalize(&applied)
            .expect("same preflighted lifecycle must match actual physical receipt");
        if let Some(next) = prepared.login_successor {
            assert!(
                states.commit(runtime, actor, session, next),
                "held Login owner preserves exact preflighted successor"
            );
        }
        states
            .spell_timers
            .as_mut()
            .expect("held lifecycle timer owner exists")
            .install_lifecycle_preflighted(timers);
        states
            .pending_familiar_lifecycle
            .retain(|p| p.actor != actor || p.session != session || p.spell_index != index);
        Ok(applied)
    }
}

pub use oteryn_gameplay_spell_rules::familiar_cast::base_familiar_vocation;

/// Immutable explicit ordinary Game-group observation, minted only by the fenced persisted
/// group's actual committed initializer/read. Root separately checks current actor/session/
/// scope/Character at every mutation; this projection grants no admission authority.
pub struct PersistedFamiliarGroupOwner {
    snapshot: crate::durability::spell_familiar_group::FamiliarGroupSnapshot,
}
impl PersistedFamiliarGroupOwner {
    pub fn from_observed(
        snapshot: crate::durability::spell_familiar_group::FamiliarGroupSnapshot,
    ) -> Self {
        Self { snapshot }
    }
}
impl source_registration::Registered for PersistedFamiliarGroupOwner {}
impl CurrentFamiliarAdministrativeOwner for PersistedFamiliarGroupOwner {
    fn read_current_group(
        &self,
        binding: &CastFactsBinding,
        _: u64,
    ) -> Option<CurrentProjection<bool>> {
        if binding.character != *self.snapshot.character().as_bytes() {
            return None;
        }
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: self.snapshot.revision(),
            valid_until_micros: u64::MAX,
            value: self.snapshot.account_at_least_god(),
        })
    }
}
