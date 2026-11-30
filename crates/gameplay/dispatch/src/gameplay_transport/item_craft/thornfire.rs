//! Post-commit wolf projection under the existing Channel creature owner.
use super::*;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::carrier::{NativeRaidSpawnSpec, RaidSpawnIdentity, RaidSpawnOutcome};
use oteryn_gameplay_world_change::phase;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn project_thornfire_release(
        &self,
        command: UseCommand,
        command_ref: CommandRef,
        intent: &[u8],
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), ()> {
        let Some(map) = self.bundle_map() else {
            return Ok(());
        };
        let fence = command.item_fence.ok_or(())?;
        let Some(id) = self
            .root
            .thornfire_release(
                permit,
                self.character,
                fence,
                command_ref,
                intent.to_vec(),
                self.reset_epoch,
            )
            .await
            .map_err(|_| ())?
        else {
            return Ok(());
        };
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            return Err(());
        }
        let stamp = runtime.issue_owner_work().map_err(|_| ())?;
        let policy = runtime.companion_policy(phase::WOLF).map_err(|_| ())?;
        let spec = NativeRaidSpawnSpec::qualified(
            phase::WOLF,
            &policy.definition_revision,
            runtime.content_pin().server_artifact_digest(),
            false,
        )
        .map_err(|_| ())?;
        let mut released = false;
        // Crystal samples four pads with replacement. Blocked pads are failed
        // attempts and keep the already-committed extinguishing credit.
        for index in 0..2_u16 {
            let digest = Sha256::new()
                .chain_update(id)
                .chain_update(index.to_be_bytes())
                .finalize();
            let (x, y, z) = phase::WOLF_PADS[usize::from(digest[0] & 3)];
            let receipt = runtime
                .realize_raid_spawn(
                    stamp,
                    RaidSpawnIdentity {
                        firing_id: id,
                        wave: 0,
                        entry: 0,
                        index,
                    },
                    &spec,
                    Some(MovementLocalPosition {
                        x: i32::from(x),
                        y: i32::from(y),
                        floor: i16::from(z),
                    }),
                    |_, at| {
                        let pos = crate::map::overlay::TilePos { x, y, floor: -z };
                        let cell = crate::content::LogicalCell {
                            x: at.x,
                            y: at.y,
                            z: i32::from(at.floor),
                        };
                        Some(
                            !map.facts.pinned().house_tile(pos)
                                && self
                                    .movement_cells
                                    .index()
                                    .lookup(self.movement_cells.scope(), cell)
                                    .ok()?
                                    == crate::content::CollisionClass::Walkable,
                        )
                    },
                )
                .map_err(|_| ())?;
            released |= !receipt.replayed && matches!(receipt.outcome, RaidSpawnOutcome::Placed(_));
        }
        drop(runtime);
        if released {
            self.states.chat.push_quest_feedback(
                command.game_session_id,
                "The magical flames have unleashed the flaming wolves!",
            );
        }
        Ok(())
    }
}

pub(super) fn attempt(
    position: crate::map::overlay::TilePos,
    material: u16,
    appearance: u16,
) -> Option<oteryn_gameplay_items::fishing::GatheringAttempt> {
    phase::membership()?
        .station((position.x, position.y, -position.floor), appearance)
        .then_some(())?;
    Some(oteryn_gameplay_items::fishing::GatheringAttempt {
        after: (appearance == phase::BOG).then_some(appearance),
        yield_item: Some(phase::station_output(phase::BURNING, material, appearance)?),
        consumes_bait: true,
    })
}
