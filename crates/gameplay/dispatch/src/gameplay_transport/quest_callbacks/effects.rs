use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::EntryFacts;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::effects::PORTAL_BINDINGS;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::effects::facing;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_projection(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
        after: &mut EntryFacts,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        self.quests()
            .prepare_quest_projection(map, callback, close, after)
    }

    pub(in crate::gameplay_transport) async fn step_dynamic_quest_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let Some(pos) = native(entered.position()) else {
            return entered;
        };
        let zelos_gate = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::GATE;
        let portal = map.facts.quest_portal_step(pos, self.owner_now().get());
        let dynamic_to = portal.map(|portal| portal.destination);
        let zelos_legacy_exit = entered.position()
            == oteryn_gameplay_encounters::bosses::phase_controller::king_zelos::LEGACY_EXIT;
        if !zelos_gate && !zelos_legacy_exit && portal.is_none() {
            return entered;
        }
        let optional_pvp = match self.special_movement_policy(permit, actor, session).await {
            Ok(policy) => policy,
            Err(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                return entered;
            }
        };
        let locks = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let runtime = self.runtime.lock().await;
                if let Ok(states) = self.states.spell_states.try_lock() {
                    break (runtime, states);
                }
                // Keep the established runtime -> spell-state lock order, but
                // wait for a busy state owner without holding the runtime.
                drop(runtime);
                drop(self.states.spell_states.lock().await);
            }
        })
        .await;
        let Ok((mut runtime, mut states)) = locks else {
            return entered;
        };
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return entered;
        }
        // The policy lookup awaited outside the owner. A lever/expiry may have
        // removed the pair while it was in flight; never teleport through that stale read.
        let to = if zelos_gate {
            let destination = states.encounter_phases.zelos_gate_destination(
                &runtime,
                actor,
                session,
                entered.position(),
                self.owner_now().get() / 1000,
            );
            if destination.is_none() {
                self.states
                    .chat
                    .push_quest_feedback(session, PORTAL_BINDINGS.ritual);
            }
            destination.unwrap_or(origin.position())
        } else if zelos_legacy_exit
            && !states.encounter_phases.zelos_active(&runtime)
            && self.zelos_eligible(session)
        {
            // A save parked inside the former guardian room can still reach the new lever.
            let Some(staging) = self
                .callback_content()
                .iter()
                .find(|callback| callback.key == PORTAL_BINDINGS.questpc7_grave_knight_passage_4)
                .and_then(|callback| callback.teleport)
            else {
                return entered;
            };
            local(staging)
        } else {
            let Some(portal) = portal.filter(|portal| {
                map.facts.quest_portal_step(pos, self.owner_now().get()) == Some(*portal)
            }) else {
                return entered;
            };
            local(Position {
                x: portal.destination.x,
                y: portal.destination.y,
                floor: portal.destination.floor,
            })
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.movement_cells,
            actor,
            session,
            entered,
            to,
            blocked,
            &closed,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
        if let Some(effect) = portal
            .and_then(|portal| portal.arrival_effect)
            .filter(|_| !zelos_gate && !zelos_legacy_exit)
            && let Some(destination) = native(to)
        {
            map.facts.emit_movement_effect(destination, effect);
        } else if pos == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE)
            && dynamic_to
                == Some(tile(
                    oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION,
                ))
            && let Some(destination) = native(to)
        {
            map.facts.emit_movement_effect(destination, 11);
        }
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(entered.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, entered.position()),
            underwater(map, snapshot.position()),
        );
        snapshot
    }
}
