//! Normal-map realization of timed World changes by the existing raid carrier.
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::foundation::{CarrierError, ChannelRuntimeV1, MovementLocalPosition};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_durability::durability::world_event::creature_cycle::{Projection, Rule};
use oteryn_gameplay_entities::carrier::{
    CreatureCycleCursor, EncounterSpawnError, NativeRaidSpawnSpec, RaidSpawnIdentity,
    RaidSpawnOutcome,
};
use sha2::{Digest, Sha256};

fn firing_id(runtime: &ChannelRuntimeV1, rule: Rule, generation: i64) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(b"oteryn.world-creature-cycle.v1");
    hash.update(runtime.binding().runtime_scope().world_id().as_bytes());
    hash.update(rule.key.as_bytes());
    hash.update(generation.to_be_bytes());
    let mut id = [0; 16];
    id.copy_from_slice(&hash.finalize()[..16]);
    id[6] = 0x70 | (id[6] & 0x0f);
    id[8] = 0x80 | (id[8] & 0x3f);
    id
}

fn walkable(cells: &NativeEntryMovementCells, at: MovementLocalPosition) -> bool {
    cells
        .index()
        .lookup(
            cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        )
        .ok()
        == Some(CollisionClass::Walkable)
}

/// Identities remain terminal even if a player tames or kills a creature.
/// A blocked position retries while its wave is current.
pub fn project(
    runtime: &mut ChannelRuntimeV1,
    cells: &NativeEntryMovementCells,
    rule: Rule,
    projection: Projection,
) -> Result<(), EncounterSpawnError> {
    let native = EncounterSpawnError::Native;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Ok(());
    };
    if runtime.binding().runtime_scope() != index.map().overlay.runtime_scope() {
        return Err(native(CarrierError::WrongScope));
    }
    let wave = projection.wave.unwrap_or(0);
    let stamp = runtime.issue_owner_work().map_err(native)?;
    let mut cursor = match runtime.creature_cycle(rule.key) {
        Some(current) if current.generation > projection.cycle_generation => return Ok(()),
        Some(current) if current.generation == projection.cycle_generation => current,
        previous => {
            if let Some(previous) = previous {
                runtime
                    .finish_raid_run(stamp, previous.firing_id, true)
                    .map_err(native)?;
                runtime
                    .acknowledge_raid_run_end(stamp, previous.firing_id)
                    .map_err(native)?;
            }
            let next = CreatureCycleCursor {
                generation: projection.cycle_generation,
                firing_id: firing_id(runtime, rule, projection.cycle_generation),
                projected_wave: None,
                escaped: projection.wave.is_some(),
                qualifying_return: false,
            };
            runtime.set_creature_cycle(rule.key, next);
            next
        }
    };
    if cursor
        .projected_wave
        .is_some_and(|projected| projected >= wave)
    {
        return Ok(());
    }
    let cohorts = if cursor.escaped {
        rule.escaped
    } else {
        rule.stable
    };
    let mut placed = true;
    for (area, cohort) in cohorts.iter().enumerate() {
        let [x0, y0, z] = cohort.from;
        let [x1, y1, _] = cohort.to;
        let floor = i16::try_from(z).map_err(|_| native(CarrierError::InvalidSpawnDefinition))?;
        let mut positions: Vec<_> = (x0..=x1)
            .flat_map(|x| {
                (y0..=y1).map(move |y| MovementLocalPosition {
                    x: i32::from(x),
                    y: i32::from(y),
                    floor,
                })
            })
            .filter(|&at| walkable(cells, at))
            .collect();
        if positions.is_empty() {
            continue;
        }
        // Stable order across retries, varied by World, generation and wave.
        positions.sort_unstable_by_key(|at| {
            let mut hash = Sha256::new();
            hash.update(cursor.firing_id);
            hash.update(wave.to_be_bytes());
            hash.update(at.x.to_be_bytes());
            hash.update(at.y.to_be_bytes());
            hash.finalize()
        });
        let area = u16::try_from(area).map_err(|_| native(CarrierError::InvalidSpawnDefinition))?;
        let mut index = 0_u16;
        for &(prototype, count) in cohort.creatures {
            let policy = runtime.companion_policy(prototype).map_err(native)?;
            let spec = NativeRaidSpawnSpec::qualified(
                prototype,
                &policy.definition_revision,
                runtime.content_pin().server_artifact_digest(),
                false,
            )
            .map_err(native)?;
            for _ in 0..count {
                let at = positions[usize::from(index) % positions.len()];
                let identity = RaidSpawnIdentity {
                    firing_id: cursor.firing_id,
                    wave,
                    entry: area,
                    index,
                };
                let receipt =
                    runtime.realize_retryable_raid_spawn(stamp, identity, &spec, at, |_, at| {
                        Some(walkable(cells, at))
                    })?;
                placed &= matches!(receipt.outcome, RaidSpawnOutcome::Placed(_));
                index += 1;
            }
        }
    }
    if placed {
        cursor.projected_wave = Some(wave);
        runtime.set_creature_cycle(rule.key, cursor);
    }
    Ok(())
}

/// The movement adapter has already resolved the actual tile appearance.
pub(crate) fn commit_return(
    runtime: &mut ChannelRuntimeV1,
    rule: Rule,
    actor: crate::foundation::ExactActorRef,
    at: MovementLocalPosition,
) -> bool {
    if runtime.owner_fence().is_err()
        || !runtime.matches_live_creature_identity(actor, rule.return_creature.as_bytes())
        || !runtime
            .read_actor_position(actor)
            .is_ok_and(|position| position.position() == at)
    {
        return false;
    }
    let identity = runtime.raid_identity_for_actor(actor).ok().flatten();
    if runtime.remove_encounter_actor(actor).is_err() {
        return false;
    }
    if let Some(mut cursor) = runtime.creature_cycle(rule.key)
        && cursor.escaped
        && let Some(identity) = identity.filter(|identity| identity.firing_id == cursor.firing_id)
    {
        let mut hash = Sha256::new();
        hash.update(b"oteryn.world-creature-return.v1");
        hash.update(actor.placement_identity());
        hash.update(identity.firing_id);
        let mut draw = [0; 8];
        draw.copy_from_slice(&hash.finalize()[..8]);
        if u64::from_be_bytes(draw) % rule.return_outcomes < rule.return_roll {
            cursor.qualifying_return = true;
            runtime.set_creature_cycle(rule.key, cursor);
        }
    }
    true
}
