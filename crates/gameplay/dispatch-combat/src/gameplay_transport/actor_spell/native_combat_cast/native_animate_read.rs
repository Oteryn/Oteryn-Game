//! Animate Dead's detached read data. The Item transaction still owns all reservations.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::native_world_items::QualifiedRuneDefinition;
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, read_spell_tile_in_transaction,
};
use crate::durability::spell_items_abi::DurableCorpseReservation;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    cell, rune_item_cast, sight_steps,
};
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use crate::spell::spell_presentations::QualifiedCueTile;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_durability::durability::native_world_read;
use oteryn_gameplay_durability::durability::native_world_read::WorldStaticOwnerBorrow;
use oteryn_gameplay_entities::carrier::PlayerControlFacts;
use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};

pub struct AnimateSnapshot {
    pub control: PlayerControlFacts,
    pub position: MovementPositionSnapshot,
    pub state_revision: u64,
    pub target: TilePosition,
    pub geometry: Option<AnimateGeometry>,
    pub address: Option<SpellGroundTarget>,
    pub source: (
        QualifiedRuneDefinition,
        crate::durability::item_mint::GroundPlacement,
    ),
}

impl AnimateSnapshot {
    #[allow(
        clippy::too_many_arguments,
        reason = "snapshot the existing independent owners together"
    )]
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        content: &NativeGameplayState,
        spell: &SpellDefinition,
        intent: &SpellCastIntent,
    ) -> Option<Self> {
        let SpellTarget::Position(target) = intent.target else {
            return None;
        };
        let target = TilePosition {
            x: target.x,
            y: target.y,
            floor: target.floor,
        };
        let position = runtime.read_actor_position(actor).ok()?;
        Some(Self {
            geometry: AnimateGeometry::capture(
                room,
                runtime,
                objects,
                tile(position.position()),
                target,
            ),
            control: runtime.player_control_facts(actor, session).ok()?,
            position,
            state_revision: states.get(runtime, actor, session)?.revision(),
            target,
            address: SpellGroundTarget::for_native_tile_read(room, runtime, cell(target)).ok(),
            source: rune_item_cast::source_context(session, runtime, room, content, spell).ok()?,
        })
    }

    pub fn is_current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        let session = fence.game_session_id;
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == fence.runtime_scope
            && runtime.binding().scope_generation() == fence.scope_ownership_generation
            && runtime.player_control_facts(actor, session) == Ok(self.control)
            && runtime.read_actor_position(actor) == Ok(self.position)
            && states
                .get(runtime, actor, session)
                .map(|state| state.revision())
                == Some(self.state_revision)
            && states.current_cooldown_transport(actor, session, fence.connection_generation.get())
    }
}

pub struct StagedAnimateItems {
    pub rune_revision: Option<u64>,
    pub top_item: Option<(Vec<u8>, u64)>,
}

impl StagedAnimateItems {
    pub fn matches_corpse(&self, corpse: &DurableCorpseReservation) -> bool {
        self.top_item.as_ref().is_some_and(|(id, revision)| {
            id.as_slice() == corpse.item_instance_id.as_slice()
                && *revision == corpse.state_revision
        })
    }
}

#[derive(PartialEq, Eq)]
pub struct AnimateTile {
    pub flags: TileFlags,
    pub address: Option<SpellGroundTarget>,
}

#[derive(PartialEq, Eq)]
pub struct AnimateGeometry {
    pub tiles: BTreeMap<TilePosition, AnimateTile>,
    pub cue: QualifiedCueTile,
}

impl AnimateGeometry {
    pub fn capture(
        room: &QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &LocalObjectRuntime,
        origin: TilePosition,
        target: TilePosition,
    ) -> Option<Self> {
        let static_owner =
            native_world_read::qualified_static_owner(room, runtime, objects).ok()?;
        let mut positions = BTreeSet::from([origin, target]);
        for (position, exempt) in sight_steps(origin, target).ok()? {
            if !exempt {
                positions.insert(position);
            }
        }
        let mut tiles = BTreeMap::new();
        for position in positions {
            let physical = cell(position);
            let (flags, address) = if let Some(qualified) =
                native_world_read::tile::<std::convert::Infallible>(room, physical).ok()?
            {
                if matches!(&static_owner, WorldStaticOwnerBorrow::Entry(_))
                    && static_owner.blocks_movement(physical)
                {
                    return None;
                }
                (
                    TileFlags {
                        projectile: qualified.flags().block_projectile,
                        solid: qualified.flags().block_solid,
                        floor_change: qualified.flags().floor_change,
                        protection: qualified.flags().protection_zone,
                        present: qualified.ground_present(),
                    },
                    Some(SpellGroundTarget::for_native_tile_read(room, runtime, physical).ok()?),
                )
            } else {
                (
                    TileFlags {
                        projectile: false,
                        solid: false,
                        floor_change: false,
                        protection: false,
                        present: false,
                    },
                    None,
                )
            };
            tiles.insert(position, AnimateTile { flags, address });
        }
        let cue = QualifiedCueTile::from_owners(room, runtime, cell(target)).ok()?;
        Some(Self { tiles, cue })
    }

    pub async fn read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemAuthority,
        target: TilePosition,
    ) -> AnimateTiles {
        let mut tiles = BTreeMap::new();
        for (&position, read) in &self.tiles {
            let mut flags = read.flags;
            let result = if let Some(address) = &read.address {
                read_spell_tile_in_transaction(tx, authority, address)
                    .await
                    .map(|actual| {
                        flags.projectile |= actual.items.iter().any(|item| item.blocks_projectile);
                        flags.solid |= actual.items.iter().any(|item| item.blocks_movement);
                        flags
                    })
                    .map_err(|_| SpellCastDisposition::Rejected)
            } else {
                Ok(flags)
            };
            tiles.insert(position, result);
        }
        AnimateTiles {
            tiles,
            target_flags: self.tiles[&target].flags,
            cue: self.cue.clone(),
        }
    }
}

pub struct AnimateTiles {
    pub tiles: BTreeMap<TilePosition, Result<TileFlags, SpellCastDisposition>>,
    pub target_flags: TileFlags,
    pub cue: QualifiedCueTile,
}

impl AnimateTiles {
    pub fn get(&self, position: TilePosition) -> Result<TileFlags, SpellCastDisposition> {
        self.tiles
            .get(&position)
            .copied()
            .unwrap_or(Err(SpellCastDisposition::Rejected))
    }

    pub fn flags_for_cast(
        &self,
        position: TilePosition,
        target: TilePosition,
    ) -> Result<TileFlags, SpellCastDisposition> {
        if position == target {
            Ok(self.target_flags)
        } else {
            self.get(position)
        }
    }
}
