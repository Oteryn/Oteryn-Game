//! Real items that a hurt creature leaves on the ground. The monster turn only notes them; this
//! task of the Channel saves each one, so no turn and no player waits for the database. An item
//! shows when it is saved. One that was never saved never existed.
use super::*;
use crate::durability::creature_source_items::CreatureDropCallback;
use crate::gameplay_transport::encounter_phases::LostItem;

const LOOK_EVERY: Duration = Duration::from_millis(250);
/// A busy lane or database is asked again after this time.
const ASK_AGAIN: Duration = Duration::from_millis(250);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Runs until it is dropped; it rests once the shutdown is requested.
    pub(super) async fn run_lost_items(&self, shutdown: &CancellationToken) {
        while world_respawns::stopping_first(tokio::time::sleep(LOOK_EVERY), shutdown)
            .await
            .is_some()
        {
            for lost in self.take_lost_items() {
                if !self.save_lost_item(lost, shutdown).await {
                    break;
                }
            }
        }
        std::future::pending::<()>().await;
    }

    pub(super) fn take_lost_items(&self) -> Vec<LostItem> {
        // A busy owner is asked at the next look.
        self.states.spell_states.try_lock().map_or_else(
            |_| Vec::new(),
            |states| states.encounter_phases.take_lost_items(),
        )
    }

    /// Repeats one commit until its answer is known. `false` when the Channel stops first.
    pub(super) async fn save_lost_item(
        &self,
        lost: LostItem,
        shutdown: &CancellationToken,
    ) -> bool {
        let Some((room, native)) = self.monster_ai_room().zip(
            self.active_generation
                .and_then(|active| active.native_gameplay()),
        ) else {
            return true;
        };
        let prepared = {
            let runtime = self.runtime.lock().await;
            CreatureDropCallback::prepare(
                &runtime,
                room,
                native,
                (lost.actor, lost.at),
                (lost.creature, lost.item),
                lost.hit,
            )
        };
        let callback = match prepared {
            Ok(callback) => callback,
            Err(error) => {
                source_callback_ended("creature_drop", &error);
                return true;
            }
        };
        loop {
            let saved = world_respawns::stopping_first(
                async {
                    // The holder is waited for before the lane, so no cast waits for the database.
                    let _ = self.root.await_scheduled_holder_turn().await;
                    let permit = self.spell_lane_permit().await?;
                    self.root
                        .commit_creature_drop(self.holder, &permit, &callback)
                        .await
                },
                shutdown,
            )
            .await;
            match saved {
                None => return false,
                Some(Ok(_)) => {
                    self.states.loop_ground.invalidate();
                    return true;
                }
                Some(Err(error)) if source_callback_ended("creature_drop", &error) => return true,
                Some(Err(_)) => {
                    if world_respawns::stopping_first(tokio::time::sleep(ASK_AGAIN), shutdown)
                        .await
                        .is_none()
                    {
                        return false;
                    }
                }
            }
        }
    }
}
