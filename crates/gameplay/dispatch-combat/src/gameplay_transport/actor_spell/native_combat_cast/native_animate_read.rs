//! Animate Dead's detached read data. The Item transaction still owns all reservations.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::native_world_items::QualifiedRuneDefinition;
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, read_spell_tile_in_transaction,
};
use crate::durability::spell_items_abi::DurableCorpseReservation;
use crate::durability::spell_items_abi::DurableRuneUseReservation;
use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::actor_spell::native_combat_cast::refusal_on_live_transaction;
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    cell, rune_item_cast, sight_steps,
};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::rune_use_bridge::test_faults::{Read, after_read};
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use crate::spell::spell_presentations::QualifiedCueTile;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::tile;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_access_facts::OwnedCastRead;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_durability::durability::native_world_read;
use oteryn_gameplay_durability::durability::native_world_read::WorldStaticOwnerBorrow;
use oteryn_gameplay_entities::carrier::PlayerControlFacts;
use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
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

/// Check source rows before acquiring the Channel spell lane. NOWAIT also
/// frees the durability holder for movement while another transaction owns a
/// Ground or carried Item row. The writer still proves actual Item custody.
pub async fn stage_item_revisions(
    owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
    fence: CurrentCharacterGameplayFence,
    snapshot: &AnimateSnapshot,
    instance: [u8; 16],
) -> Result<Option<StagedAnimateItems>, DurabilityError> {
    let scope = fence.runtime_scope;
    let (scope_kind, channel, instance_scope) = match scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => {
            (1_i16, Some(*channel_id.as_bytes()), None)
        }
        RuntimeScopeRefV1::Instance { instance_id, .. } => (2, None, Some(instance_id)),
    };
    let world = *scope.world_id().as_bytes();
    let source = snapshot.source.1.clone();
    let target = snapshot
        .address
        .as_ref()
        .map(|address| address.spatial_position.clone());
    let mut positions = BTreeSet::from([source.spatial_position.clone()]);
    positions.extend(target.iter().cloned());
    if let Some(geometry) = &snapshot.geometry {
        positions.extend(geometry.tiles.values().filter_map(|tile| {
            tile.address
                .as_ref()
                .map(|address| address.spatial_position.clone())
        }));
    }
    let positions: Vec<_> = positions.into_iter().collect();
    let limit = i64::try_from(positions.len()).map_err(|_| DurabilityError::Unavailable)? * 501;
    let pass = match owner.root.checkout_semantic_pass().checkout_outcome() {
        crate::durability::CheckoutOutcome::Acquired(pass) => pass,
        crate::durability::CheckoutOutcome::Busy(busy) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
            return Err(DurabilityError::RootNotReady);
        }
        crate::durability::CheckoutOutcome::Failed(error) => return Err(error),
    };
    let staged = pass.run(move |holder, deadline| Box::pin(async move {
        let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
        sqlx::query("SET LOCAL lock_timeout = '1ms'").execute(&mut *tx).await?;
        let items = async {
            let revision: Option<String> = sqlx::query_scalar(
                "SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND lifecycle=1 FOR UPDATE NOWAIT",
            ).bind(instance.as_slice()).bind(world.as_slice()).fetch_optional(&mut *tx).await?;
            let ground = sqlx::query(
                "SELECT uuid_send(i.item_instance_id),i.state_revision::text,g.spatial_position FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id,world_id)
                 WHERE g.world_id=encode($1,'hex')::uuid AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid
                   AND g.instance_id IS NOT DISTINCT FROM encode($3,'hex')::uuid AND g.spatial_position=ANY($4)
                   AND g.map_revision=$5 AND g.content_revision=$6 AND g.native_room_placement_context=$7
                   AND i.lifecycle=1 AND g.scope_kind=$9
                 ORDER BY g.spatial_position,g.stack_ordinal DESC NULLS FIRST,i.item_instance_id LIMIT $8 FOR UPDATE OF i NOWAIT",
            ).bind(world.as_slice()).bind(channel.as_ref().map(|v| v.as_slice()))
            .bind(instance_scope.as_ref().map(|v| v.as_slice())).bind(positions)
            .bind(&source.map_revision).bind(&source.content_revision).bind(&source.native_room_placement_context)
            .bind(limit).bind(scope_kind).fetch_all(&mut *tx).await?;
            Ok::<_, sqlx::Error>((revision, ground))
        }.await;
        tx.rollback().await?;
        let (revision, ground) = match items {
            Ok(items) => items,
            Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03") => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        use sqlx::Row;
        let parse = |n: String| n.parse().map_err(|_| DurabilityError::InvalidStoredState);
        let rune_revision = revision.map(parse).transpose()?;
        let mut top_item = None;
        if let Some(target) = target {
            for row in ground {
                if row.try_get::<Vec<u8>, _>(2)? == target {
                    top_item = Some((row.try_get(0)?, parse(row.try_get(1)?)?));
                    break;
                }
            }
        }
        Ok(Some(StagedAnimateItems { rune_revision, top_item }))
    })).await?;
    #[cfg(any(test, feature = "test-support"))]
    if staged.is_none() {
        after_read(Read::ItemsBusy).await;
    }
    Ok(staged)
}

pub struct AnimateRead {
    pub owned: OwnedCastRead,
    pub tiles: Option<AnimateTiles>,
    pub promoted: bool,
    pub group: crate::durability::spell_familiar_group::FamiliarGroupSnapshot,
    pub black: Option<bool>,
    pub corpse: Result<DurableCorpseReservation, SpellCastDisposition>,
    pub rune: Result<DurableRuneUseReservation, item_tx::SpellItemError>,
    pub talisman: Option<crate::durability::task_board::BountyTalismanSnapshot>,
    pub reconnect:
        Option<crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition>,
}

impl AnimateRead {
    #[allow(
        clippy::too_many_arguments,
        reason = "bind all reads to the actual cast transaction"
    )]
    pub async fn read(
        owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemAuthority,
        snapshot: &AnimateSnapshot,
        fence: CurrentCharacterGameplayFence,
        original: CurrentCharacterGameplayFence,
        active: &crate::content::ActiveGeneration,
        content: &NativeGameplayState,
        intent: &ItemSpellCastIntent,
        fresh: bool,
    ) -> Result<Self, DurabilityError> {
        let item_fence = fence.item_fence();
        let owned =
            crate::gameplay_transport::spell_access_facts::read_owned_cast_facts_in_transaction(
                tx,
                owner.root,
                owner.character,
                owner.holder,
                &item_fence,
                authority.command(),
                active,
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        let promoted = fresh
            && crate::durability::character_promotion::read_durable_promotion(
                tx,
                fence.character_id,
            )
            .await?;
        let group = crate::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::read_group(tx, owner.root, authority)
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        let black = crate::durability::pvp_live::read_expert_pvp_context_in_transaction(
            tx, owner.root, authority,
        )
        .await
        .ok()
        .map(|(_, black)| black);
        let corpse = match &snapshot.address {
            Some(address) => {
                crate::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::read_corpse(tx, authority, content, address).await
            }
            None => Err(SpellCastDisposition::TargetIllegal),
        };
        let reconnect =
            crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                tx,
                authority,
                &original,
                &item_fence,
            )
            .await?;
        #[cfg(any(test, feature = "test-support"))]
        after_read(Read::Reconnect).await;
        let tiles = if let Some(geometry) = &snapshot.geometry {
            Some(geometry.read(tx, authority, snapshot.target).await)
        } else {
            // A source-authored mutable cell is qualified by its initialization owner.
            // The ordinary geometry reader still owns that uncommon qualification path.
            None
        };
        #[cfg(any(test, feature = "test-support"))]
        after_read(Read::Tile).await;
        let (definition, placement) = &snapshot.source;
        let rune =
            crate::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::reserve_at(
                tx, authority, content, intent, definition, placement,
            )
            .await;
        if let Ok(reservation) = &rune {
            item_tx::validate_rune_reservation_in_transaction(tx, authority, reservation)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        }
        #[cfg(any(test, feature = "test-support"))]
        after_read(Read::Rune).await;
        // A historical receipt may legitimately have spent the rune and corpse.
        // Ordinary reservation refusals leave the transaction available for reconciliation.
        refusal_on_live_transaction(tx).await?;
        let talisman = if fresh {
            Some(crate::durability::task_board::read_talisman_in_transaction(tx, fence).await?)
        } else {
            None
        };
        Ok(Self {
            owned,
            tiles,
            promoted,
            group,
            black,
            corpse,
            rune,
            talisman,
            reconnect,
        })
    }

    pub fn geometry_is_current(
        snapshot: &AnimateSnapshot,
        room: &QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &LocalObjectRuntime,
    ) -> bool {
        if let Some(geometry) = &snapshot.geometry {
            return AnimateGeometry::capture(
                room,
                runtime,
                objects,
                tile(snapshot.position.position()),
                snapshot.target,
            )
            .as_ref()
                == Some(geometry);
        }
        let Ok(owner) = native_world_read::qualified_static_owner(room, runtime, objects) else {
            return false;
        };
        !matches!(&owner, WorldStaticOwnerBorrow::Entry(_))
            || !owner.blocks_movement(cell(snapshot.target))
    }
}
