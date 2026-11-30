//! Owned read DATA. The caller keeps the transaction open through synchronous
//! revalidation/publication; these values never grant movement or Item mutation.
use super::*;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::spell_item_transaction::{
    SpellItemScopeAuthority, check_scope_transaction, read_creature_scope_tile_in_transaction,
};
use crate::durability::spell_items_abi::DurableTileItems;

#[derive(Clone)]
pub struct PreparedCreatureTileRead {
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
    activation: u64,
    client: [u8; 32],
    position: MovementLocalPosition,
    target: SpellGroundTarget,
    tile: Option<crate::content::QualifiedSpellTile>,
}

/// Unknown mutable stacks still require their initialization receipt owner.
/// They are never represented by a proved-empty cell in this detached path.
pub fn prepare_creature_tile_read<O: NativeWorldObjectRead + ?Sized>(
    room: &crate::content::QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &O,
    position: MovementLocalPosition,
) -> Result<PreparedCreatureTileRead, NativeWorldReadError<O::Error>> {
    let owner = qualified_static_owner(room, runtime, objects)?;
    if matches!(owner, WorldStaticOwnerBorrow::Entry(_)) && owner.blocks_movement(position) {
        return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
    }
    let target = SpellGroundTarget::for_native_tile_read(room, runtime, position)
        .map_err(NativeWorldReadError::GroundAddress)?;
    Ok(PreparedCreatureTileRead {
        scope: runtime.binding().runtime_scope(),
        generation: runtime.binding().scope_generation().get(),
        activation: runtime.content_pin().activation_sequence(),
        client: runtime.content_pin().client_artifact_digest(),
        position,
        target,
        tile: tile::<O::Error>(room, position)?.map(std::borrow::Cow::into_owned),
    })
}
impl PreparedCreatureTileRead {
    pub fn current_for<O: NativeWorldObjectRead + ?Sized>(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
    ) -> bool {
        prepare_creature_tile_read(room, runtime, objects, self.position).is_ok_and(|now| {
            self.scope == now.scope
                && self.generation == now.generation
                && self.activation == now.activation
                && self.client == now.client
                && self.target == now.target
                && self.tile == now.tile
        })
    }
    pub fn position(&self) -> MovementLocalPosition {
        self.position
    }
}

pub struct ReadCreatureTile {
    prepared: PreparedCreatureTileRead,
    items: DurableTileItems,
}
impl ReadCreatureTile {
    pub fn prepared(&self) -> &PreparedCreatureTileRead {
        &self.prepared
    }
    pub fn qualified_tile(&self) -> Option<&crate::content::QualifiedSpellTile> {
        self.prepared.tile.as_ref()
    }
    pub fn items(&self) -> &DurableTileItems {
        &self.items
    }
}

/// No Runtime or LocalObject borrow crosses either SQL await. The independent
/// scope fence and actual scoped Item row locks remain the existing reader's.
pub async fn read_prepared_creature_tile_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    authority: &SpellItemScopeAuthority,
    prepared: &PreparedCreatureTileRead,
) -> Result<ReadCreatureTile, NativeWorldReadError<std::convert::Infallible>> {
    if authority.runtime_scope() != prepared.scope || authority.generation() != prepared.generation
    {
        return Err(NativeWorldReadError::AuthorityMismatch);
    }
    check_scope_transaction(tx, authority)
        .await
        .map_err(NativeWorldReadError::Items)?;
    let items = read_creature_scope_tile_in_transaction(tx, authority, &prepared.target)
        .await
        .map_err(NativeWorldReadError::Items)?;
    if prepared.tile.is_none() && !items.items.is_empty() {
        return Err(NativeWorldReadError::MissingTileMetadata);
    }
    check_scope_transaction(tx, authority)
        .await
        .map_err(NativeWorldReadError::Items)?;
    Ok(ReadCreatureTile {
        prepared: prepared.clone(),
        items,
    })
}

/// Qualified projectile-read inputs detached from the runtime and LocalObject locks.
#[derive(PartialEq, Eq)]
pub struct PreparedProjectileTileRead {
    binding: oteryn_gameplay_entities::carrier::ChannelRuntimeAssignmentBinding,
    position: MovementLocalPosition,
    digest: [u8; 32],
    target: SpellGroundTarget,
}

impl PreparedProjectileTileRead {
    pub fn prepare<O: NativeWorldObjectRead + ?Sized>(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
        position: MovementLocalPosition,
    ) -> Result<Self, NativeWorldReadError<O::Error>> {
        let owner = qualified_static_owner(room, runtime, objects)?;
        if matches!(owner, WorldStaticOwnerBorrow::Entry(_)) && owner.blocks_movement(position) {
            return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
        }
        let target = SpellGroundTarget::for_native_tile_read(room, runtime, position)
            .map_err(NativeWorldReadError::GroundAddress)?;
        Ok(Self {
            binding: runtime.binding(),
            position,
            digest: runtime.content_pin().server_artifact_digest(),
            target,
        })
    }

    async fn read(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        room: &crate::content::QualifiedNativeEntryRoom,
    ) -> Result<Option<bool>, NativeWorldReadError<std::convert::Infallible>> {
        if room.compiled().server_digest() != self.digest {
            return Err(NativeWorldReadError::AuthorityMismatch);
        }
        let tile = match tile(room, self.position) {
            Ok(tile) => tile,
            Err(NativeWorldReadError::MissingTileMetadata) => {
                initialized_mutable_tile(tx, room, self.binding, self.position, &self.target, false)
                    .await?
            }
            Err(error) => return Err(error),
        };
        let Some(tile) = tile.filter(|tile| tile.ground_present()) else {
            return Ok(None);
        };
        let actual = crate::durability::spell_item_transaction::observe_spell_tile(
            tx,
            self.binding.runtime_scope(),
            self.binding.scope_generation().get(),
            &self.target,
        )
        .await
        .map_err(NativeWorldReadError::Items)?;
        Ok(Some(
            tile.flags().block_projectile || actual.items.iter().any(|i| i.blocks_projectile),
        ))
    }
}

impl crate::durability::DurabilityRoot {
    /// Read both active session fences and the projectile path in one advisory snapshot.
    pub async fn observe_trade_sight(
        &self,
        recovery: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
        fences: [crate::durability::item_transfer::CurrentCharacterItemFence; 2],
        room: &crate::content::QualifiedNativeEntryRoom,
        tiles: &[(PreparedProjectileTileRead, bool)],
    ) -> Result<Option<bool>, crate::durability::DurabilityError> {
        use crate::durability::{
            DurabilityError, character_authority::observe_recovery_fence,
            character_progression::observe_item_only_fence, db,
            fresh_admission::FreshAdmissionStore,
        };
        let recovery = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let store = FreshAdmissionStore::from_root(self.clone());
        let mut context = (node, room, tiles);
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (node, room, tiles) = *ctx;
                    let mut tx = db::begin_observation_transaction(holder, deadline).await?;
                    observe_recovery_fence(&mut tx, &recovery).await?;
                    for fence in &fences {
                        let current = store
                            .current_session_in_transaction(&mut tx, fence.game_session_id)
                            .await?;
                        if current.session_state() != crate::foundation::GameSessionState::Active
                            || current.current_game_session_id() != fence.game_session_id
                            || current.commit().character_id().as_bytes()
                                != fence.character_id.as_bytes()
                            || current.current_connection_generation()
                                != fence.connection_generation
                            || current.current_character_lease().generation()
                                != fence.character_lease_generation
                            || current.current_runtime_scope() != fence.runtime_scope
                            || current.current_scope_generation()
                                != fence.scope_ownership_generation
                            || observe_item_only_fence(&mut tx, fence, node)
                                .await?
                                .is_err()
                        {
                            db::commit_semantic_read(tx, deadline).await?;
                            return Ok(None);
                        }
                    }
                    let result = read_trade_tiles(&mut tx, &fences, room, tiles).await?;
                    db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }
}

/// Reused by the exchange writer after its live fences and before it moves custody.
pub(in crate::durability) async fn read_trade_tiles(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fences: &[crate::durability::item_transfer::CurrentCharacterItemFence; 2],
    room: &crate::content::QualifiedNativeEntryRoom,
    tiles: &[(PreparedProjectileTileRead, bool)],
) -> Result<Option<bool>, crate::durability::DurabilityError> {
    use crate::durability::{DurabilityError, spell_item_transaction::SpellItemError};
    for (tile, exempt) in tiles {
        if fences.iter().any(|fence| {
            fence.runtime_scope != tile.binding.runtime_scope()
                || fence.scope_ownership_generation != tile.binding.scope_generation()
        }) {
            return Ok(None);
        }
        let blocks = tile.read(tx, room).await.map_err(|error| match error {
            NativeWorldReadError::Items(SpellItemError::Database(error)) => error.into(),
            NativeWorldReadError::Items(SpellItemError::Durability(error)) => error,
            _ => DurabilityError::Unavailable,
        })?;
        if !blocks.is_some_and(|blocked| *exempt || !blocked) {
            return Ok(Some(false));
        }
    }
    Ok(Some(true))
}
