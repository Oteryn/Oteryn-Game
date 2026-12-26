//! Actual familiar source casts in the Channel's existing player/physical/timer owners.
//! Prepared intent survives an uncertain database outcome; history never grants fresh authority.

use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding, CurrentProjection};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::{
    FamiliarBenefitUse, FamiliarSourceSettings,
};
pub mod dispatch;

use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentError;
use crate::durability::character_familiar::CommittedCharacterFamiliar;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::{
    FamiliarActorEnd, PreparedFamiliarCast,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use sha2::{Digest, Sha256};

// Observability only. This duration grants no gameplay/DB/timer authority.
pub static FAMILIAR_LAST_OWNER_LOCK_MICROS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub static FAMILIAR_MAX_OWNER_LOCK_MICROS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub struct FamiliarOwnerTurnMeasurement(pub std::time::Instant);

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FAMILIAR_CLEAN_END_FAULT: Option<bool>;
    pub static FAMILIAR_CLEAN_END_WRITES: std::cell::Cell<usize>;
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

/// Whether the durable session row read for a familiar save proves `end`: a non-terminal row at
/// the exact control-loss epoch for a grace expiry, an ACTIVE row on the exact current transport
/// for a logout. A resumed ACTIVE row keeps its last control-loss epoch, so a logout ignores it.
pub fn familiar_end_proven(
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
pub enum FamiliarLogoutSave {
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
pub enum FamiliarFenceRead<T> {
    Proven(T),
    Mismatch,
    Unavailable,
}

impl<T> FamiliarFenceRead<T> {
    pub fn into_save(self) -> Result<T, FamiliarLogoutSave> {
        match self {
            Self::Proven(value) => Ok(value),
            Self::Mismatch => Err(FamiliarLogoutSave::FencedOut),
            Self::Unavailable => Err(FamiliarLogoutSave::Unknown),
        }
    }
}

/// Classifies the durable session row read for a familiar save; `None` is a failed read.
pub fn familiar_end_read(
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
) -> crate::gameplay_transport::actor_spell::native_combat_cast::ParkedMarker {
    let (actor, session, intent) = (attempt.actor, attempt.session, attempt.intent);
    let command = attempt.familiar.binding().command;
    oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::restore(
        &mut states.pending_familiars,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    crate::gameplay_transport::actor_spell::native_combat_cast::ParkedMarker {
        kind:
            crate::gameplay_transport::actor_spell::native_combat_cast::ParkedMarkerKind::Familiar,
        actor,
        session,
    }
}

/// Drops stored familiar returns of actors this Channel no longer admits; their rows stay
/// waiting for their next Login.
pub fn prune_familiar_returns(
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

pub fn definite_familiar_rejection(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> bool {
    // These typed semantic refusals return before the sole COMMIT boundary.
    // Database/deadline/commit errors carry Unavailable and remain ambiguous.
    !matches!(
        error,
        crate::durability::character_progression::CharacterProgressionError::Unavailable(_)
    )
}

pub fn logout_owner(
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
pub fn familiar_read<T>(
    read: Result<T, CharacterProgressionError>,
) -> Result<Result<T, CharacterProgressionError>, DurabilityError> {
    match read {
        Err(CharacterProgressionError::Unavailable(error)) => Err(error),
        read => Ok(read),
    }
}

pub fn same_familiar_writer(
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
pub async fn familiar_login_checkout<T, E: From<DurabilityError>>(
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

pub fn familiar_checkout_unavailable(error: &DurabilityError) -> bool {
    error.is_holder_unavailable()
}

pub fn familiar_progression_checkout_unavailable(error: &CharacterProgressionError) -> bool {
    matches!(error, CharacterProgressionError::Unavailable(error) if familiar_checkout_unavailable(error))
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

pub fn matches_owner_event(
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

pub fn lifecycle_nonce(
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
pub enum FamiliarLoginError {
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
    pub fn progression(stage: &'static str, error: CharacterProgressionError) -> Self {
        match error {
            CharacterProgressionError::Unavailable(error) => Self::Preparation(stage, error),
            error => Self::ProgressionRefused(stage, error),
        }
    }

    pub fn equipment(stage: &'static str, error: EquipmentError) -> Self {
        match error {
            EquipmentError::Durability(error) => Self::Preparation(stage, error),
            EquipmentError::Database(error) => Self::Preparation(stage, error.into()),
            EquipmentError::Rejected(_) => Self::Refused(stage),
        }
    }

    /// The Premium of the cast facts and that of the settings differ. A login reads the two one
    /// after the other, and Premium can be confirmed in between: a retry reads both again.
    pub fn premium_differs(restoring: bool) -> Self {
        if restoring {
            Self::Preparation("premium", DurabilityError::Unavailable)
        } else {
            Self::Refused("premium")
        }
    }

    pub fn retryable(&self) -> bool {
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

    pub fn retry_retained_finish(&self) -> bool {
        matches!(self, Self::WriteCheckoutUnavailable | Self::OwnerReserved)
            || matches!(
                self,
                Self::FinalFence(error)
                    if error.is_holder_unavailable() || matches!(error, DurabilityError::Unavailable)
            )
    }

    pub fn unavailable(&self) -> bool {
        matches!(
            self,
            Self::Preparation(..)
                | Self::Write(CharacterProgressionError::Unavailable(_))
                | Self::WriteCheckoutUnavailable
                | Self::OwnerReserved
                | Self::FinalFence(_)
        )
    }

    pub fn report(&self, attempt: u64) {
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
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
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
pub struct FamiliarFinishProgress {
    pub deadline: Option<tokio::time::Instant>,
    pub committed: Option<CommittedCharacterFamiliar>,
}

impl FamiliarFinishProgress {
    pub fn check_deadline(&self) -> Result<(), FamiliarLoginError> {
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

// Only a matched private original uses this absence-preserving adapter. An access
// failure supplies no Premium/learning/Wheel facts; the source writer then resolves
// history only. Independently current SQL/actor/content checks are never bypassed.
pub struct FamiliarRetryAccess<'a, A> {
    pub owner: &'a A,
    pub original_retained: bool,
}

impl<A> crate::gameplay_transport::spell_access_facts::owner_registration::Registered
    for FamiliarRetryAccess<'_, A>
{
}

impl<A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner>
    crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner
    for FamiliarRetryAccess<'_, A>
{
    fn account_id(&self) -> Option<[u8; 16]> {
        self.owner.account_id()
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, crate::gameplay_transport::spell_access_facts::AccessFactsError>
    {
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
    P: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner,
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
    P: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner,
    A: CurrentFamiliarAdministrativeOwner,
> FamiliarSourceAdapter<'_, P, A>
{
    pub fn read_settings(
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

/// Immutable explicit ordinary Game-group observation, minted only by the fenced persisted
/// group's actual committed initializer/read. Root separately checks current actor/session/
/// scope/Character at every mutation; this projection grants no admission authority.
pub struct PersistedFamiliarGroupOwner {
    pub snapshot: crate::durability::spell_familiar_group::FamiliarGroupSnapshot,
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
