//! Animate Dead's detached read data. The Item transaction still owns all reservations.
use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_items_abi::{DurableCorpseReservation, DurableRuneUseReservation};
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::spell_access_facts::OwnedCastRead;
use oteryn_gameplay_durability::durability::native_world_read::{self, WorldStaticOwnerBorrow};

#[cfg(test)]
use crate::gameplay_transport::rune_use_bridge::test_faults::{Read, after_read};
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::native_animate_read::AnimateGeometry;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::native_animate_read::{AnimateSnapshot, AnimateTiles, StagedAnimateItems};

/// Check source rows before acquiring the Channel spell lane. NOWAIT also
/// frees the durability holder for movement while another transaction owns a
/// Ground or carried Item row. The writer still proves actual Item custody.
pub(super) async fn stage_item_revisions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
            crate::gameplay_transport::flag_busy(busy);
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
    #[cfg(test)]
    if staged.is_none() {
        after_read(Read::ItemsBusy).await;
    }
    Ok(staged)
}

pub(super) struct AnimateRead {
    pub(super) owned: OwnedCastRead,
    pub(super) tiles: Option<AnimateTiles>,
    pub(super) promoted: bool,
    pub(super) group: crate::durability::spell_familiar_group::FamiliarGroupSnapshot,
    pub(super) black: Option<bool>,
    pub(super) corpse: Result<DurableCorpseReservation, SpellCastDisposition>,
    pub(super) rune: Result<DurableRuneUseReservation, item_tx::SpellItemError>,
    pub(super) talisman: Option<crate::durability::task_board::BountyTalismanSnapshot>,
    pub(super) reconnect:
        Option<crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition>,
}

impl AnimateRead {
    #[allow(
        clippy::too_many_arguments,
        reason = "bind all reads to the actual cast transaction"
    )]
    pub(super) async fn read(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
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
        let group = native_companion_item_cast::read_group(tx, owner.root, authority)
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
                native_companion_item_cast::read_corpse(tx, authority, content, address).await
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
        #[cfg(test)]
        after_read(Read::Reconnect).await;
        let tiles = if let Some(geometry) = &snapshot.geometry {
            Some(geometry.read(tx, authority, snapshot.target).await)
        } else {
            // A source-authored mutable cell is qualified by its initialization owner.
            // The ordinary geometry reader still owns that uncommon qualification path.
            None
        };
        #[cfg(test)]
        after_read(Read::Tile).await;
        let (definition, placement) = &snapshot.source;
        let rune =
            rune_item_cast::reserve_at(tx, authority, content, intent, definition, placement).await;
        if let Ok(reservation) = &rune {
            item_tx::validate_rune_reservation_in_transaction(tx, authority, reservation)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        }
        #[cfg(test)]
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

    pub(super) fn geometry_is_current(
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
