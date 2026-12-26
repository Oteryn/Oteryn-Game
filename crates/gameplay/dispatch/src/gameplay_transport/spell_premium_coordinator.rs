//! PREM-WIRE-1: the spell casts read the one Premium fence of Game, the PREM-1
//! [`PremiumConsumer`] the node's [`PremiumRefresher`](crate::premium::refresh::PremiumRefresher)
//! pulls, fences and proves (PREMIUM-DELIVERY-0 §6). There is no second Premium store: a view
//! reads the consumer live at every use, so a failed pull, a revocation, a lapsed lease or a lost
//! clock closes it at once, and a restart reconstructs nothing.
//!
//! [`SpellPremiumCoordinator::premium_gate`] and [`ComposedFreshAdmission::premium_gate`] are the
//! account-level reads, for Premium-gated decisions that are not spell casts. Every read needs a
//! registered trusted clock owner; without one every account reads Free.
use super::{
    AdmissionRetryBudget, ComposedFreshAdmission,
    owner_copy::AccessCopy,
    spell_access_facts::{AccessFactsError, CurrentSpellAccessOwner, owner_registration},
};
use crate::domain::premium::{PremiumGate, PremiumStatus};
mod promotion_gate;

pub(super) struct DailyRewardPremium<'a>(pub(super) Option<&'a SpellPremiumCoordinator>);
#[cfg(test)]
use crate::durability::premium_activation_latch::PremiumActivationLatch;
use crate::durability::premium_activation_latch::PremiumGateTx;
#[cfg(test)]
use crate::durability::premium_fence::PremiumAccountRecord;
use crate::durability::{DurabilityError, item_transfer::CurrentCharacterItemFence};
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};
use crate::premium::{PremiumConsumer, TrustedNow};
use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding, CurrentProjection};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
#[cfg(test)]
pub(super) use tests::purchase_fixture;
/// The production clock owner: the kernel's NTP-disciplined clock and its maximum error
/// (PREMIUM-ACTIVATION-0 §1.1), read at every use.
pub struct SystemTrustedClock;
impl clock_registration::Registered for SystemTrustedClock {}
impl RegisteredPremiumClock for SystemTrustedClock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        crate::premium::clock::system_trusted_now()
    }
}
use crate::durability::premium_activation_latch::PremiumGateOwner;
pub use crate::durability::premium_activation_latch::{
    PremiumBatchGateOperation, PremiumGateOperation,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::run_delivered;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::auction_premium_statuses;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, PremiumDelivery, RegisteredPremiumClock, RegisteredSpellAccessOwner,
    SpellPremiumCoordinator, clock_registration,
};

/// The Premium projection of `account` for `binding`, read live: present only once Premium has
/// been delivered and for current authority, valid in the owner's monotonic domain (`now`) until
/// the benefit ends. The remaining time is taken from the conservative upper bound of the trusted
/// window.
fn premium_projection(
    consumer: &PremiumConsumer,
    clock: &dyn RegisteredPremiumClock,
    delivery: &PremiumDelivery,
    account: [u8; 16],
    binding: &CastFactsBinding,
    now: u64,
) -> Option<CurrentProjection<bool>> {
    let trusted = delivery.delivered_now(clock.read_current_window())?;
    let current = consumer.current_premium(account, Some(trusted))?;
    let remaining = u64::try_from(current.benefit_until_us.checked_sub(trusted.upper_us())?)
        .ok()
        .filter(|remaining| *remaining > 0)?;
    Some(CurrentProjection {
        binding: binding.clone(),
        authority_revision: current.authority_revision,
        valid_until_micros: now.checked_add(remaining)?,
        value: true,
    })
}
impl owner_registration::Registered for RegisteredSpellAccessOwner {}
impl CurrentSpellAccessOwner for RegisteredSpellAccessOwner {
    fn account_id(&self) -> Option<[u8; 16]> {
        RegisteredSpellAccessOwner::account_id(self)
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        Ok(match self {
            Self::Unavailable { .. } => AccessProjections::default(),
            Self::Premium {
                account,
                consumer,
                clock,
                delivery,
            } => AccessProjections {
                premium: premium_projection(
                    consumer,
                    clock.as_ref(),
                    delivery,
                    *account,
                    binding,
                    now,
                ),
                ..AccessProjections::default()
            },
        })
    }

    fn read_familiar_restore_denial(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<()>> {
        let Self::Premium {
            account,
            consumer,
            clock,
            delivery,
        } = self
        else {
            return None;
        };
        let trusted = delivery.delivered_now(clock.read_current_window())?;
        let denial = consumer.current_premium_denial(*account, trusted)?;
        let remaining =
            u64::try_from(denial.valid_until_us.checked_sub(trusted.upper_us())?).ok()?;
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: denial.authority_revision,
            valid_until_micros: now.checked_add(remaining)?,
            value: (),
        })
    }
}
impl owner_registration::Registered for Arc<RegisteredSpellAccessOwner> {}
impl CurrentSpellAccessOwner for Arc<RegisteredSpellAccessOwner> {
    fn account_id(&self) -> Option<[u8; 16]> {
        self.as_ref().account_id()
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        self.as_ref().read_current(binding, now)
    }

    fn read_familiar_restore_denial(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<()>> {
        self.as_ref().read_familiar_restore_denial(binding, now)
    }
}
async fn premium_binding_checkout<T, F: Future<Output = Result<T, DurabilityError>>>(
    budget: Option<&AdmissionRetryBudget<'_>>,
    mut read: impl FnMut() -> F,
) -> Result<T, DurabilityError> {
    loop {
        if let Some(budget) = budget {
            budget.check_deadline()?;
        }
        let result = read().await;
        if let Some(budget) = budget
            && result
                .as_ref()
                .is_err_and(|error| error.is_holder_unavailable())
            && budget
                .retries_unavailable(super::AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        return result;
    }
}

#[cfg(test)]
#[test]
fn review_admission_premium_binding_retries_both_reads() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let mut id = [0x40; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            let budget = super::AdmissionRetryBudget::new(&GameSessionId::decode(&id)?);
            for expected in [true, false] {
                let reads = std::cell::Cell::new(0);
                let actual = premium_binding_checkout(Some(&budget), || async {
                    reads.set(reads.get() + 1);
                    if reads.get() == 1 {
                        Err(DurabilityError::RootNotReady)
                    } else {
                        Ok(expected)
                    }
                })
                .await;
                assert!(matches!(actual, Ok(value) if value == expected));
            }
            tokio::time::sleep_until(budget.deadline).await;
            let expired_reads = std::cell::Cell::new(0);
            let expired = premium_binding_checkout(Some(&budget), || async {
                expired_reads.set(expired_reads.get() + 1);
                Ok(())
            })
            .await;
            assert_eq!(
                expired_reads.get(),
                0,
                "expired Premium binding operation started"
            );
            assert!(matches!(
                expired,
                Err(DurabilityError::RootPassDeadlineExceeded)
            ));
            Ok(())
        })
}

/// Private binding produced only by actual session/Character/recovery/node/owner reads below.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PremiumOwnerBinding {
    account: [u8; 16],
    actor: ExactActorRef,
    session: GameSessionId,
    fence: CurrentCharacterItemFence,
    character_revision: u64,
    content_digest: [u8; 32],
    placement_identity: [u8; 16],
    placement_revision: u64,
    player_revision: u64,
    equipment: crate::durability::character_equipment::EquipmentSnapshot,
    build: crate::durability::character_build::DurableBuildState,
    level: u32,
    promoted: bool,
}
impl ComposedFreshAdmission<'_, '_, '_> {
    async fn current_premium_binding(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Option<PremiumOwnerBinding> {
        let active = self.active_generation?;
        let digest = active.identity().server_artifact_digest();
        let held = match self.states.owner_copies.access(session) {
            // Only the connection the copy was read under may use it.
            Some(held) if held.facts.equipment.content_digest == digest => self
                .states
                .spell_states
                .lock()
                .await
                .current_cooldown_transport(
                    actor,
                    session,
                    held.facts.fence.connection_generation.get(),
                )
                .then_some(held),
            _ => None,
        };
        let access = match held {
            Some(held) => held,
            None => self.read_access_facts(session, digest, budget).await?,
        };
        let raw = &access.facts;
        let runtime = self.runtime.lock().await;
        let scope = runtime.binding().runtime_scope();
        if raw.fence.runtime_scope != scope
            || raw.fence.scope_ownership_generation != runtime.binding().scope_generation()
            || runtime.content_pin().server_artifact_digest() != digest
        {
            return None;
        }
        let physical = runtime.player_control_facts(actor, session).ok()?;
        if physical.control_loss.is_some() {
            return None;
        }
        // A read: a retained cast attempt reserves the actor until its retry settles, and that
        // retry needs this binding for its Premium access (the transition itself is skipped).
        let states = self.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session)?;
        let player_revision = state.revision();
        Some(PremiumOwnerBinding {
            account: raw.account,
            actor,
            session,
            fence: raw.fence,
            character_revision: raw.equipment.character_revision,
            content_digest: digest,
            placement_identity: physical.placement_identity,
            placement_revision: physical.placement_revision,
            player_revision,
            equipment: raw.equipment.clone(),
            build: raw.build.clone(),
            level: raw.level,
            promoted: access.promoted,
        })
    }
    /// Reads what [`Self::current_premium_binding`] needs and keeps it for the session.
    async fn read_access_facts(
        &self,
        session: GameSessionId,
        digest: [u8; 32],
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Option<Arc<AccessCopy>> {
        use crate::durability::character_authority::CharacterAuthorityError;
        use crate::durability::character_equipment::EquipmentError;
        use crate::durability::character_progression::CharacterProgressionError;
        let note = self.states.owner_copies.note(session);
        let gameplay = premium_binding_checkout(budget, || async {
            self.root
                .read_gameplay_fence_matching(self.character, session, |current| {
                    current.session_state() == GameSessionState::Active
                })
                .await
                .map_err(|error| match error {
                    CharacterAuthorityError::Unavailable(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()??;
        if gameplay.runtime_scope.world_id() != self.world_id {
            return None;
        }
        // The equipment read re-proves the fence and the Character's account
        // against the current session in one transaction.
        let raw = premium_binding_checkout(budget, || async {
            self.root
                .read_lifecycle_durable_facts(self.character, self.holder, &gameplay, digest)
                .await
                .map_err(|error| match error {
                    EquipmentError::Durability(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()?;
        let promoted = premium_binding_checkout(budget, || async {
            self.root
                .read_promotion_for_session(self.character, self.holder, raw.fence)
                .await
                .map_err(|error| match error {
                    CharacterProgressionError::Unavailable(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()?;
        if raw.equipment.character_revision != gameplay.expected_character_revision.get() {
            return None;
        }
        let read = Arc::new(AccessCopy {
            facts: raw,
            promoted,
        });
        self.states.owner_copies.install_access(note, &read);
        Some(read)
    }
    /// Apply the account transition only to the genuine current actor, after all current
    /// SQL reads and before source caster facts are sampled. Pending accepted snapshots freeze.
    pub(super) async fn apply_refreshed_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &impl CurrentSpellAccessOwner,
        budget: Option<&AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Result<bool, AccessFactsError> {
        let current = self
            .current_premium_binding(actor, session, budget)
            .await
            .ok_or(AccessFactsError::Unavailable(
                "current Premium transition owners",
            ))?;
        self.apply_spell_access_binding(current, access, budget, generation)
            .await
    }

    async fn apply_spell_access_binding(
        &self,
        current: PremiumOwnerBinding,
        access: &impl CurrentSpellAccessOwner,
        budget: Option<&AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Result<bool, AccessFactsError> {
        let PremiumOwnerBinding { actor, session, .. } = current;
        if access
            .account_id()
            .is_some_and(|account| account != current.account)
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition account changed",
            ));
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(budget) = budget {
            budget
                .check_deadline()
                .map_err(AccessFactsError::Durability)?;
        }
        if generation.is_some_and(|generation| {
            generation != current.fence.connection_generation.get()
                || !states.current_cooldown_transport(actor, session, generation)
        }) {
            return Err(AccessFactsError::Unavailable(
                "Premium transition transport changed",
            ));
        }
        if states.has_pending_spell_commit(actor, session) {
            return Ok(false);
        }
        if runtime.content_pin().server_artifact_digest() != current.content_digest
            || runtime.binding().scope_generation() != current.fence.scope_ownership_generation
            || current.fence.runtime_scope != runtime.binding().runtime_scope()
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition scope/Content changed",
            ));
        }
        let physical = runtime
            .player_control_facts(actor, session)
            .map_err(|_| AccessFactsError::Unavailable("Premium transition current actor"))?;
        if physical.control_loss.is_some()
            || physical.placement_identity != current.placement_identity
            || physical.placement_revision != current.placement_revision
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition placement changed",
            ));
        }
        let state =
            states
                .get_mut(&runtime, actor, session)
                .ok_or(AccessFactsError::Unavailable(
                    "Premium transition current player",
                ))?;
        if state.revision() != current.player_revision {
            return Err(AccessFactsError::Unavailable(
                "Premium transition player changed",
            ));
        }
        let now = self.owner_now().get();
        let binding = CastFactsBinding {
            actor,
            session,
            character: *current.fence.character_id.as_bytes(),
            character_revision: current.character_revision,
            lease_generation: current.fence.character_lease_generation,
            connection_generation: current.fence.connection_generation.get(),
            player_revision: current.player_revision,
            content_digest: current.content_digest,
            equipment_revision: current.equipment.revision,
        };
        let projections = access.read_current(&binding, now)?;
        let facts = crate::spell::owned_cast_facts::OwnedCastFacts::from_owner_reads(
            binding,
            current.build,
            current.level,
            current.equipment,
            projections,
        )?;
        states
            .apply_current_premium(&runtime, actor, session, &facts, now, current.promoted)
            .map_err(|_| AccessFactsError::Unavailable("Premium transition refused"))
    }

    pub(super) async fn refresh_wheel_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> Option<(bool, bool)> {
        let coordinator = self.premium_coordinator?;
        let current = self.current_premium_binding(actor, session, None).await?;
        if generation
            .is_some_and(|generation| generation != current.fence.connection_generation.get())
        {
            return None;
        }
        let _ = coordinator.premium_gate(current.account).await;
        let access = coordinator.view(current.account);
        let promoted = current.promoted;
        let Some(premium) = access.wheel_premium_current() else {
            // An authoritative lack of promotion is sufficient to disable the Wheel.
            return (!promoted).then_some((false, false));
        };
        self.apply_spell_access_binding(current, &access, None, generation)
            .await
            .ok()?;
        Some((promoted, premium))
    }
    pub(super) async fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_and_apply_spell_access_with_budget(actor, session, None)
            .await
    }

    pub(super) fn refresh_and_apply_spell_access_with_budget<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        self.refresh_and_apply_spell_access_for_transport(actor, session, budget, None)
    }

    pub(super) fn refresh_and_apply_spell_access_for_transport<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        Box::pin(async move {
            let view = self
                .refresh_spell_access_with_budget(actor, session, budget)
                .await;
            if self
                .apply_refreshed_spell_access(actor, session, &view, budget, generation)
                .await
                .is_err()
            {
                return Arc::new(RegisteredSpellAccessOwner::Unavailable {
                    account: view.account_id(),
                });
            }
            view
        })
    }
    /// The account selector is derived from current Game owners, never the client or caller.
    pub(super) async fn refresh_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_spell_access_with_budget(actor, session, None)
            .await
    }

    async fn refresh_spell_access_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Arc<RegisteredSpellAccessOwner> {
        let Some(coordinator) = self.premium_coordinator else {
            return Arc::new(RegisteredSpellAccessOwner::unavailable());
        };
        let Some(current) = self.current_premium_binding(actor, session, budget).await else {
            return Arc::new(RegisteredSpellAccessOwner::unavailable());
        };
        if budget.is_some_and(|budget| budget.check_deadline().is_err()) {
            return Arc::new(RegisteredSpellAccessOwner::Unavailable {
                account: Some(current.account),
            });
        }
        // Settle delivery (§1.2 steps 2-6) before the view reads the latch from memory.
        let _ = coordinator.premium_gate(current.account).await;
        coordinator.view(current.account)
    }
    /// PREM-WIRE-1: the Premium gate of `account` (PREMIUM-ACTIVATION-0 §1.2) for MAGIC-CAST-1
    /// §4.6, GUILD-1 and HOUSE-1a: see [`SpellPremiumCoordinator::with_premium_gate`]. A node
    /// without the Premium reads gives `NotCurrent`.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit.
    #[allow(
        dead_code,
        reason = "the gate of MAGIC-CAST-1 §4.6, GUILD-1 and HOUSE-1a pre-delivery bypasses"
    )]
    pub async fn with_premium_gate<T, F>(
        &self,
        account: [u8; 16],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumGateOperation<T>,
    {
        match self.premium_coordinator {
            Some(coordinator) => {
                PremiumGateOwner::with_premium_gate(coordinator, account, operation).await
            }
            None => Ok(run_delivered(operation, PremiumStatus::NotCurrent).await),
        }
    }
    /// The multi-account Premium gate: see [`SpellPremiumCoordinator::with_premium_batch_gate`].
    /// Every account is `NotCurrent` on a node without the Premium reads.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit.
    #[allow(
        dead_code,
        reason = "the gate of the GUILD-1 daily job and HOUSE-1a settlement"
    )]
    pub async fn with_premium_batch_gate<T, F>(
        &self,
        accounts: &[[u8; 16]],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumBatchGateOperation<T>,
    {
        match self.premium_coordinator {
            Some(coordinator) => {
                PremiumGateOwner::with_premium_batch_gate(coordinator, accounts, operation).await
            }
            None => {
                let statuses = accounts.iter().map(|_| PremiumStatus::NotCurrent).collect();
                Ok(operation(statuses, None).await)
            }
        }
    }
    /// The Premium gate of `account` for a consumer with no pre-delivery rule (Premium areas,
    /// purchases, chat): open only for `Current`. Closed on a node without the Premium reads.
    pub async fn premium_gate(&self, account: [u8; 16]) -> PremiumGate {
        match self.premium_coordinator {
            Some(coordinator) => coordinator.premium_gate(account).await,
            None => PremiumGate::CLOSED,
        }
    }
    /// The account admitted with `session` on this node, from its Premium registration: the
    /// account a session's Premium gate reads.
    pub fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .account_of(session)
    }
    /// The Premium gate of the account admitted with `session`: closed for a session holding no
    /// Premium registration.
    pub async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        match self.session_account(session) {
            Some(account) => self.premium_gate(account).await,
            None => PremiumGate::CLOSED,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    pub(in crate::gameplay_transport) mod purchase_fixture;
    use super::*;
    use crate::domain::premium::PremiumRefusal;
    use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
    use std::sync::Mutex;

    const ACCOUNT: [u8; 16] = [1; 16];
    /// 2026-10-01T00:00:00Z in Unix microseconds.
    const T0: i64 = 1_790_812_800_000_000;
    const MINUTE: i64 = 60_000_000;

    struct TestClock(Mutex<Option<TrustedNow>>);
    impl clock_registration::Registered for TestClock {}
    impl RegisteredPremiumClock for TestClock {
        fn read_current_window(&self) -> Option<TrustedNow> {
            *self.0.lock().unwrap()
        }
    }
    fn clock_at(now_us: i64) -> Arc<TestClock> {
        Arc::new(TestClock(Mutex::new(TrustedNow::new(now_us, 1_000_000))))
    }
    /// Evidence issued at `T0` with a one-hour lease and `refresh_after` at 30 minutes.
    fn evidence(state: EntitlementState, effective_until_us: i64) -> PremiumEvidence {
        PremiumEvidence {
            account_id: ACCOUNT,
            producer_revision: "1".repeat(40),
            producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
            product_id: crate::premium::PRODUCT_ID.to_owned(),
            product_version: crate::premium::PRODUCT_VERSION,
            entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".to_owned()),
            state,
            lifecycle_revision: 1,
            authority_revision: 7,
            effective_from_us: T0 - 30 * 24 * 60 * MINUTE,
            effective_until_us,
            authority_issued_at_us: T0,
            authority_valid_until_us: T0 + 60 * MINUTE,
            refresh_after_us: T0 + 30 * MINUTE,
        }
    }
    fn proven(state: EntitlementState, effective_until_us: i64) -> Arc<PremiumConsumer> {
        let consumer = Arc::new(PremiumConsumer::default());
        consumer.prove_for_test(evidence(state, effective_until_us));
        consumer
    }
    fn binding() -> CastFactsBinding {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        CastFactsBinding {
            actor,
            session,
            character: [3; 16],
            character_revision: 1,
            lease_generation: 1,
            connection_generation: 1,
            player_revision: 1,
            content_digest: [4; 32],
            equipment_revision: 1,
        }
    }
    const FAR: i64 = T0 + 30 * 24 * 60 * MINUTE;
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn auction_bidders_with_disjoint_windows_share_the_post_refresh_clock() {
        use crate::durability::premium_fence::PremiumFenceView;
        use std::cell::Cell;

        let later = T0 + 2 * MINUTE;
        let clock = Cell::new(T0);
        let reads = Cell::new(0);
        let second = [2; 16];
        let statuses = block_on(auction_premium_statuses(
            &[ACCOUNT, second],
            |account| {
                let mut snapshot = evidence(EntitlementState::Active, T0 + MINUTE);
                if account == second {
                    clock.set(later);
                    snapshot.account_id = second;
                    snapshot.effective_from_us = later;
                    snapshot.effective_until_us = later + MINUTE;
                    snapshot.authority_issued_at_us = later;
                }
                std::future::ready(Ok((
                    PremiumAccountRecord {
                        fence: Some(PremiumFenceView {
                            latest: snapshot,
                            conflicting: false,
                        }),
                        conflicting: false,
                    },
                    1,
                )))
            },
            || {
                reads.set(reads.get() + 1);
                TrustedNow::new(clock.get(), 0)
            },
        ))
        .unwrap();
        assert_eq!(reads.get(), 1);
        assert!(matches!(
            statuses.as_slice(),
            [PremiumStatus::NotCurrent, PremiumStatus::Current]
        ));
    }

    fn activation(switch_over_us: i64) -> PremiumActivation {
        PremiumActivation {
            activation_id: "premium-activation-1".to_owned(),
            switch_over_us,
        }
    }
    fn latch(activation_id: &str, switch_over_us: i64) -> PremiumActivationLatch {
        PremiumActivationLatch {
            activation_id: activation_id.to_owned(),
            switch_over_us,
            latched_at_us: switch_over_us,
        }
    }
    /// A coordinator on a deployment where Premium was delivered at `T0 - MINUTE`.
    fn delivered(
        consumer: Arc<PremiumConsumer>,
        clock: Option<Arc<dyn RegisteredPremiumClock>>,
    ) -> SpellPremiumCoordinator {
        let coordinator =
            SpellPremiumCoordinator::new(consumer, clock, Some(activation(T0 - MINUTE)), None);
        coordinator
            .delivery
            .hold(latch("premium-activation-1", T0 - MINUTE));
        coordinator
    }
    fn gate(coordinator: &SpellPremiumCoordinator, account: [u8; 16]) -> PremiumGate {
        block_on(coordinator.premium_gate(account))
    }
    fn status_name(coordinator: &impl PremiumGateOwner) -> &'static str {
        block_on(coordinator.with_premium_gate(ACCOUNT, |status, tx| {
            Box::pin(async move {
                match (status, tx.is_some()) {
                    (PremiumStatus::NotActivated(_), _) => "not-activated",
                    (PremiumStatus::Current, false) => "current",
                    (PremiumStatus::NotCurrent, false) => "not-current",
                    _ => "transaction",
                }
            })
        }))
        .unwrap()
    }

    #[test]
    fn a_proven_current_account_opens_the_gate_and_the_spell_projection() {
        let clock = clock_at(T0 + MINUTE);
        let coordinator = delivered(proven(EntitlementState::Active, FAR), Some(clock));
        assert_eq!(gate(&coordinator, ACCOUNT).require(), Ok(()));
        assert_eq!(status_name(&coordinator), "current");
        let view = coordinator.view(ACCOUNT);
        assert_eq!(view.premium_gate(), gate(&coordinator, ACCOUNT));
        let projection = view
            .read_current(&binding(), 5_000)
            .unwrap()
            .premium
            .unwrap();
        assert!(projection.value);
        assert_eq!(projection.authority_revision, 7);
        // Valid until `refresh_after`, from the window's upper bound, in the owner's domain.
        assert_eq!(
            projection.valid_until_micros,
            5_000 + u64::try_from(29 * MINUTE - 1_000_000).unwrap()
        );
        assert!(projection.current(&binding(), projection.valid_until_micros - 1));
        assert!(!projection.current(&binding(), projection.valid_until_micros));
    }

    #[test]
    fn unknown_expired_and_every_other_class_fail_closed() {
        let ended = [
            (EntitlementState::Expired, FAR, T0 + MINUTE),
            (EntitlementState::Revoked, FAR, T0 + MINUTE),
            (EntitlementState::None, FAR, T0 + MINUTE),
            (EntitlementState::NotYetEffective, FAR, T0 + MINUTE),
            // effective_until passed, refresh_after passed, the authority lease lapsed.
            (EntitlementState::Active, T0 + 10 * MINUTE, T0 + 10 * MINUTE),
            (EntitlementState::Active, FAR, T0 + 30 * MINUTE),
            (EntitlementState::Active, FAR, T0 + 60 * MINUTE),
        ];
        for (state, until, now) in ended {
            let coordinator = delivered(proven(state, until), Some(clock_at(now)));
            assert_eq!(
                gate(&coordinator, ACCOUNT).require(),
                Err(PremiumRefusal::NotCurrent)
            );
            let access = coordinator
                .view(ACCOUNT)
                .read_current(&binding(), 1)
                .unwrap();
            assert!(access.premium.is_none());
        }
        // An unknown account, and the same proven account on another account's gate.
        let coordinator = delivered(
            proven(EntitlementState::Active, FAR),
            Some(clock_at(T0 + MINUTE)),
        );
        assert_eq!(gate(&coordinator, [2; 16]), PremiumGate::CLOSED);
        // A failed pull and a released account close it at once, for views already issued.
        let view = coordinator.view(ACCOUNT);
        let ticket = coordinator.consumer().ticket();
        coordinator.consumer().pull_failed(ACCOUNT, ticket);
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
        assert!(view.read_current(&binding(), 1).unwrap().premium.is_none());
        let coordinator = delivered(
            proven(EntitlementState::Active, FAR),
            Some(clock_at(T0 + MINUTE)),
        );
        let view = coordinator.view(ACCOUNT);
        coordinator.consumer().release(ACCOUNT);
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
    }

    #[test]
    fn no_clock_owner_a_lost_clock_and_a_restart_fail_closed() {
        // No registered clock owner: every view is unavailable.
        let unclocked = delivered(proven(EntitlementState::Active, FAR), None);
        assert_eq!(gate(&unclocked, ACCOUNT), PremiumGate::CLOSED);
        assert!(matches!(
            unclocked.view(ACCOUNT).as_ref(),
            RegisteredSpellAccessOwner::Unavailable { account: Some(a) } if *a == ACCOUNT
        ));
        assert_eq!(
            RegisteredSpellAccessOwner::unavailable().premium_gate(),
            PremiumGate::CLOSED
        );
        // A clock that loses synchronization closes views already issued.
        let clock = clock_at(T0 + MINUTE);
        let coordinator = delivered(proven(EntitlementState::Active, FAR), Some(clock.clone()));
        let view = coordinator.view(ACCOUNT);
        assert!(view.premium_gate().premium_current());
        *clock.0.lock().unwrap() = None;
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
        assert!(view.read_current(&binding(), 1).unwrap().premium.is_none());
        // A restart: a fresh consumer holds nothing proven.
        let restarted = delivered(Arc::default(), Some(clock_at(T0 + MINUTE)));
        assert_eq!(gate(&restarted, ACCOUNT), PremiumGate::CLOSED);
    }

    #[test]
    fn the_status_is_current_only_after_delivery_of_the_configured_activation() {
        let consumer = || proven(EntitlementState::Active, FAR);
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        // No activation configured: closed without a read, and no transaction without the latch.
        let free = SpellPremiumCoordinator::new(consumer(), clock(), None, None);
        assert_eq!(gate(&free, ACCOUNT), PremiumGate::CLOSED);
        assert_eq!(status_name(&free), "not-current");
        // An activation but no latch read: Premium is not current.
        let unread = SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0)), None);
        assert_eq!(status_name(&unread), "not-current");
        // A held row of another activation, or one whose window is not wholly after `S`.
        let other = SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0)), None);
        other.delivery.hold(latch("premium-activation-0", T0));
        assert_eq!(status_name(&other), "not-current");
        let early =
            SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0 + MINUTE)), None);
        early
            .delivery
            .hold(latch("premium-activation-1", T0 + MINUTE));
        assert_eq!(status_name(&early), "not-current");
        // The held row of the configured activation, with the window after `S`.
        let current = delivered(consumer(), clock());
        assert_eq!(status_name(&current), "current");
        // A held row is never undone by a later, different latch.
        current.delivery.hold(latch("premium-activation-0", T0));
        assert_eq!(status_name(&current), "current");
    }

    /// P20: only a delivered deployment with a clock reads an ended entitlement.
    #[test]
    fn an_ended_entitlement_is_read_only_after_delivery() {
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        for state in [
            EntitlementState::Expired,
            EntitlementState::Revoked,
            EntitlementState::None,
        ] {
            assert!(delivered(proven(state, FAR), clock()).premium_entitlement_ended(ACCOUNT));
        }
        // effective_until surely passed.
        let lapsed = delivered(proven(EntitlementState::Active, T0), clock());
        assert!(lapsed.premium_entitlement_ended(ACCOUNT));
        // Current, unknown, undelivered or unclocked: not ended.
        let active = || proven(EntitlementState::Active, FAR);
        assert!(!delivered(active(), clock()).premium_entitlement_ended(ACCOUNT));
        assert!(!delivered(active(), clock()).premium_entitlement_ended([2; 16]));
        let expired = || proven(EntitlementState::Expired, FAR);
        assert!(!delivered(expired(), None).premium_entitlement_ended(ACCOUNT));
        let unread = SpellPremiumCoordinator::new(expired(), clock(), Some(activation(T0)), None);
        assert!(!unread.premium_entitlement_ended(ACCOUNT));
        let free = SpellPremiumCoordinator::new(expired(), clock(), None, None);
        assert!(!free.premium_entitlement_ended(ACCOUNT));
    }

    fn batch_names(
        coordinator: &impl PremiumGateOwner,
        accounts: &[[u8; 16]],
    ) -> Vec<&'static str> {
        block_on(
            coordinator.with_premium_batch_gate(accounts, |statuses, tx| {
                Box::pin(async move {
                    let in_tx = tx.is_some();
                    statuses
                        .into_iter()
                        .map(|status| match (status, in_tx) {
                            (PremiumStatus::NotActivated(_), _) => "not-activated",
                            (PremiumStatus::Current, false) => "current",
                            (PremiumStatus::NotCurrent, false) => "not-current",
                            _ => "transaction",
                        })
                        .collect()
                })
            }),
        )
        .unwrap()
    }

    #[test]
    fn the_batch_gate_classifies_every_account_in_order_under_one_decision() {
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        let current = delivered(proven(EntitlementState::Active, FAR), clock());
        // N accounts, one of them ineligible, in the order given; none runs in a transaction.
        assert_eq!(
            batch_names(&current, &[ACCOUNT, [2; 16], ACCOUNT, [3; 16]]),
            ["current", "not-current", "current", "not-current"]
        );
        assert_eq!(batch_names(&current, &[]), Vec::<&str>::new());
        // An ineligible proven account: every account reads not current.
        let expired = delivered(proven(EntitlementState::Expired, FAR), clock());
        assert_eq!(
            batch_names(&expired, &[ACCOUNT, [2; 16]]),
            ["not-current", "not-current"]
        );
        // Not delivered, without the latch: every account is not current.
        let unread = SpellPremiumCoordinator::new(
            proven(EntitlementState::Active, FAR),
            clock(),
            Some(activation(T0)),
            None,
        );
        assert_eq!(
            batch_names(&unread, &[ACCOUNT, [2; 16]]),
            ["not-current", "not-current"]
        );
    }
}
