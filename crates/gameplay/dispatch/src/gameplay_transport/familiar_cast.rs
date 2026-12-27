//! Actual familiar source casts in the Channel's existing player/physical/timer owners.
//! Prepared intent survives an uncertain database outcome; history never grants fresh authority.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::super::{AdmissionRetryBudget, ComposedFreshAdmission};
use super::SpellCastIntent;
#[cfg(test)]
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::spell::owned_cast_facts::OwnedCastFacts;
#[cfg(test)]
use std::num::NonZeroU32;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::{
    familiar_checkout_unavailable, familiar_login_checkout,
    familiar_progression_checkout_unavailable,
};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::{FamiliarOwnerEvent, familiar_owner_lock_measurement, restore_parked_familiar};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::{FamiliarLoginError, FamiliarLogoutSave};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::{FamiliarFenceRead, familiar_end_read};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::familiar_end_proven;
#[path = "familiar_cast_dispatch.rs"]
mod dispatch;

use super::native_combat_cast::UnresolvedSpellCommit;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_owner_commit::SpellLanePermit;
#[cfg(test)]
use oteryn_gameplay_spell_rules::native_companions::{CompanionFacts, FamiliarEvent};
#[cfg(test)]
use sha2::Digest;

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
        self.combat()
            .initialize_familiar_login(budget, actor, session, admission, content, access, config)
            .await
    }
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn read_familiar_lifecycle_inputs(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        content: &NativeGameplayState,
        access: &impl super::super::spell_access_facts::CurrentSpellAccessOwner,
    ) -> Result<OwnedCastFacts, ()> {
        self.combat()
            .read_familiar_lifecycle_inputs(actor, session, content, access)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn active_familiar_index(
        &self,
        vocation: &str,
    ) -> Option<NonZeroU32> {
        self.combat().active_familiar_index(vocation)
    }
    pub(in crate::gameplay_transport) async fn save_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        end: FamiliarActorEnd,
    ) -> FamiliarLogoutSave {
        self.combat()
            .save_familiar_logout(actor, session, end)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn reconcile_pending_familiar_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.combat()
            .reconcile_pending_familiar_logout(actor, session)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn test_familiar_clean_end_probe<
        F: std::future::Future,
    >(
        &self,
        future: F,
        unknown_after_commit: Option<bool>,
    ) -> (F::Output, usize) {
        self.combat()
            .test_familiar_clean_end_probe(future, unknown_after_commit)
            .await
    }
}

pub use oteryn_gameplay_spell_rules::familiar_cast::base_familiar_vocation;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::{FamiliarSourceSettings, PreparedFamiliarCast, PreparedFamiliarLifecycle, PreparedFamiliarLogout};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::FamiliarActorEnd;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::{
    CurrentFamiliarAdministrativeOwner, CurrentFamiliarSourceOwner, FamiliarSourceAdapter,
    PersistedFamiliarGroupOwner, source_registration,
};
