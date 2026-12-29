//! The special movement of `oteryn-gameplay-dispatch-movement`: swimming, traps, snow and the door
//! that a step leaves.
#[cfg(test)]
#[allow(unused_imports)]
use crate::content::ReferenceResistanceKind;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::HolderBusy;
#[cfg(test)]
#[allow(unused_imports)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::overlay::TilePos;
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::view::{MapFacts, placement_key};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::special_movement::{
    DIRECT_DOOR_GROUND_BARRIER, SPECIAL_MOVEMENT_POLICY_CHECKOUT,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::door::DepartedDoorway;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::special_movement::DoorClose;

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn observe_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        self.movement()
            .observe_special_movement_world(actor, session)
            .await
            .map(|mode| {
                mode.map(|mode| {
                    mode == crate::durability::spell_field_policy::FieldWorldType::NoPvp
                })
            })
    }

    pub(in crate::gameplay_transport) async fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        self.movement()
            .special_movement_policy(permit, actor, session)
            .await
    }

    pub(in crate::gameplay_transport) async fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(SpellLanePermit, Option<bool>)> {
        self.movement()
            .command_special_movement_policy(actor, session, refresh_locks)
            .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the staged movement to its current authority"
    )]
    pub(in crate::gameplay_transport) async fn commit_snowbunny_departure(
        &self,
        pass: crate::durability::IssuedSemanticPass,
        permit: &SpellLanePermit,
        session: GameSessionId,
        actor: ExactActorRef,
        pin: [u8; 32],
        departures: &[SnowDeparture],
        publish: impl FnOnce() + Send,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.movement()
            .commit_snowbunny_departure(pass, permit, session, actor, pin, departures, publish)
            .await
    }

    pub(in crate::gameplay_transport) fn departed_doorway(
        &self,
        origin: MovementLocalPosition,
    ) -> DepartedDoorway {
        self.movement().departed_doorway(origin)
    }

    pub(in crate::gameplay_transport) async fn close_departed_door(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        doorway: DepartedDoorway,
        movement_revision: u64,
    ) -> Result<DoorClose, HolderBusy> {
        self.movement()
            .close_departed_door(permit, actor, session, doorway, movement_revision)
            .await
    }
}

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{pillow_speech, snow_footprint_event, snow_transform, swimming_definition};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{SnowDeparture, publish_snow_departures, snow_departures};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{command_movement_policy, tile_entries, trap};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::transform;
