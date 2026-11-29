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

#[derive(Clone, PartialEq, Eq)]
enum CombatTile {
    Absent,
    Blocked,
    Present(SpellGroundTarget, crate::content::QualifiedSpellTile),
    NeedsInitialization(SpellGroundTarget),
}

/// Static combat tile data captured under the live owners. SQL still qualifies
/// mutable source cells and current Item rows using the same transaction.
#[derive(Clone, PartialEq, Eq)]
pub struct PreparedCombatTileRead {
    binding: crate::foundation::ScopeRuntimeAssignmentBinding,
    activation: u64,
    digest: [u8; 32],
    frame: [u8; 32],
    map: [u8; 32],
    position: MovementLocalPosition,
    tile: CombatTile,
}

pub fn prepare_combat_tile_read<O: NativeWorldObjectRead + ?Sized>(
    room: &crate::content::QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &O,
    position: MovementLocalPosition,
) -> Result<PreparedCombatTileRead, NativeWorldReadError<O::Error>> {
    let owner = qualified_static_owner(room, runtime, objects)?;
    let address = || {
        SpellGroundTarget::for_native_tile_read(room, runtime, position)
            .map_err(NativeWorldReadError::GroundAddress)
    };
    let tile = match tile(room, position) {
        Ok(None) => CombatTile::Absent,
        Ok(Some(_)) | Err(NativeWorldReadError::MissingTileMetadata)
            if matches!(owner, WorldStaticOwnerBorrow::Entry(_))
                && owner.blocks_movement(position) =>
        {
            CombatTile::Blocked
        }
        Ok(Some(tile)) => CombatTile::Present(address()?, tile.into_owned()),
        Err(NativeWorldReadError::MissingTileMetadata) if room.source_world().is_some() => {
            CombatTile::NeedsInitialization(address()?)
        }
        Err(NativeWorldReadError::MissingTileMetadata) => CombatTile::Blocked,
        Err(error) => return Err(error),
    };
    Ok(PreparedCombatTileRead {
        binding: runtime.binding(),
        activation: runtime.content_pin().activation_sequence(),
        digest: runtime.content_pin().server_artifact_digest(),
        frame: runtime.content_pin().frame_binding_digest(),
        map: runtime.content_pin().map_revision_digest(),
        position,
        tile,
    })
}

pub type ReadCombatTile<'a> = (
    std::borrow::Cow<'a, crate::content::QualifiedSpellTile>,
    &'a SpellGroundTarget,
);

impl PreparedCombatTileRead {
    pub fn current_for<O: NativeWorldObjectRead + ?Sized>(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
    ) -> bool {
        prepare_combat_tile_read(room, runtime, objects, self.position)
            .is_ok_and(|now| *self == now)
    }

    pub async fn read_in_transaction<'a>(
        &'a self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &crate::durability::spell_item_transaction::SpellItemAuthority,
        room: &'a crate::content::QualifiedNativeEntryRoom,
    ) -> Result<Option<ReadCombatTile<'a>>, NativeWorldReadError<std::convert::Infallible>> {
        use crate::durability::spell_item_transaction::check_transaction;
        check_transaction(tx, authority)
            .await
            .map_err(NativeWorldReadError::Items)?;
        if authority.runtime_scope() != self.binding.runtime_scope()
            || authority.scope_generation() != self.binding.scope_generation().get()
            || authority.compatible_content_digest() != self.digest
            || room.compiled().server_digest() != self.digest
            || room.frame_binding().digest() != self.frame
            || room.map_revision_digest() != self.map
            || room.movement_cells().scope().world_id != self.binding.world_id()
        {
            return Err(NativeWorldReadError::AuthorityMismatch);
        }
        match &self.tile {
            CombatTile::Absent => Ok(None),
            CombatTile::Blocked => Err(NativeWorldReadError::MissingTileMetadata),
            CombatTile::Present(target, tile) => {
                Ok(Some((std::borrow::Cow::Borrowed(tile), target)))
            }
            CombatTile::NeedsInitialization(target) => initialized_source_tile_in_transaction(
                tx,
                room,
                self.binding,
                self.digest,
                self.position,
                target,
            )
            .await
            .map(|tile| tile.map(|tile| (tile, target))),
        }
    }
}
