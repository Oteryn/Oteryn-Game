//! The registered source GlobalEvent belongs to the actual scope owner, not a
//! boss or a Player. Deadlines use its monotonic execution clock, never SQL UTC.
use super::{ComposedFreshAdmission, source_death::KillDrainError};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use sha2::Digest;
use std::sync::Arc;

use oteryn_gameplay_dispatch_core::gameplay_transport::spite_global::{ExpiryTarget, Pending};

fn source_cutoff(runtime: &ChannelRuntimeV1, now_us: u64) -> Result<u64, ()> {
    Ok(
        match runtime.next_source_creature_death().map_err(|_| ())? {
            Some(notice) => notice.enqueued_at_us().ok_or(())?.min(now_us),
            None => now_us,
        },
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn spite_global_room(&self) -> Option<&QualifiedNativeEntryRoom> {
        self.effective_rooms().gate_monster_ai()
    }
    /// Called once at the real ServingChannel construction boundary. A fixture
    /// may call this same port with the instant captured at its real bootstrap.
    pub(super) async fn register_world_spite_global(&self, registered_us: u64) -> Result<bool, ()> {
        if registered_us > self.owner_now().get() {
            return Err(());
        }
        let Some(room) = self.spite_global_room() else {
            return Ok(false);
        };
        let Some(active) = self.active_generation else {
            return Ok(false);
        };
        let Some(native) = active.native_gameplay() else {
            return Ok(false);
        };
        let runtime = self.runtime.lock().await;
        if !matches!(
            runtime.binding().runtime_scope(),
            RuntimeScopeRefV1::Channel { .. }
        ) {
            return Ok(false);
        }
        let Some(world) = active.qualify_published_world_context(room, runtime.content_pin())
        else {
            return Ok(false);
        };
        let Some(proof) = native.qualify_spite_global_event_in_published_world(
            room,
            runtime.content_pin(),
            &world,
        ) else {
            return Ok(false);
        };
        let mut states = self.states.spell_states.try_lock().map_err(|_| ())?;
        states
            .spite_global
            .register(&runtime, proof, registered_us)?;
        Ok(true)
    }
    /// Older timers run before the copied death task. This port never creates a
    /// registration or advances a fresh Think while draining a retained cutoff.
    pub(super) async fn drive_spite_global_due(
        &self,
        permit: &SpellLanePermit,
        now_us: u64,
    ) -> Result<bool, KillDrainError> {
        let mut pending = {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let Some(registration) = &states.spite_global.registration else {
                return Ok(true);
            };
            if !registration.current_for(&runtime) {
                return Err(KillDrainError::local(()));
            }
            if registration.next_due_us() > source_cutoff(&runtime, now_us)? {
                return Ok(true);
            }
            let room = self.spite_global_room().ok_or(())?;
            let native = self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or(())?;
            let due = registration.next_due_us();
            if super::source_death::next_source_work(&runtime, &states, native)?.is_some_and(
                |(family, earlier)| {
                    earlier <= now_us
                        && (earlier < due
                            || (earlier == due
                                && family != super::source_death::SourceWorkFamily::Detached))
                },
            ) {
                return Ok(true);
            }
            states
                .spite_global
                .registration
                .as_mut()
                .ok_or(())?
                .capture_due(&mut runtime, room, native, now_us)?
        };
        if pending.callback.is_expiry() && pending.expiry_target.is_none() {
            self.reserve_spite_expiry(permit, &mut pending).await?;
        }
        // No runtime or callback-state guard enters this future. Keep the
        // exact callback and reservation when COMMIT may have succeeded.
        let outcome = match self
            .root
            .commit_spite_global_fire(
                permit,
                self.character,
                self.holder,
                &pending.callback,
                &pending.prepared,
            )
            .await
        {
            Err(error) => {
                if !super::source_callback_ended("spite_global", &error) {
                    return Err(error.into());
                }
                Err(DurabilityError::CommitRejected)
            }
            Ok(receipt) => Ok(receipt),
        };
        if outcome.is_ok() {
            self.states.loop_ground.invalidate();
        }
        // Wait out local contention so a known outcome never has to retry SQL.
        let (mut runtime, mut states) = self.runtime_with_spell_states().await;
        let registration = states.spite_global.registration.as_mut().ok_or(())?;
        if !registration.current_for(&runtime)
            || !pending.current_for(&runtime)
            || !registration
                .pending
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(&current.callback, &pending.callback))
        {
            return Err(KillDrainError::local(()));
        }
        let removed = outcome.as_ref().is_ok_and(|receipt| receipt.removed);
        if let Some((next_us, next_tick)) = pending.next_create {
            if removed || pending.callback.is_expiry() || registration.expiry.is_some() {
                return Err(KillDrainError::local(()));
            }
            if outcome.is_ok() {
                registration.expiry = Some(Arc::clone(&pending.callback));
            }
            registration.next_us = next_us;
            registration.tick = next_tick;
        } else {
            let target = pending.expiry_target.as_ref().ok_or(())?;
            runtime
                .complete_spite_global_action(
                    &target.reservation,
                    pending.prepared.as_ref(),
                    target
                        .target
                        .as_ref()
                        .map(|(snapshot, defense)| (snapshot, *defense)),
                    removed,
                )
                .map_err(|_| ())?;
            registration.expiry = None;
        }
        // No fallible operation separates the runtime publication from clearing
        // this exact pending occurrence. A replay cannot add defense twice.
        registration.pending = None;
        let next_due = registration.next_due_us();
        states.owner_wake.notify_one();
        outcome?;
        Ok(next_due > source_cutoff(&runtime, now_us)?)
    }

    async fn reserve_spite_expiry(
        &self,
        permit: &SpellLanePermit,
        pending: &mut Pending,
    ) -> Result<(), super::source_death::KillDrainError> {
        let plan = {
            let runtime = self.runtime.lock().await;
            if !pending.current_for(&runtime) {
                return Err(KillDrainError::local(()));
            }
            self.prepare_source_names(&runtime, &["Goshnar's Spite"])?
        };
        let read = self.read_source_names_durable(permit, &plan).await?;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.try_lock().map_err(|_| ())?;
        let registration = states.spite_global.registration.as_mut().ok_or(())?;
        if !registration.current_for(&runtime) || !pending.current_for(&runtime) {
            return Err(KillDrainError::local(()));
        }
        let current = registration.pending.as_mut().ok_or(())?;
        if !Arc::ptr_eq(&current.callback, &pending.callback) || current.expiry_target.is_some() {
            return Err(KillDrainError::local(()));
        }
        let names = self.seal_source_names(&runtime, read)?;
        let named = super::source_names::creature_named(&names, "Goshnar's Spite")?;
        let target = if let Some(named) = named {
            if named.role != super::source_names::SourceNameRole::Creature {
                return Err(KillDrainError::local(()));
            }
            let native = self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or(())?;
            if super::soul_war_callbacks::source_actor(&runtime, native, named.actor).as_deref()
                != Some("oteryn:creature.goshnar_s_spite")
            {
                return Err(KillDrainError::local(()));
            }
            let snapshot = runtime
                .companion_snapshot_including_dead(named.actor)
                .map_err(|_| ())?;
            let defense = runtime
                .effective_creature_defense(&snapshot)
                .map_err(|_| ())?;
            defense.checked_add(10).ok_or(())?;
            Some((snapshot, defense))
        } else {
            None
        };
        let actors = target.as_ref().map(|(snapshot, _)| snapshot.actor);
        let reservation = runtime
            .reserve_source_global_action(pending.prepared.as_ref(), actors.as_slice())
            .map_err(|_| ())?;
        let target = Arc::new(ExpiryTarget {
            reservation,
            target,
        });
        current.expiry_target = Some(Arc::clone(&target));
        pending.expiry_target = Some(target);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::SqlxFailureClass;
    use crate::durability::spell_item_transaction::SpellItemError;
    use crate::gameplay_transport::{OWNER_FENCE_REFUSALS, source_commit_definitely_rejected};

    #[test]
    fn spite_commit_rejection_discards_the_pending_fire() {
        for error in [
            SpellItemError::Durability(DurabilityError::CommitRejected),
            SpellItemError::Rejected("Ground custody belongs to an unreconciled scope generation"),
            SpellItemError::Rejected("not enough room"),
        ] {
            assert!(source_commit_definitely_rejected(&error), "{error:?}");
        }
    }

    #[test]
    fn spite_owner_fence_refusal_retains_the_pending_fire() {
        for reason in OWNER_FENCE_REFUSALS {
            assert!(!source_commit_definitely_rejected(
                &SpellItemError::Rejected(reason)
            ));
        }
    }

    #[test]
    fn spite_commit_unknown_outcome_retains_the_pending_fire() {
        assert!(!source_commit_definitely_rejected(
            &DurabilityError::CommitOutcomeUnknown.into()
        ));
    }

    /// A lost snapshot, a deadlock or a refused lock at the COMMIT wrote nothing and says nothing
    /// about the callback: it stays and is sent again under the same id.
    #[test]
    fn spite_commit_passing_failure_retains_the_pending_fire() {
        for class in [
            SqlxFailureClass::ServerCondition,
            SqlxFailureClass::Deadlock,
            SqlxFailureClass::RetryableStatement,
        ] {
            assert!(!source_commit_definitely_rejected(
                &DurabilityError::Database(class).into()
            ));
        }
    }
}
