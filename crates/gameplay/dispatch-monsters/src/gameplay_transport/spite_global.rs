//! The registered source GlobalEvent belongs to the actual scope owner, not a
//! boss or a Player. Deadlines use its monotonic execution clock, never SQL UTC.
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::spite_global::source_cutoff;
use std::sync::Arc;

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Older timers run before the copied death task. This port never creates a
    /// registration or advances a fresh Think while draining a retained cutoff.
    pub async fn drive_spite_global_due(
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
            if crate::gameplay_transport::source_death::next_source_work(&runtime, &states, native)?.is_some_and(
                |(family, earlier)| {
                    earlier <= now_us
                        && (earlier < due
                            || (earlier == due
                                && family != crate::gameplay_transport::source_death::SourceWorkFamily::Detached))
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
                if !oteryn_gameplay_dispatch_core::gameplay_transport::source_callback_ended(
                    "spite_global",
                    &error,
                ) {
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
}
