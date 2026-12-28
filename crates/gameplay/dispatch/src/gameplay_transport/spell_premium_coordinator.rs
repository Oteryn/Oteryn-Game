//! PREM-WIRE-1: the spell casts read the one Premium fence of Game, the PREM-1
//! [`PremiumConsumer`] the node's [`PremiumRefresher`](crate::premium::refresh::PremiumRefresher)
//! pulls, fences and proves (PREMIUM-DELIVERY-0 §6). There is no second Premium store: a view
//! reads the consumer live at every use, so a failed pull, a revocation, a lapsed lease or a lost
//! clock closes it at once, and a restart reconstructs nothing.
//!
//! [`SpellPremiumCoordinator::premium_gate`] and `AdmissionOwners::premium_gate` are the
//! account-level reads, for Premium-gated decisions that are not spell casts. Every read needs a
//! registered trusted clock owner; without one every account reads Free.
#[cfg(test)]
use super::spell_access_facts::{AccessFactsError, CurrentSpellAccessOwner};
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::domain::premium::PremiumGate;
#[cfg(test)]
use crate::domain::premium::PremiumStatus;

#[cfg(test)]
use crate::durability::premium_activation_latch::PremiumActivationLatch;
#[cfg(test)]
use crate::durability::premium_activation_latch::PremiumGateOwner;
#[cfg(test)]
use crate::durability::premium_fence::PremiumAccountRecord;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::premium::{PremiumConsumer, TrustedNow};
#[cfg(test)]
use crate::spell::owned_cast_facts::CastFactsBinding;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
#[cfg(test)]
pub(super) use tests::purchase_fixture;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::DailyRewardPremium;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::auction_premium_statuses;

pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_premium_coordinator::SystemTrustedClock;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, PremiumDelivery, RegisteredPremiumClock, RegisteredSpellAccessOwner,
    SpellPremiumCoordinator, clock_registration,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn apply_refreshed_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &impl CurrentSpellAccessOwner,
        budget: Option<&AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Result<bool, AccessFactsError> {
        self.combat()
            .apply_refreshed_spell_access(actor, session, access, budget, generation)
            .await
    }

    pub(super) async fn refresh_wheel_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> Option<(bool, bool)> {
        self.combat()
            .refresh_wheel_spell_access(actor, session, generation)
            .await
    }
    pub(super) async fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.combat()
            .refresh_and_apply_spell_access(actor, session)
            .await
    }

    pub(super) fn refresh_and_apply_spell_access_with_budget<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        Box::pin(async move {
            self.combat()
                .refresh_and_apply_spell_access_with_budget(actor, session, budget)
                .await
        })
    }

    pub(super) fn refresh_and_apply_spell_access_for_transport<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        Box::pin(async move {
            self.combat()
                .refresh_and_apply_spell_access_for_transport(actor, session, budget, generation)
                .await
        })
    }
    pub(super) async fn refresh_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.combat().refresh_spell_access(actor, session).await
    }

    pub fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.combat().session_account(session)
    }
    pub async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        self.combat().session_premium_gate(session).await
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
