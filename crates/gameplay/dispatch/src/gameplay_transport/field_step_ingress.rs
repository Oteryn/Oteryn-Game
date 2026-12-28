//! A field is inspected once for an actual STEP destination. Periodic standing
//! reads only pause existing DOT; they never install or refresh an entry condition.
#[cfg(test)]
use super::super::ComposedFreshAdmission;
#[cfg(test)]
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::gameplay_transport::paced_movement::MovementWitness;
#[cfg(test)]
use crate::movement::CardinalStep;

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::actor_spell::field_step_ingress::{FIELD_STEP_BEFORE_RESUME, FIELD_STEP_READ};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::FieldStepTurn;

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn acquire_field_step_pass(
        &self,
    ) -> Result<
        crate::durability::IssuedSemanticPass,
        crate::gameplay_transport::connection::AdmissionRefusal,
    > {
        self.movement().acquire_field_step_pass().await
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn step_with_field_ingress<'owner>(
        &'owner self,
        turn: &mut Option<FieldStepTurn<'owner>>,
        pass: Result<
            crate::durability::IssuedSemanticPass,
            crate::gameplay_transport::connection::AdmissionRefusal,
        >,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        witness: Option<MovementWitness>,
    ) -> super::actor_movement::StepInChannel {
        self.movement()
            .step_with_field_publication(
                turn,
                pass,
                actor,
                session,
                now_us,
                direction,
                blocking,
                equipment_delta,
                witness,
                None,
            )
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::destination;

    #[test]
    fn shared_cardinal_deltas_match_field_entry_destinations()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&[
            1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])?;
        let room = crate::content::qualify_native_entry_room(world)?;
        let session =
            GameSessionId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            crate::foundation::ChannelId::decode(&[
                1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3,
            ])?,
            crate::foundation::NodeId::decode(&[
                1, 0, 0, 0, 0, 4, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 4,
            ])?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )?;
        let reservation = runtime.reserve_fresh_session(session)?;
        let actor = runtime.commit_fresh_session(reservation)?;
        runtime.initialize_first_entry_position(actor)?;
        let origin = runtime.read_actor_position(actor)?;
        for (direction, dx, dy) in [
            (CardinalStep::North, 0, -1),
            (CardinalStep::East, 1, 0),
            (CardinalStep::South, 0, 1),
            (CardinalStep::West, -1, 0),
        ] {
            assert_eq!(
                destination(
                    &runtime,
                    room.movement_cells(),
                    actor,
                    session,
                    origin,
                    direction,
                    &std::collections::BTreeSet::<crate::content::LogicalCell>::new(),
                )?,
                MovementLocalPosition {
                    x: origin.position().x + dx,
                    y: origin.position().y + dy,
                    floor: origin.position().floor,
                },
            );
        }
        assert_eq!(runtime.read_actor_position(actor)?, origin);
        Ok(())
    }
}
