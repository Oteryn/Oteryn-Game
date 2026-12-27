//! Source Soulpit entrances and USE-only arena exit.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8:
//! data-global/scripts/actions/soulpit/soulpit_entrance.lua:1-57;
//! data-global/scripts/actions/soulpit/soulpit_arena_exit.lua:8-16.

use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_domain::domain::soulpit::{PassageTrigger, SoulpitPassage, soulpit_passage};

pub fn native(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor: position.floor.checked_neg()?.try_into().ok()?,
    })
}

impl<'a, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, '_, '_, H> {
    /// Only the committed movement owner calls this, while retaining its spell-lane permit.
    /// The three lobby passages have no quest state, reward or inventory effect.
    pub async fn soulpit_lobby_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(position) = native(entered.position()) else {
            return entered;
        };
        let Some(SoulpitPassage::Lobby(destination)) =
            soulpit_passage(PassageTrigger::StepIn, position)
        else {
            return entered;
        };
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let optional_pvp = match self
            .host
            .special_movement_policy(permit, actor, session)
            .await
        {
            Ok(policy) => policy,
            Err(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return entered;
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.read_actor_position(actor) != Ok(entered)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return entered;
        }
        let destination = MovementLocalPosition {
            x: i32::from(destination.x),
            y: i32::from(destination.y),
            floor: -i16::from(destination.floor),
        };
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                &states,
                actor,
                session,
                self.owner_now(),
            );
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport_facing(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            entered,
            destination,
            blocked,
            &closed,
            None,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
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
