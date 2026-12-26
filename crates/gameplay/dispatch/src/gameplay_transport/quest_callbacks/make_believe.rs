//! Advance the character's supply voyage through the live Channel movement owner.
use super::*;
use crate::map::floor::{self, BundleDoors};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::make_believe::{CARGO_CRATE_DISGUISE};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::make_believe::{VOYAGE, salgadora, ship_hold};

const ARRIVALS_PER_TURN: usize = 4;

impl ComposedFreshAdmission<'_, '_, '_> {
    fn make_believe_departure(&self, session: GameSessionId) -> Option<i64> {
        let sessions = self.states.quest_sessions.lock().ok()?;
        let state = sessions.get(&session)?.copy.as_ref()?;
        let tracks = state.tracks();
        if tracks.get(VOYAGE.story) != Some(&VOYAGE.story_stage)
            || tracks.get(VOYAGE.storehouse) != Some(&VOYAGE.storehouse_stage)
        {
            return None;
        }
        tracks
            .get(VOYAGE.departed_at)
            .copied()
            .filter(|&stamp| stamp > 0)
    }

    pub(in crate::gameplay_transport) fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool {
        at == ship_hold() && self.make_believe_departure(session).is_some()
    }

    pub(in crate::gameplay_transport) async fn drain_make_believe_arrivals(&self) {
        let Some(map) = self.bundle_map() else { return };
        let sailors: Vec<_> = {
            let runtime = self.runtime.lock().await;
            let Ok(census) = runtime.positioned_player_census() else {
                return;
            };
            census
                .into_iter()
                .filter_map(|(actor, at, session)| {
                    if at.position() != ship_hold() {
                        return None;
                    }
                    let departed = self.make_believe_departure(session)?;
                    Some((actor, session, departed))
                })
                .collect()
        };
        if sailors.is_empty() {
            return;
        }
        let Ok(now) = self.root.quest_clock_seconds().await else {
            return;
        };
        for (actor, session, departed) in sailors
            .into_iter()
            .filter(|&(_, _, stamp)| now.saturating_sub(stamp) >= VOYAGE.voyage_seconds)
            .take(ARRIVALS_PER_TURN)
        {
            let Some((permit, optional_pvp)) = self
                .command_special_movement_policy(actor, session, false)
                .await
            else {
                continue;
            };
            let (mut runtime, mut states) = self.quest_turn_with(&self.states.spell_states).await;
            let Ok(before) = runtime.read_actor_position(actor) else {
                continue;
            };
            if before.position() != ship_hold()
                || self.make_believe_departure(session) != Some(departed)
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || permit
                    .check_scope(runtime.binding().runtime_scope())
                    .is_err()
            {
                continue;
            }
            let doors = BundleDoors(&map.facts);
            let pz_blocked =
                super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
            let Ok(proof) = floor::prepare_quest_callback_teleport(
                &runtime,
                &self.movement_cells,
                actor,
                session,
                before,
                salgadora(),
                pz_blocked,
                &doors,
            ) else {
                continue;
            };
            if let Ok(after) = runtime.commit_source_step_and_project(proof, || true) {
                self.publish_scene_positions(
                    &mut runtime,
                    &mut states,
                    map,
                    optional_pvp,
                    [((actor, Some(session), before), after)],
                );
                self.states
                    .chat
                    .push_quest_feedback(session, VOYAGE.arrival);
            }
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn start_recifar_gong(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        pattern: i64,
    ) {
        if let Ok(mut pulses) = self.states.quest_callbacks.gong.lock() {
            let now = self.owner_now().get();
            pulses.start(actor, session, pattern, now);
            pulses.show_due(runtime, states, now);
            states.owner_wake.notify_one();
        }
    }

    pub(in crate::gameplay_transport) async fn drain_recifar_gong(&self) {
        if !self
            .states
            .quest_callbacks
            .gong
            .lock()
            .is_ok_and(|pulses| !pulses.playing.is_empty())
        {
            return;
        }
        let (runtime, mut states) = self.lock_callback_guards().await;
        if let Ok(mut pulses) = self.states.quest_callbacks.gong.lock() {
            pulses.show_due(&runtime, &mut states, self.owner_now().get());
        }
    }
}
