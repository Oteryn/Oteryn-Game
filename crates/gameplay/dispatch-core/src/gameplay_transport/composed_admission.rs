//! Core part of `gameplay_transport::composed_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod achievements;
pub mod admission;
pub mod combat;
pub mod control_loss;
pub mod death;
pub mod death_handover;
pub mod items;
pub mod npc;
pub mod objects;
pub mod premium;
pub mod progression;
pub mod release_deferred;
pub mod spells;
pub mod training;
pub mod vitals;
pub mod wheel;
pub mod wheel_gift;
pub mod world_map;

use super::actor_spell::ChannelSpellStates;
use super::*;
#[cfg(any(test, feature = "test-support"))]
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, RuntimeScopeRefV1};

/// Compare a command fence with the current actor and transport before applying a local result.
pub fn current_item_actor(
    runtime: &ChannelRuntimeV1,
    spells: &ChannelSpellStates,
    actor: ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> bool {
    let session = fence.game_session_id;
    if runtime.owner_fence().is_err()
        || !spells.current_cooldown_transport(actor, session, fence.connection_generation.get())
    {
        return false;
    }
    match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { .. } => {
            let binding = runtime.binding();
            binding.runtime_scope() == fence.runtime_scope
                && binding.scope_generation() == fence.scope_ownership_generation
                && runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                && runtime
                    .unfenced_player_lease(actor, session)
                    .is_ok_and(|lease| {
                        // Item commands may precede installation of the combat lease.
                        lease.is_none_or(|lease| {
                            lease.generation() == fence.character_lease_generation
                                && lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        })
                    })
        }
        RuntimeScopeRefV1::Instance { .. } => {
            runtime
                .house_actor_state(actor, session)
                .is_ok_and(|state| {
                    state.scope == fence.runtime_scope
                        && state.generation == fence.scope_ownership_generation
                        && state.lease.generation() == fence.character_lease_generation
                        && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                })
                && runtime
                    .house_player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct HolderCheckoutProbe {
    before_read: tokio::sync::Notify,
    proceed: tokio::sync::Notify,
    read_failed: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
impl HolderCheckoutProbe {
    pub async fn pause(&self) {
        self.before_read.notify_one();
        self.proceed.notified().await;
    }

    /// Resolves once the selected read is about to start. It stays there until `proceed`.
    pub async fn paused(&self) {
        self.before_read.notified().await;
    }

    pub fn proceed(&self) {
        self.proceed.notify_one();
    }

    pub fn blocked(&self) {
        self.read_failed.notify_one();
    }

    pub async fn contend(
        &self,
        root: &DurabilityRoot,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.before_read.notified().await;
        // Another foreground pass briefly wins the real holder at the selected checkout.
        let holder = super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        self.read_failed.notified().await;
        holder.run(|_, _| Box::pin(async { Ok(()) })).await
    }

    /// Take the holder at the selected checkout. The caller decides when it comes back.
    pub async fn take_holder(
        &self,
        root: &DurabilityRoot,
    ) -> Result<crate::durability::IssuedSemanticPass, crate::durability::DurabilityError> {
        self.before_read.notified().await;
        let holder = super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        Ok(holder)
    }

    pub async fn contend_until_waiting(
        &self,
        root: &DurabilityRoot,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.before_read.notified().await;
        let holder = super::fixture_checkout(root.checkout_semantic_pass())?;
        self.proceed.notify_one();
        let read_failed = self.read_failed.notified();
        tokio::select! {
            () = read_failed => {}
            () = async {
                while !root.has_holder_waiter() {
                    tokio::task::yield_now().await;
                }
            } => {}
        }
        holder.run(|_, _| Box::pin(async { Ok(()) })).await
    }
}
use super::node_metrics::{RuntimeGuard, RuntimeUser, wait_runtime};

impl AdmissionOwners<'_, '_, '_> {
    /// Try runtime -> spell order first. A queued spell waiter can take
    /// the runtime in reverse order only without waiting.
    pub async fn runtime_with_spell_states(
        &self,
    ) -> (
        RuntimeGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>,
    ) {
        let wait = wait_runtime(RuntimeUser::Spells);
        let (runtime, spells) = self.lock_runtime_and_spell_states().await;
        (wait.held(runtime), spells)
    }

    /// [`Self::runtime_with_spell_states`] for a caller that measures its own wait.
    pub async fn lock_runtime_and_spell_states(
        &self,
    ) -> (
        tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            if let Ok(spells) = self.states.spell_states.try_lock() {
                return (runtime, spells);
            }
            drop(runtime);
            let spells = self.states.spell_states.lock().await;
            if let Ok(runtime) = self.runtime.try_lock() {
                return (runtime, spells);
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct FamiliarLoginCheckoutProbe {
    pub seed_barrier: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    pub seed_started: std::cell::Cell<bool>,
    pub backpack: std::cell::Cell<u32>,
    pub kit: std::cell::Cell<u32>,
    pub placement: std::cell::Cell<u32>,
    pub hold_first_write: bool,
    pub writes: std::cell::Cell<u32>,
    pub checkout_misses: std::cell::Cell<u32>,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FAMILIAR_LOGIN_CHECKOUT: FamiliarLoginCheckoutProbe;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FRESH_ENTRY_BARRIER: std::sync::Arc<FreshEntryBarrier>;
    pub static FRESH_COMMIT_START_BARRIER: std::sync::Arc<FreshCommitStartBarrier>;
    pub static FRESH_COMMIT_ACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub static FRESH_SPELL_ADMISSION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct FreshCommitStartBarrier {
    pub ready: tokio::sync::Notify,
    pub proceed: tokio::sync::Notify,
    pub unavailable_once: std::sync::atomic::AtomicBool,
    pub after_premium_refusal: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    pub prepared: std::sync::Mutex<
        Option<(
            crate::durability::fresh_admission_composition::FreshAdmissionComposition,
            FreshAdmissionCommitRequestV1,
        )>,
    >,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct FreshEntryBarrier {
    pub resolving: tokio::sync::Notify,
    pub writer_locked: tokio::sync::Notify,
    pub finished_resolving: tokio::sync::Notify,
    pub writer_released: tokio::sync::Notify,
}
