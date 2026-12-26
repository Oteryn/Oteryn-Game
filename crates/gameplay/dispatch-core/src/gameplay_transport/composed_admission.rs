//! Core part of `gameplay_transport::composed_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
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
