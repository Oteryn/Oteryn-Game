//! PREM-WIRE-1: the spell casts read the one Premium fence of Game, the PREM-1
//! [`PremiumConsumer`] the node's [`PremiumRefresher`](crate::premium::refresh::PremiumRefresher)
//! pulls, fences and proves (PREMIUM-DELIVERY-0 §6). There is no second Premium store: a view
//! reads the consumer live at every use, so a failed pull, a revocation, a lapsed lease or a lost
//! clock closes it at once, and a restart reconstructs nothing.
//!
//! [`SpellPremiumCoordinator::premium_gate`] and `AdmissionOwners::premium_gate` are the
//! account-level reads, for Premium-gated decisions that are not spell casts. Every read needs a
//! registered trusted clock owner; without one every account reads Free.

use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::spell_access_facts::{
    AccessFactsError, CurrentSpellAccessOwner, owner_registration,
};
use crate::premium::{PremiumConsumer, TrustedNow};
use crate::spell::owned_cast_facts::AccessProjections;
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::{
    PremiumDelivery, RegisteredPremiumClock, clock_registration,
};
use std::future::Future;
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
