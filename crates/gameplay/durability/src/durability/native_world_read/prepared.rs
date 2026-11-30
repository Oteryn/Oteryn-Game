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

/// Read the same qualified tile from a detached snapshot without custody locks.
pub async fn observe_prepared_creature_tile(
    observation: &mut crate::durability::spell_item_transaction::SpellItemScopeObservation<'_, '_>,
    prepared: &PreparedCreatureTileRead,
) -> Result<ReadCreatureTile, NativeWorldReadError<std::convert::Infallible>> {
    if !observation.matches(prepared.scope, prepared.generation) {
        return Err(NativeWorldReadError::AuthorityMismatch);
    }
    let items = observation
        .read_tile(&prepared.target)
        .await
        .map_err(NativeWorldReadError::Items)?;
    if prepared.tile.is_none() && !items.items.is_empty() {
        return Err(NativeWorldReadError::MissingTileMetadata);
    }
    Ok(ReadCreatureTile {
        prepared: prepared.clone(),
        items,
    })
}

/// Read data for a sight probe, qualified under the live map owners. SQL can
/// resolve initialization receipts and ground rows after those owners unlock.
pub struct PreparedSpellTileRead<'room> {
    room: &'room crate::content::QualifiedNativeEntryRoom,
    binding: oteryn_gameplay_entities::carrier::ChannelRuntimeAssignmentBinding,
    digest: [u8; 32],
    position: MovementLocalPosition,
    target: SpellGroundTarget,
    tile: Option<crate::content::QualifiedSpellTile>,
}

pub fn prepare_spell_tile_read<'room, O: NativeWorldObjectRead + ?Sized>(
    room: &'room crate::content::QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &O,
    position: MovementLocalPosition,
) -> Result<Option<PreparedSpellTileRead<'room>>, NativeWorldReadError<O::Error>> {
    let tile = match tile(room, position) {
        Ok(None) => return Ok(None),
        Ok(Some(tile)) => Some(tile.into_owned()),
        Err(NativeWorldReadError::MissingTileMetadata) => None,
        Err(error) => return Err(error),
    };
    let owner = qualified_static_owner(room, runtime, objects)?;
    if matches!(owner, WorldStaticOwnerBorrow::Entry(_)) && owner.blocks_movement(position) {
        return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
    }
    let target = SpellGroundTarget::for_native_tile_read(room, runtime, position)
        .map_err(NativeWorldReadError::GroundAddress)?;
    Ok(Some(PreparedSpellTileRead {
        room,
        binding: runtime.binding(),
        digest: runtime.content_pin().server_artifact_digest(),
        position,
        target,
        tile,
    }))
}

impl PreparedSpellTileRead<'_> {
    /// Returns ground presence and projectile obstruction under the session's SQL fence.
    pub async fn read_sight_in_transaction(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &crate::durability::spell_item_transaction::SpellItemAuthority,
    ) -> Result<(bool, bool), NativeWorldReadError<std::convert::Infallible>> {
        use crate::durability::spell_item_transaction::{
            check_transaction, read_spell_tile_in_transaction,
        };
        check_transaction(tx, authority)
            .await
            .map_err(NativeWorldReadError::Items)?;
        if authority.runtime_scope() != self.binding.runtime_scope()
            || authority.scope_generation() != self.binding.scope_generation().get()
            || authority.compatible_content_digest() != self.digest
        {
            return Err(NativeWorldReadError::AuthorityMismatch);
        }
        let initialized;
        let tile = if let Some(tile) = self.tile.as_ref() {
            tile
        } else {
            initialized = initialized_source_tile(
                tx,
                self.room,
                self.binding,
                self.digest,
                self.position,
                &self.target,
            )
            .await?;
            &initialized
        };
        let actual = read_spell_tile_in_transaction(tx, authority, &self.target)
            .await
            .map_err(NativeWorldReadError::Items)?;
        Ok((
            tile.ground_present(),
            tile.flags().block_projectile || actual.items.iter().any(|item| item.blocks_projectile),
        ))
    }
}
