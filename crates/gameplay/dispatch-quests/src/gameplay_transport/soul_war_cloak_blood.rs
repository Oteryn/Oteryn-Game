//! Mirror of `gameplay_transport::soul_war_cloak_blood` in `oteryn-gameplay-dispatch`.

use crate::durability::creature_source_items::CloakBloodCallback;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
pub mod step;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drain_cloak_blood_with_permit(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        let events = match self.runtime.lock().await.pending_cloak_blood_events(32) {
            Ok(events) => events,
            Err(_) => return Ok(false),
        };
        for event in events {
            let callback = {
                let runtime = self.runtime.lock().await;
                let Some(room) = self.host.effective_rooms().gate_monster_ai() else {
                    return Ok(false);
                };
                let Some(native) = self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                else {
                    return Ok(false);
                };
                match CloakBloodCallback::from_committed_health(&runtime, room, native, &event) {
                    Ok(callback) => callback,
                    Err(error) => {
                        #[cfg(any(test, feature = "test-support"))]
                        eprintln!("Cloak physical callback qualification: {error:?}");
                        #[cfg(not(any(test, feature = "test-support")))]
                        let _ = error;
                        return Ok(false);
                    }
                }
            };
            let created = match self
                .root
                .commit_cloak_blood(permit, self.character, self.holder, &callback)
                .await
            {
                Ok((_, created)) => created,
                Err(error) => {
                    if !oteryn_gameplay_dispatch_core::gameplay_transport::source_callback_ended(
                        "cloak_blood",
                        &error,
                    ) {
                        return Err(error.into());
                    }
                    // The refused tile takes no pool; the committed health event is spent.
                    false
                }
            };
            self.states.loop_ground.invalidate();
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if !callback.current_for(&runtime)
                || runtime.acknowledge_cloak_blood_event(&event).is_err()
            {
                return Ok(false);
            }
            if created {
                let p = event.position();
                states.cloak_blood_cells.insert((p.x, p.y, p.floor));
            }
        }
        let empty = self
            .runtime
            .lock()
            .await
            .pending_cloak_blood_events(1)
            .is_ok_and(|events| events.is_empty());
        if !empty {
            self.states
                .spell_states
                .lock()
                .await
                .owner_wake
                .notify_one();
        }
        Ok(empty)
    }
}
