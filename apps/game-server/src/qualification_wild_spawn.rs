//! Explicit Game-owned test spawn; position is NOT a public Canary spawn record.
//! Source-qualified creature policy/geometry and actual scope/Item owners remain independent.
//! One owner serves the harness's Thalom Rat and the node-boot `spawn` control command.
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{CollisionClass, LogicalCell, QualifiedNativeEntryRoom};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityRoot, character_authority::ReconciledCharacterAuthority};
use crate::foundation::{
    ChannelRuntimeV1, CompanionSnapshot, GameSessionId, MovementLocalPosition,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
#[cfg(feature = "qualification-spawn")]
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
#[cfg(feature = "qualification-spawn")]
use oteryn_gameplay_domain::domain::forge_creature::ForgeCreature;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::sync::atomic::{AtomicU16, Ordering};

#[cfg(test)]
pub(crate) const POSITION: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};
#[cfg(test)]
pub(crate) const DECLARATION: &str = "oteryn:qualification.spawn/thalom-rat-r1";
#[cfg(test)]
const RAT_KEY: &str = "canary:creature/rat";

/// Spawn source ids of the `spawn` control command; the harness Rat keeps `u16::MAX`.
const FIRST_COMMAND_SOURCE: u16 = 40_000;
static NEXT_COMMAND_SOURCE: AtomicU16 = AtomicU16::new(FIRST_COMMAND_SOURCE);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SpawnRefusal {
    UnknownCreature,
    #[cfg(feature = "qualification-spawn")]
    IneligibleForgeCreature,
    SessionUnknown,
    NoFreeTile(String),
    Fence(String),
}

impl SpawnRefusal {
    /// The `rejected reason=` token of the control answer.
    pub(crate) const fn token(&self) -> &'static str {
        match self {
            Self::UnknownCreature => "unknown_creature",
            #[cfg(feature = "qualification-spawn")]
            Self::IneligibleForgeCreature => "ineligible_forge_creature",
            Self::SessionUnknown => "session_unknown",
            Self::NoFreeTile(_) => "no_free_tile",
            Self::Fence(_) => "fence",
        }
    }

    /// The refused rule, for the node's diagnostic line.
    pub(crate) fn detail(&self) -> Option<&str> {
        match self {
            Self::NoFreeTile(message) | Self::Fence(message) => Some(message),
            _ => None,
        }
    }

    #[cfg(test)]
    fn into_message(self) -> String {
        match self {
            Self::UnknownCreature => "qualification spawn active Creature policies: unknown".into(),
            #[cfg(feature = "qualification-spawn")]
            Self::IneligibleForgeCreature => {
                "qualification spawn creature is not Forge eligible".into()
            }
            Self::SessionUnknown => "qualification spawn session has no positioned actor".into(),
            Self::NoFreeTile(message) | Self::Fence(message) => message,
        }
    }
}

/// A fresh spawn source id for one `spawn` command.
pub(crate) fn next_command_source() -> Result<u16, SpawnRefusal> {
    NEXT_COMMAND_SOURCE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
            (next < u16::MAX - 1).then_some(next + 1)
        })
        .map_err(|_| SpawnRefusal::Fence("qualification spawn sources exhausted".into()))
}

/// The eight neighbours of `center` on its floor, orthogonal first, in a fixed order.
pub(crate) fn adjacent_cells(center: MovementLocalPosition) -> Vec<MovementLocalPosition> {
    [
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (1, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
    ]
    .into_iter()
    .filter_map(|(dx, dy)| {
        Some(MovementLocalPosition {
            x: center.x.checked_add(dx)?,
            y: center.y.checked_add(dy)?,
            floor: center.floor,
        })
    })
    .collect()
}

/// The first of `candidates` the runtime's spawn owner accepts; occupied, reserved and
/// capacity conflicts stay with that owner, which restores its state on every refusal.
pub(crate) fn place_first(
    runtime: &mut ChannelRuntimeV1,
    pin: &ChannelContentPin,
    source: u16,
    key: &str,
    candidates: &[MovementLocalPosition],
) -> Result<CompanionSnapshot, SpawnRefusal> {
    let mut last = "qualification spawn has no eligible cell".to_owned();
    for cell in candidates {
        match runtime.realize_native_qualification_spawn_for_source(source, pin.clone(), key, *cell)
        {
            Ok(snapshot) => return Ok(snapshot),
            Err(error) => last = format!("qualification spawn physical realization: {error:?}"),
        }
    }
    Err(SpawnRefusal::NoFreeTile(last))
}

/// The creature must have an active qualified policy; no key is realised from guesswork.
fn require_policy(runtime: &ChannelRuntimeV1, key: &str) -> Result<(), SpawnRefusal> {
    runtime
        .companion_policy(key)
        .map(drop)
        .map_err(|_| SpawnRefusal::UnknownCreature)
}

pub(crate) enum Placement {
    // Only the cfg(test) seam rat (realize_rat_in_transaction) places at a fixed cell.
    #[cfg_attr(not(test), allow(dead_code))]
    Fixed(MovementLocalPosition),
    Adjacent(GameSessionId),
    #[cfg(feature = "qualification-spawn")]
    Forge {
        session: GameSessionId,
        position: MovementLocalPosition,
        classification: ForgeCreature,
    },
}

/// The Rat of the seam harness, at its Thalom cell, unchanged.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn realize_rat_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    runtime: &mut ChannelRuntimeV1,
) -> Result<CompanionSnapshot, String> {
    let plan = snapshot_spawn(room, native, runtime, RAT_KEY, Placement::Fixed(POSITION))
        .map_err(SpawnRefusal::into_message)?;
    let eligible = read_spawn_tiles(tx, root, recovery, node, &plan)
        .await
        .map_err(SpawnRefusal::into_message)?;
    place_first(runtime, &plan.pin, u16::MAX, RAT_KEY, &eligible)
        .map_err(SpawnRefusal::into_message)
}

pub(crate) struct SpawnPlan {
    pin: ChannelContentPin,
    scope: crate::foundation::RuntimeScopeRefV1,
    scope_generation: u64,
    player: Option<(
        GameSessionId,
        crate::foundation::ExactActorRef,
        MovementLocalPosition,
    )>,
    targets: Vec<(
        MovementLocalPosition,
        oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget,
    )>,
    #[cfg(feature = "qualification-spawn")]
    forge: Option<ForgeCreature>,
}

pub(crate) fn snapshot_spawn(
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    placement: Placement,
) -> Result<SpawnPlan, SpawnRefusal> {
    let fence = SpawnRefusal::Fence;
    let pin = runtime.content_pin().clone();
    let cells = room.movement_cells();
    if runtime.owner_fence().is_err()
        || native.source_digest() != pin.server_artifact_digest()
        || room.compiled().server_digest() != pin.server_artifact_digest()
        || room.frame_binding().digest() != pin.frame_binding_digest()
        || room.map_revision_digest() != pin.map_revision_digest()
        || cells.scope().world_id != runtime.binding().world_id()
        || cells.scope().generation_digest != pin.server_artifact_digest()
    {
        return Err(fence(
            "qualification spawn current Content/scope mismatch".into(),
        ));
    }
    native
        .install_companion_policies(runtime)
        .map_err(|error| {
            fence(format!(
                "qualification spawn active Creature policies: {error:?}"
            ))
        })?;
    require_policy(runtime, key)?;
    #[cfg(feature = "qualification-spawn")]
    let forge = match placement {
        Placement::Forge { classification, .. } => Some(classification),
        _ => None,
    };
    let (candidates, player) = match placement {
        Placement::Fixed(position) => (vec![position], None),
        Placement::Adjacent(session) => {
            let player = positioned_player(runtime, session)?;
            (adjacent_cells(player.2), Some(player))
        }
        #[cfg(feature = "qualification-spawn")]
        Placement::Forge {
            session, position, ..
        } => (vec![position], Some(positioned_player(runtime, session)?)),
    };
    let mut targets = Vec::with_capacity(candidates.len());
    let mut skipped = "qualification spawn has no eligible cell".to_owned();
    for position in candidates {
        if let Err(reason) = static_cell_refusal(room, position) {
            skipped = reason;
            continue;
        }
        let target = oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
            room, runtime, position,
        ).map_err(|error| fence(error.to_owned()))?;
        targets.push((position, target));
    }
    if targets.is_empty() {
        return Err(SpawnRefusal::NoFreeTile(skipped));
    }
    Ok(SpawnPlan {
        pin,
        scope: runtime.binding().runtime_scope(),
        scope_generation: runtime.binding().scope_generation().get(),
        player,
        targets,
        #[cfg(feature = "qualification-spawn")]
        forge,
    })
}

fn positioned_player(
    runtime: &mut ChannelRuntimeV1,
    session: GameSessionId,
) -> Result<
    (
        GameSessionId,
        crate::foundation::ExactActorRef,
        MovementLocalPosition,
    ),
    SpawnRefusal,
> {
    let (actor, snapshot) = runtime
        .positioned_player_for_session(session)
        .map_err(|error| {
            SpawnRefusal::Fence(format!("qualification spawn session actor: {error:?}"))
        })?
        .ok_or(SpawnRefusal::SessionUnknown)?;
    Ok((session, actor, snapshot.position()))
}

pub(crate) async fn read_spawn_tiles(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    plan: &SpawnPlan,
) -> Result<Vec<MovementLocalPosition>, SpawnRefusal> {
    let fence = SpawnRefusal::Fence;
    let scope = plan.scope;
    // Qualification-only spawn: the topology's seam owns the real lane and is out of reach
    // here, so this test path proves the same Channel fixture's exact tagged scope.
    let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(scope)
        .await
        .map_err(|error| fence(format!("qualification spawn scope lane: {error:?}")))?;
    let owned = crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
        tx,
        &permit,
        root,
        recovery,
        node,
        scope,
        plan.scope_generation,
    )
    .await
    .map_err(|error| fence(format!("qualification spawn scope fence: {error:?}")))?;
    let mut eligible = Vec::with_capacity(plan.targets.len());
    for (position, target) in &plan.targets {
        let items = crate::durability::spell_item_transaction::read_qualification_scope_tile_in_transaction(
            tx, &owned, target,
        ).await.map_err(|error| fence(format!("qualification spawn current Item tile: {error:?}")))?;
        if !items
            .items
            .iter()
            .any(|item| item.blocks_movement || item.immovable_block_solid)
        {
            eligible.push(*position);
        }
    }
    if eligible.is_empty() {
        return Err(SpawnRefusal::NoFreeTile(
            "qualification spawn blocked by actual current Item owner".into(),
        ));
    }
    Ok(eligible)
}

pub(crate) fn publish_spawn(
    runtime: &mut ChannelRuntimeV1,
    plan: SpawnPlan,
    source: u16,
    key: &str,
    eligible: &[MovementLocalPosition],
) -> Result<CompanionSnapshot, SpawnRefusal> {
    let fence = SpawnRefusal::Fence;
    if runtime.owner_fence().is_err()
        || runtime.content_pin() != &plan.pin
        || runtime.binding().runtime_scope() != plan.scope
        || runtime.binding().scope_generation().get() != plan.scope_generation
    {
        return Err(fence(
            "qualification spawn runtime changed while checking tiles".into(),
        ));
    }
    if let Some((session, actor, position)) = plan.player {
        let current = runtime
            .positioned_player_for_session(session)
            .map_err(|error| fence(format!("qualification spawn session actor: {error:?}")))?;
        if !current.is_some_and(|(current_actor, snapshot)| {
            current_actor == actor && snapshot.position() == position
        }) {
            return Err(SpawnRefusal::SessionUnknown);
        }
    }
    #[cfg(feature = "qualification-spawn")]
    if let Some(kind) = plan.forge {
        let [position] = eligible else {
            return Err(SpawnRefusal::NoFreeTile(
                "qualification Forge tile is no longer eligible".into(),
            ));
        };
        return runtime
            .realize_native_qualification_spawn_with_forge(
                source,
                plan.pin,
                key,
                *position,
                Some(kind),
            )
            .map_err(|error| match error {
                CarrierError::InvalidCreatureTarget => SpawnRefusal::IneligibleForgeCreature,
                _ => SpawnRefusal::NoFreeTile(format!(
                    "qualification spawn physical realization: {error:?}"
                )),
            });
    }
    place_first(runtime, &plan.pin, source, key, eligible)
}

/// Choose a free actor identity whose ordinary Rat loot plan includes a gold coin.
#[cfg(any(test, feature = "qualification-spawn"))]
pub(crate) fn publish_gold_rat(
    runtime: &mut ChannelRuntimeV1,
    plan: SpawnPlan,
    source: u16,
    eligible: &[MovementLocalPosition],
    native: &NativeGameplayState,
) -> Result<CompanionSnapshot, SpawnRefusal> {
    use crate::combat::{LootPlanDeathKey, plan_creature_loot};
    use crate::foundation::RuntimeScopeRefV1;

    let key = "oteryn:creature.rat";
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = plan.scope
    else {
        return Err(SpawnRefusal::Fence(
            "N07c Rat requires a Channel scope".into(),
        ));
    };
    let row = native
        .reward_table()
        .row(key)
        .map_err(|error| SpawnRefusal::Fence(format!("N07c Rat reward row: {error:?}")))?;
    let reference = row
        .loot_table_ref
        .as_ref()
        .ok_or_else(|| SpawnRefusal::Fence("N07c Rat loot table missing".into()))?;
    let scope_generation = plan.scope_generation;
    runtime.with_qualification_spawn_slot(
        |id, generation| {
            let seed = LootPlanDeathKey::new(
                *world_id.as_bytes(),
                *channel_id.as_bytes(),
                scope_generation,
                id,
                generation,
            );
            plan_creature_loot(seed, reference, &row.loot_table).is_ok_and(|loot| {
                loot.entries.iter().any(|entry| {
                    entry.parent.is_none() && entry.item.production_key == "oteryn:item.tibia.i3031"
                })
            })
        },
        |runtime| {
            let (session, player, _) = plan.player.ok_or(SpawnRefusal::SessionUnknown)?;
            let rat = publish_spawn(runtime, plan, source, key, eligible)?;
            runtime.arm_qualification_melee_roll(rat.actor, player, session);
            Ok(rat)
        },
        || {
            SpawnRefusal::Fence(
                "N07c Rat precondition has no gold-producing slot in the bounded scan".into(),
            )
        },
    )
}

/// The qualified tile and source-metadata rules of one spawn cell.
fn static_cell_refusal(
    room: &QualifiedNativeEntryRoom,
    position: MovementLocalPosition,
) -> Result<(), String> {
    let cells = room.movement_cells();
    let cell = LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    };
    // The fixture room declares completely qualified source metadata, and a pending source
    // placement cannot be treated as an absent durable Item. A bundle World's room has no
    // source world and no pending placements; its Items are read per tile from the durable
    // owner by the caller, so only the bundle's own collision index qualifies the cell there.
    let pending_or_unqualified = match room.source_world() {
        Some(world) => world
            .pending_mutable_placements()
            .iter()
            .any(|placement| placement.cell() == cell),
        None => !matches!(
            cells.index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        ),
    };
    if pending_or_unqualified
        || cells.index().lookup(cells.scope(), cell) != Ok(CollisionClass::Walkable)
    {
        return Err(
            "qualification spawn cell is unknown, blocked or pending materialization".into(),
        );
    }
    let tile = cells
        .spell_tiles()
        .lookup(cells.scope(), cell)
        .map_err(|_| "qualification spawn has no exact tile metadata".to_owned())?;
    let flags = tile.flags();
    if !tile.ground_present() || flags.block_solid || flags.protection_zone || flags.floor_change {
        return Err("qualification spawn ground/solidity/PZ/floor eligibility refused".into());
    }
    Ok(())
}

#[cfg(test)]
// Test-only fixture setup; a failed setup is the test failure.
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use oteryn_gameplay_content::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };

    const SPIDER: &str = "fixture:cave_spider";
    const PLAYER_AT: MovementLocalPosition = MovementLocalPosition {
        x: 2,
        y: 11,
        floor: -7,
    };

    fn uuid(raw: u8) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = raw;
        bytes
    }

    fn policy(key: &str, digest: [u8; 32]) -> CompiledCreaturePolicies {
        CompiledCreaturePolicies::from_active_artifact(
            digest,
            vec![CompiledCreaturePolicy {
                definition_key: key.into(),
                definition_revision: "fixture:1".into(),
                display_name: "fixture creature".into(),
                maximum_health: 20,
                forge_difficulty: None,
                base_speed: 110,
                outfit_look_type: 21,
                object_look_type: None,
                summonable: false,
                convinceable: false,
                mana_cost: None,
                is_familiar: false,
                condition_immunities: vec![],
                defense: Some(1),
                armor: Some(1),
                mitigation: None,
                resistances: vec![],
                damage_immunities: vec![],
                healing_from_damage: vec![],
                preferred_distance: Some(1),
                reward_boss: Some(false),
                blocked_by_nearby_players: false,
                flags: CreatureFlags {
                    attackable: true,
                    illusionable: false,
                    health_hidden: false,
                },
            }],
        )
        .expect("qualified fixture table")
    }

    /// A Channel runtime whose only policy is `SPIDER` and whose one player stands at `PLAYER_AT`.
    fn runtime_with_player() -> (ChannelRuntimeV1, ChannelContentPin, GameSessionId) {
        let world = WorldId::decode(&uuid(1)).expect("world");
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            (PLAYER_AT.x, PLAYER_AT.y, PLAYER_AT.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&uuid(2)).expect("channel"),
            NodeId::decode(&uuid(3)).expect("node"),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin.clone(),
        )
        .expect("runtime");
        runtime
            .install_companion_policies(policy(SPIDER, pin.server_artifact_digest()))
            .expect("policies");
        let session = GameSessionId::decode(&uuid(4)).expect("session");
        let reservation = runtime.reserve_fresh_session(session).expect("reservation");
        let player = runtime.commit_fresh_session(reservation).expect("player");
        runtime
            .initialize_first_entry_position(player)
            .expect("entry position");
        (runtime, pin, session)
    }

    fn adjacent(center: MovementLocalPosition, other: MovementLocalPosition) -> bool {
        other != center
            && other.floor == center.floor
            && (other.x - center.x).abs() <= 1
            && (other.y - center.y).abs() <= 1
    }

    #[test]
    fn a_non_rat_creature_is_realised_adjacent_to_the_session_actor() {
        let (mut runtime, pin, session) = runtime_with_player();
        let (_, actor) = runtime
            .positioned_player_for_session(session)
            .expect("session read")
            .expect("positioned player");
        assert_eq!(actor.position(), PLAYER_AT);
        let cells = adjacent_cells(actor.position());
        assert_eq!(cells.len(), 8);
        let first = place_first(&mut runtime, &pin, 40_000, SPIDER, &cells).expect("first spawn");
        assert_eq!(first.state.policy.definition_key, SPIDER);
        assert!(first.state.master.is_none());
        assert_eq!(first.position, cells[0]);
        assert!(adjacent(PLAYER_AT, first.position));
        // The first cell is now occupied, so the next creature takes the next free neighbour.
        let second = place_first(&mut runtime, &pin, 40_001, SPIDER, &cells).expect("second spawn");
        assert_eq!(second.position, cells[1]);
        assert!(adjacent(PLAYER_AT, second.position));
        assert_ne!(
            first.actor.placement_identity(),
            second.actor.placement_identity()
        );
    }

    #[test]
    fn qualification_spawn_selects_a_matching_slot_without_consuming_other_slots() {
        let (mut runtime, pin, _) = runtime_with_player();
        let cells = adjacent_cells(PLAYER_AT);
        let no_slot = || SpawnRefusal::NoFreeTile("no matching slot".into());
        assert!(
            runtime
                .with_qualification_spawn_slot(
                    |_, _| false,
                    |_| panic!("no qualifying slot must not spawn a creature"),
                    no_slot,
                )
                .map(|_: CompanionSnapshot| ())
                .is_err()
        );
        assert!(
            runtime
                .with_qualification_spawn_slot(
                    |id, _| id == 3,
                    |runtime| place_first(runtime, &pin, 40_000, SPIDER, &[PLAYER_AT]),
                    no_slot,
                )
                .is_err()
        );
        let chosen = runtime
            .with_qualification_spawn_slot(
                |id, generation| id == 3 && generation == 1,
                |runtime| place_first(runtime, &pin, 40_000, SPIDER, &cells),
                || SpawnRefusal::NoFreeTile("no matching slot".into()),
            )
            .unwrap();
        assert_eq!(chosen.actor.actor_local_id(), 3);
        let ordinary = place_first(&mut runtime, &pin, 40_001, SPIDER, &cells).unwrap();
        assert_eq!(ordinary.actor.actor_local_id(), 2);
    }

    #[test]
    fn an_unknown_creature_key_is_refused_before_any_placement() {
        let (runtime, _, _) = runtime_with_player();
        assert_eq!(require_policy(&runtime, SPIDER), Ok(()));
        let refused = require_policy(&runtime, "fixture:not_a_creature");
        assert_eq!(refused, Err(SpawnRefusal::UnknownCreature));
        assert_eq!(
            refused.err().map(|refusal| refusal.token()),
            Some("unknown_creature")
        );
    }

    #[test]
    fn adjacent_cells_stay_on_the_floor_and_skip_overflow() {
        let center = MovementLocalPosition {
            x: i32::MAX,
            y: 0,
            floor: -3,
        };
        let cells = adjacent_cells(center);
        assert_eq!(cells.len(), 5);
        assert!(
            cells
                .iter()
                .all(|cell| cell.floor == -3 && adjacent(center, *cell))
        );
    }
}
