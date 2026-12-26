//! One retained outgoing-charm decision beside the original numerical cast.

use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::attack::charm_combat;
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::{Error, OwnerCombatBatch};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::outgoing_charms::PreparedOutgoingCharms;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile;
use oteryn_gameplay_progression::charm_effects::CharmStateRead;
use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};

/// The occupied tiles beside each creature a Carnage kill can start from. They can lie outside
/// the spell area, so the cast reads them next to its own footprint.
pub fn carnage_tiles(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    roster: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    in_footprint: impl Fn(&TilePosition) -> bool,
) -> BTreeSet<TilePosition> {
    let Some(charms) = roster
        .iter()
        .find(|(present, _, _)| *present == actor)
        .and_then(|(_, _, session)| *session)
        .and_then(|session| states.charm_state(runtime, actor, session))
    else {
        return BTreeSet::new();
    };
    let creatures = || {
        roster
            .iter()
            .filter(|(_, _, session)| session.is_none())
            .map(|(creature, at, _)| (*creature, tile(at.position())))
    };
    let mut tiles = BTreeSet::new();
    for (creature, origin) in creatures().filter(|(_, at)| in_footprint(at)) {
        let carnage = runtime.companion_snapshot(creature).is_ok_and(|snapshot| {
            charms
                .assignments_for_race(&snapshot.state.policy.definition_key)
                .is_ok_and(|assigned| {
                    assigned
                        .iter()
                        .any(|charm| charm.charm_key == charm_combat::CARNAGE_KEY)
                })
        });
        if carnage {
            tiles.extend(creatures().map(|(_, at)| at).filter(|at| {
                at.floor == origin.floor
                    && at.x.abs_diff(origin.x) + at.y.abs_diff(origin.y) == 1
                    && !in_footprint(at)
            }));
        }
    }
    tiles
}

/// Called only after the real timer has sealed this exact due batch.
pub fn prepare_due_children(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    content: &NativeGameplayState,
    catalogue: &crate::content::charm_source::CanonicalCharmCatalogue,
    batch: &OwnerCombatBatch,
    inputs: &crate::spell::delayed_execution::DueSpellAugments,
) -> Result<crate::spell::delayed_execution::DueSpellChildren, Error> {
    if !runtime.qualified_deferred_batch(batch) {
        return Err(Error::InvalidBatch);
    }
    let before = states
        .get(runtime, batch.caster, batch.command.game_session_id())
        .ok_or(Error::SnapshotChanged)?
        .clone();
    let mut creatures = Vec::new();
    let mut tiles = BTreeMap::new();
    for (snapshot, legal) in &inputs.candidates {
        if runtime.companion_snapshot(snapshot.actor)? != *snapshot {
            return Err(Error::SnapshotChanged);
        }
        creatures.push(snapshot.clone());
        let at = snapshot.position;
        tiles.insert(
            TilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
            TileFlags {
                present: *legal,
                protection: false,
                solid: false,
                floor_change: false,
                projectile: false,
            },
        );
    }
    Ok(PreparedOutgoingCharms::prepare(
        runtime,
        states,
        content,
        catalogue,
        &inputs.talisman,
        batch,
        &before,
        &creatures,
        &tiles,
    )?
    .map_or_else(Default::default, |prepared| {
        crate::spell::delayed_execution::DueSpellChildren {
            proof: prepared.children,
            fatal_holds: prepared.fatal_holds,
            damage: prepared.damage,
        }
    }))
}
