//! The Channel owner installs confinement with the exact position successor.
use super::*;
use crate::SourceStepCommitProof;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct JailGuard {
    pub(super) actor: ActorRef,
    cell: LocalPosition,
    releasing: bool,
}

impl ChannelActorCarrier {
    pub(super) fn jail_cell(&self, actor: ActorRef) -> Option<LocalPosition> {
        self.jail_cells
            .iter()
            .find_map(|guard| (guard.actor == actor).then_some(guard.cell))
    }
}

impl ChannelRuntimeV1 {
    pub fn jail_cell(&self, actor: ExactActorRef) -> Option<MovementLocalPosition> {
        self.carrier
            .jail_cell(actor.0)
            .map(|cell| MovementLocalPosition {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            })
    }

    pub fn has_jail_confinement(&self, actor: ExactActorRef, cell: MovementLocalPosition) -> bool {
        self.carrier.jail_cells.iter().any(|guard| {
            guard.actor == actor.0
                && !guard.releasing
                && (guard.cell.x, guard.cell.y, guard.cell.floor) == (cell.x, cell.y, cell.floor)
        })
    }

    /// The caller independently fences the durable session and qualifies the
    /// map landing. No player movement API can remove this restriction.
    pub fn commit_jail_placement<P: SourceStepCommitProof>(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        cell: MovementLocalPosition,
        confined: bool,
        proof: P,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        if self
            .player_control_facts(actor, session)?
            .control_loss
            .is_some()
        {
            return Err(CarrierError::PlayerReservationMismatch);
        }
        let (proved_actor, _, destination, _) = proof.parts();
        if proved_actor != actor || destination != cell {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        self.carrier
            .jail_cells
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        let previous = self
            .carrier
            .jail_cells
            .iter()
            .find(|guard| guard.actor == actor.0)
            .copied();
        self.carrier
            .jail_cells
            .retain(|guard| guard.actor != actor.0);
        let result = self.commit_source_step(proof);
        let restriction = match &result {
            Ok(_) => Some(JailGuard {
                actor: actor.0,
                cell: LocalPosition {
                    x: cell.x,
                    y: cell.y,
                    floor: cell.floor,
                },
                releasing: !confined,
            }),
            Err(_) => previous,
        };
        if let Some(restriction) = restriction {
            self.carrier.jail_cells.push(restriction);
        }
        result
    }

    /// Lift a temple landing guard after durable release has settled.
    pub fn finish_jail_release(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), CarrierError> {
        if self
            .player_control_facts(actor, session)?
            .control_loss
            .is_some()
        {
            return Err(CarrierError::PlayerReservationMismatch);
        }
        self.carrier
            .jail_cells
            .retain(|guard| guard.actor != actor.0 || !guard.releasing);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_step_seal;

    fn uuid(tag: u8) -> [u8; 16] {
        [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }

    struct Landing(
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
    );
    impl source_step_seal::Sealed for Landing {}
    impl SourceStepCommitProof for Landing {
        fn validate_current(&self, runtime: &ChannelRuntimeV1) -> Result<(), CarrierError> {
            if runtime.read_actor_position(self.0)? != self.1 {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            Ok(())
        }

        fn parts(
            &self,
        ) -> (
            ExactActorRef,
            MovementPositionSnapshot,
            MovementLocalPosition,
            MovementFacing,
        ) {
            (self.0, self.1, self.2, MovementFacing::South)
        }
    }

    #[test]
    fn jail_placement_blocks_escape_and_release_restores_movement()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = WorldId::decode(&uuid(1))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&uuid(2))?,
            NodeId::decode(&uuid(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            ChannelContentPin::test(world),
        )?;
        let session = GameSessionId::decode(&uuid(4))?;
        let reservation = runtime.reserve_fresh_session(session)?;
        let actor = runtime.commit_fresh_session(reservation)?;
        let temple = MovementLocalPosition {
            x: 1,
            y: 1,
            floor: 0,
        };
        let jail = MovementLocalPosition { x: 5, ..temple };
        let exit = MovementLocalPosition { x: 6, ..temple };
        runtime
            .initialize_admitted_player_position(actor, session, Some(temple), false, |_| true)?;
        let initial = runtime.read_actor_position(actor)?;
        let jailed = runtime.commit_jail_placement(
            actor,
            session,
            jail,
            true,
            Landing(actor, initial, jail),
        )?;
        assert_eq!(jailed.position(), jail);
        assert!(
            runtime
                .borrow_movement_position()
                .commit_grid_step(jailed, exit)
                .is_err()
        );
        assert!(
            runtime
                .commit_source_step(Landing(actor, jailed, temple))
                .is_err()
        );
        let released = runtime.commit_jail_placement(
            actor,
            session,
            temple,
            false,
            Landing(actor, jailed, temple),
        )?;
        assert_eq!(released.position(), temple);
        let step = MovementLocalPosition { x: 2, ..temple };
        assert!(
            runtime
                .borrow_movement_position()
                .commit_grid_step(released, step)
                .is_err()
        );
        runtime.finish_jail_release(actor, session)?;
        assert_eq!(
            runtime
                .borrow_movement_position()
                .commit_grid_step(released, step)?
                .position(),
            step
        );
        Ok(())
    }
}
