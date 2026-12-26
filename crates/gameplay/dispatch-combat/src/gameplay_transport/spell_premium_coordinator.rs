//! PREM-WIRE-1: the spell casts read the one Premium fence of Game, the PREM-1
//! [`PremiumConsumer`] the node's [`PremiumRefresher`](crate::premium::refresh::PremiumRefresher)
//! pulls, fences and proves (PREMIUM-DELIVERY-0 §6). There is no second Premium store: a view
//! reads the consumer live at every use, so a failed pull, a revocation, a lapsed lease or a lost
//! clock closes it at once, and a restart reconstructs nothing.
//!
//! [`SpellPremiumCoordinator::premium_gate`] and `AdmissionOwners::premium_gate` are the
//! account-level reads, for Premium-gated decisions that are not spell casts. Every read needs a
//! registered trusted clock owner; without one every account reads Free.

use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionState;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::spell_access_facts::{
    AccessFactsError, CurrentSpellAccessOwner, owner_registration,
};
use crate::premium::{PremiumConsumer, TrustedNow};
use crate::spell::owned_cast_facts::AccessProjections;
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::AccessCopy;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::{
    PremiumDelivery, RegisteredPremiumClock, clock_registration,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

impl owner_registration::Registered for RegisteredSpellAccessOwner {}
impl owner_registration::Registered for Arc<RegisteredSpellAccessOwner> {}

/// The production clock owner: the kernel's NTP-disciplined clock and its maximum error
/// (PREMIUM-ACTIVATION-0 §1.1), read at every use.
pub struct SystemTrustedClock;

impl clock_registration::Registered for SystemTrustedClock {}

impl RegisteredPremiumClock for SystemTrustedClock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        crate::premium::clock::system_trusted_now()
    }
}

/// The Premium projection of `account` for `binding`, read live: present only once Premium has
/// been delivered and for current authority, valid in the owner's monotonic domain (`now`) until
/// the benefit ends. The remaining time is taken from the conservative upper bound of the trusted
/// window.
pub fn premium_projection(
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

pub async fn premium_binding_checkout<T, F: Future<Output = Result<T, DurabilityError>>>(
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
                .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        return result;
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
pub fn review_admission_premium_binding_retries_both_reads()
-> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let mut id = [0x40; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            let budget =
                oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::new(
                    &GameSessionId::decode(&id)?,
                );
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
pub struct PremiumOwnerBinding {
    pub account: [u8; 16],
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub character_revision: u64,
    pub content_digest: [u8; 32],
    pub placement_identity: [u8; 16],
    pub placement_revision: u64,
    pub player_revision: u64,
    pub equipment: crate::durability::character_equipment::EquipmentSnapshot,
    pub build: crate::durability::character_build::DurableBuildState,
    pub level: u32,
    pub promoted: bool,
}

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

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn current_premium_binding(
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
    pub async fn read_access_facts(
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
    pub async fn apply_refreshed_spell_access(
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

    pub async fn apply_spell_access_binding(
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
        let now = self.host.owner_now().get();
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

    pub async fn refresh_wheel_spell_access(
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

    pub async fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_and_apply_spell_access_with_budget(actor, session, None)
            .await
    }

    pub fn refresh_and_apply_spell_access_with_budget<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        self.refresh_and_apply_spell_access_for_transport(actor, session, budget, None)
    }

    pub fn refresh_and_apply_spell_access_for_transport<'a>(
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
    pub async fn refresh_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_spell_access_with_budget(actor, session, None)
            .await
    }

    pub async fn refresh_spell_access_with_budget(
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
