//! Server owner clock; independent of client packets and selected capabilities.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::clock_ms;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, flag_busy, observe_parking,
};
use std::collections::HashSet;

#[test]
pub fn holder_fifo_equipment_checkpoint_distinguishes_busy_and_failure() {
    use crate::durability::character_equipment::EquipmentError;
    use crate::durability::{CheckoutOutcome, DurabilityError};
    use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
    let classify = |error| ClockCheckpointError::classify::<()>(Err(error));
    assert!(matches!(
        classify(DurabilityError::RootNotReady.into()),
        CheckoutOutcome::Busy(_)
    ));
    assert!(matches!(
        classify(ClockCheckpointError::rejected("session fence")),
        CheckoutOutcome::Failed(ClockCheckpointError::Equipment(EquipmentError::Rejected(
            "session fence"
        )))
    ));
    assert!(matches!(
        classify(DurabilityError::RootTaskFailed.into()),
        CheckoutOutcome::Failed(error) if !error.commit_unknown()
    ));
    assert!(matches!(
        classify(DurabilityError::CommitOutcomeUnknown.into()),
        CheckoutOutcome::Failed(error) if error.commit_unknown()
    ));
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RETIRED_EQUIPMENT_READ: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
    pub static FAIL_CLOCK_EFFECTS_REFRESH: ();
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn stop_timed_actor(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let has_timed_items = self
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&session)
            .is_some_and(|clock| !clock.items.is_empty() || clock.refresh_equipment);
        let has_imbuement_clock = self
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&session);
        // A weapon that was emptied before the end of the session would keep its last charge.
        let has_empty_weapon = self.states.timed_items.weapon_charges.has_empty(session);
        if !has_timed_items && !has_imbuement_clock && !has_empty_weapon {
            return true;
        }
        // The checkpoint reads the holder under the lane, where nobody waits for it. Right after
        // another pass of this owner the holder is still on its way back, so each attempt of a
        // release would be refused in the same way. The wait for the holder is without the lane.
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let (settled, busy) = {
                let Some(_permit) = self.host.optional_spell_lane_permit().await else {
                    return false;
                };
                observe_parking(self.host.checkpoint_timed_equipment(actor, session, true)).await
            };
            if settled {
                self.states.timed_items.imbuement_clocks().remove(&session);
                return true;
            }
            let Some(busy) = busy else {
                return false;
            };
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                flag_busy(busy);
                return false;
            }
        }
    }

    /// Both activity lanes are already held. Settle elapsed time and resolve any
    /// pending receipts under the source session fence before that fence is retired.
    pub async fn settle_activity_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let tracked_items = self
            .states
            .timed_items
            .sessions
            .lock()
            .await
            .get(&session)
            .is_some_and(|clock| !clock.items.is_empty() || clock.refresh_equipment);
        let tracked_imbuements = self
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&session);
        if tracked_items || tracked_imbuements {
            self.host
                .checkpoint_timed_equipment(actor, session, true)
                .await
        } else {
            true
        }
    }

    pub async fn tick_timed_items(&self, quiet: &HashSet<GameSessionId>) {
        let now = clock_ms(self);
        use std::sync::atomic::Ordering;
        let next = &self.states.timed_items.next_tick_ms;
        if now < next.load(Ordering::Relaxed) {
            return;
        }
        // Nothing is used up and no body decays while the Channel holds.
        if self.stands_still() {
            return;
        }
        next.store(now.saturating_add(1_000), Ordering::Relaxed);

        // Prune against a census taken under the same lane that moves a House clock.
        let Some(census_permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        let mut sessions = {
            let runtime = self.runtime.lock().await;
            let Ok(players) = runtime.positioned_player_sessions() else {
                return;
            };
            let spells = self.states.spell_states.lock().await;
            let residents = spells.actors.iter().filter_map(|(actor, session, _)| {
                runtime.house_actor_state(*actor, *session).ok()?;
                Some((*actor, *session, true))
            });
            players
                .into_iter()
                .map(|(actor, session)| (actor, session, false))
                .chain(residents)
                .collect::<Vec<_>>()
        };
        let present: HashSet<GameSessionId> =
            sessions.iter().map(|(_, session, _)| *session).collect();
        self.states
            .timed_items
            .sessions
            .lock()
            .await
            .retain(|session, _| present.contains(session));
        self.states
            .timed_items
            .imbuement_clocks()
            .retain(|session, _| present.contains(session));
        self.states.timed_items.weapon_charges.retain(&present);
        let converters: Vec<GameSessionId> = {
            let mut active = self.states.timed_items.magic_converters.lock().await;
            active.retain(|session, _| present.contains(session));
            active.keys().copied().collect()
        };
        drop(census_permit);
        // Stable order, one cursor across equipment, quests and converters as
        // well as the two scope projections. A refused unit cannot restart a prefix.
        sessions.sort_by_key(|(_, session, _)| *session.as_bytes());
        // One read names the players with an expired quest lease. Only they need the lane.
        let in_channel: Vec<GameSessionId> = sessions
            .iter()
            .filter_map(|(_, session, house)| (!house).then_some(*session))
            .collect();
        let expired_quests = if in_channel.is_empty() {
            None
        } else {
            self.root
                .sessions_with_expired_quest_timers(self.character, &in_channel)
                .await
        };
        let mut converters = converters;
        converters.sort_by_key(|session| *session.as_bytes());
        let count = 2 + sessions.len() * 2 + converters.len();
        let start = self.background_start("item-clock", count);
        for index in (start..count).chain(0..start) {
            self.background_unit("item-clock", index + 1, async {
                match index {
                    0 => self.host.drain_due_corpses().await,
                    1 => self.refresh_terrain_tools_on_clock().await,
                    index if index < 2 + sessions.len() * 2 => {
                        let (actor, session, house) = sessions[(index - 2) / 2];
                        if house && !(index - 2).is_multiple_of(2) {
                            return;
                        }
                        let equipment = (index - 2).is_multiple_of(2);
                        let settled = if equipment {
                            quiet.contains(&session)
                        } else {
                            expired_quests
                                .as_ref()
                                .is_some_and(|expired| !expired.contains(&session))
                        };
                        if settled {
                            return;
                        }
                        if equipment && !self.root.await_scheduled_holder_turn().await {
                            return;
                        }
                        let Some(permit) = self.host.optional_spell_lane_permit().await else {
                            return;
                        };
                        if equipment {
                            self.root
                                .with_periodic_lock_budget(async {
                                    let _ = Box::pin(
                                        self.refresh_combat_loyalty(&permit, actor, session, None),
                                    )
                                    .await;
                                    self.host
                                        .checkpoint_timed_equipment(actor, session, false)
                                        .await
                                })
                                .await;
                        } else {
                            self.root
                                .with_periodic_lock_budget(
                                    self.host.drain_quest_timers(actor, session),
                                )
                                .await;
                        }
                    }
                    index => {
                        let session = converters[index - 2 - sessions.len() * 2];
                        if !self.tick_magic_converter(session).await {
                            self.states
                                .timed_items
                                .magic_converters
                                .lock()
                                .await
                                .remove(&session);
                        }
                    }
                }
            })
            .await;
        }
    }
}
