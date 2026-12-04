//! Mechanic-specific composition for `ComposedFreshAdmission`.

use super::*;

#[cfg(test)]
tokio::task_local! {
    pub(super) static FRESH_ENTRY_BARRIER: std::sync::Arc<FreshEntryBarrier>;
    pub(super) static FRESH_COMMIT_ACK_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static FRESH_SPELL_ADMISSION_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FreshEntryBarrier {
    pub(super) resolving: tokio::sync::Notify,
    pub(super) writer_locked: tokio::sync::Notify,
    pub(super) finished_resolving: tokio::sync::Notify,
    pub(super) writer_released: tokio::sync::Notify,
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FamiliarLoginCheckoutProbe {
    pub(super) seed_barrier: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    pub(super) seed_started: std::cell::Cell<bool>,
    pub(super) backpack: std::cell::Cell<u32>,
    pub(super) kit: std::cell::Cell<u32>,
    pub(super) placement: std::cell::Cell<u32>,
    pub(super) hold_first_write: bool,
    pub(super) writes: std::cell::Cell<u32>,
    pub(super) checkout_misses: std::cell::Cell<u32>,
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FAMILIAR_LOGIN_CHECKOUT: FamiliarLoginCheckoutProbe;
}

mod achievements;
mod admission;
mod combat;
mod control_loss;
mod death;
mod familiar;
mod first_entry;
mod grace_expiry;
mod items;
mod npc;
mod objects;
mod premium;
mod progression;
mod quest;
mod release;
mod release_deferred;
mod resume;
mod spells;
mod training;
mod vitals;
mod wheel;
mod wheel_gift;
mod world_map;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Try runtime -> spell order first. A queued spell waiter can take
    /// the runtime in reverse order only without waiting.
    pub(super) async fn runtime_with_spell_states(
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

    /// Join-path variant: each mutex leaf retains the existing database-pass
    /// floor even when the shared join deadline has already expired.
    pub(super) async fn join_runtime_with_spell_states(
        &self,
    ) -> Option<(
        tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>,
    )> {
        loop {
            let runtime = super::connection::join_leaf_wait(
                crate::durability::DB_PASS_DEADLINE,
                self.runtime.lock(),
            )
            .await?;
            if let Ok(spells) = self.states.spell_states.try_lock() {
                return Some((runtime, spells));
            }
            drop(runtime);
            let spells = super::connection::join_leaf_wait(
                crate::durability::DB_PASS_DEADLINE,
                self.states.spell_states.lock(),
            )
            .await?;
            if let Ok(runtime) = self.runtime.try_lock() {
                return Some((runtime, spells));
            }
        }
    }
}
