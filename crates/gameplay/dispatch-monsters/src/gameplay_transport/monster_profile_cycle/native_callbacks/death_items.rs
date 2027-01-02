//! Same canonical copied-death head; Item I/O runs only after volatile guards drop.

use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Same native liveness pass, before taking Runtime/Map guards. Original
    /// deadlines arbitrate against the canonical death head and older callbacks.
    pub async fn drain_w01_death_item_expiry(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        for _ in 0..8 {
            let (callbacks, callback) = {
                let runtime = self.runtime.lock().await;
                let Ok(states) = self.states.spell_states.try_lock() else {
                    return Ok(false);
                };
                let cutoff = match runtime.next_source_creature_death() {
                    Ok(Some(notice)) => match notice.enqueued_at_us() {
                        Some(at) => at.min(now),
                        None => return Ok(false),
                    },
                    Ok(None) => now,
                    Err(_) => return Ok(false),
                };
                let callbacks = states.native_callbacks.clone();
                let Some(room) = self.effective_rooms().gate_monster_ai() else {
                    return Ok(true);
                };
                let Some(native) = self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                else {
                    return Ok(true);
                };
                let callback = match callbacks.due_death_item(&runtime, room, native, cutoff, now) {
                    Ok(Some(callback)) => callback,
                    Ok(None) => return Ok(true),
                    Err(_) => return Ok(false),
                };
                match self.host.next_source_work_due(&runtime, &states, native) {
                    Ok(Some(due)) if due < callback.due_us() && due <= now => return Ok(true),
                    Ok(_) => {}
                    Err(()) => return Ok(false),
                }
                (callbacks, callback)
            };
            if let Err(error) = self
                .root
                .commit_w01_death_ground(permit, self.holder, &callback, now)
                .await
                && !oteryn_gameplay_dispatch_core::gameplay_transport::source_callback_ended(
                    "w01_death_item",
                    &error,
                )
            {
                return Err(error.into());
            }
            self.states.loop_ground.invalidate();
            let runtime = self.runtime.lock().await;
            if callbacks
                .complete_death_item(&runtime, &callback, now)
                .is_err()
            {
                return Ok(false);
            }
        }
        Ok(false)
    }
}
