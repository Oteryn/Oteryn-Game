//! Movement ingress for authored Ground scenes.

use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::MovementPositionSnapshot;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::movement::GroundSceneArrival;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};

#[derive(Clone, Copy)]
pub struct DownItem {
    pub key: Option<ItemKey>,
    pub appearance: u16,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// True when a committed arrival can never be published: the session no
    /// longer holds the actor, the actor left the entry tile, or it died.
    pub async fn ground_arrival_lost(&self, arrival: GroundSceneArrival) -> bool {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        runtime
            .bound_attacker_lease(arrival.actor, arrival.session)
            .is_err()
            || runtime.read_actor_position(arrival.actor) != Ok(arrival.entered)
            || states.is_dead(arrival.actor)
    }

    pub async fn publish_ground_scene_arrival(
        &self,
        map: &BundleMap,
        permit: &SpellLanePermit,
        arrival: GroundSceneArrival,
    ) -> Option<MovementPositionSnapshot> {
        let GroundSceneArrival {
            actor,
            session,
            fence,
            entered,
            frame,
            destination,
            scripted_teleport,
            effect,
            optional_pvp,
        } = arrival;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err()
            || runtime.encounter_owner_scope()
                != (fence.runtime_scope, fence.scope_ownership_generation)
            || runtime.content_pin().frame_binding_digest() != frame
            || permit.check_scope(fence.runtime_scope).is_err()
            || !runtime
                .bound_attacker_lease(actor, session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return None;
        }
        let before = runtime.read_actor_position(actor).ok()?;
        if before.position() == local(destination) {
            return Some(before);
        }
        if before != entered
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return None;
        }
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                &states,
                actor,
                session,
                self.host.owner_now(),
            );
        let doors = crate::map::floor::BundleDoors(&map.facts);
        let proof = crate::map::floor::prepare_scripted_quest_teleport_facing(
            &runtime,
            self.host.movement_cells(),
            actor,
            session,
            before,
            local(destination),
            blocked,
            &doors,
            None,
            scripted_teleport,
        )
        .ok()?;
        let after = runtime.commit_source_step(proof).ok()?;
        let now = self.host.owner_now().get();
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            now,
            Some(before.position()),
            after.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            now,
            underwater(map, before.position()),
            underwater(map, after.position()),
        );
        if let Some(effect) = effect {
            map.facts.emit_movement_effect(tile(destination), effect);
        }
        Some(after)
    }
}
