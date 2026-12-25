//! Captured native map inputs for ranged preparation without a Channel guard.

use super::*;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, SpellItemError, check_transaction, decode_tile_rows,
    read_spell_tile_in_transaction, scoped_tile_rows,
};
use crate::durability::spell_items_abi::DurableTileItems;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::carrier::ChannelRuntimeAssignmentBinding;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::sync::{MutexGuard, PoisonError};

/// What sight, placement and protection checks need from one tile: its static map facts joined
/// with the Item rows on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatTileFacts {
    pub blocks_projectile: bool,
    pub blocks_movement: bool,
    pub floor_change: bool,
    pub protection_zone: bool,
    pub ground_present: bool,
    /// The static map fact alone.
    pub immovable_block_solid: bool,
}

impl CombatTileFacts {
    pub fn join(tile: &crate::content::QualifiedSpellTile, items: &DurableTileItems) -> Self {
        let flags = tile.flags();
        Self {
            blocks_projectile: flags.block_projectile
                || items.items.iter().any(|item| item.blocks_projectile),
            blocks_movement: flags.block_solid
                || items.items.iter().any(|item| item.blocks_movement),
            floor_change: flags.floor_change,
            protection_zone: flags.protection_zone,
            ground_present: tile.ground_present(),
            immovable_block_solid: flags.immovable_block_solid,
        }
    }
}

/// Tiles read in one transaction before its owner took the Channel guards. Their Item rows stay
/// locked by that transaction. `None` is a tile without qualified facts.
pub struct CombatTilePrefetch {
    map: PreparedProjectileMap,
    transaction: String,
    tiles: BTreeMap<LogicalCell, Option<CombatTileFacts>>,
}

pub struct PreparedProjectileMap {
    binding: ChannelRuntimeAssignmentBinding,
    pin: ChannelContentPin,
    entry_blockers: BTreeSet<LogicalCell>,
}

impl PreparedProjectileMap {
    pub fn new<O: NativeWorldObjectRead + ?Sized>(
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
    ) -> Result<Self, NativeWorldReadError<O::Error>> {
        let pin = runtime.content_pin();
        let start = pin.entry_start();
        let owner = qualified_static_owner(room, runtime, objects)?;
        Ok(Self {
            binding: runtime.binding(),
            pin: ChannelContentPin::from_activation(
                pin.world_id(),
                pin.activation_sequence(),
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
            entry_blockers: match owner {
                WorldStaticOwnerBorrow::Entry(objects) => objects.blocking_cells().clone(),
                _ => BTreeSet::new(),
            },
        })
    }

    pub fn current_for<O: NativeWorldObjectRead + ?Sized>(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
    ) -> bool {
        runtime.owner_fence().is_ok()
            && runtime.binding() == self.binding
            && runtime.content_pin() == &self.pin
            && qualified_static_owner(room, runtime, objects).is_ok_and(|owner| match owner {
                WorldStaticOwnerBorrow::Entry(objects) => {
                    &self.entry_blockers == objects.blocking_cells()
                }
                _ => true,
            })
    }

    fn serves(&self, authority: &SpellItemAuthority) -> bool {
        authority.runtime_scope() == self.binding.runtime_scope()
            && authority.scope_generation() == self.binding.scope_generation().get()
            && authority.compatible_content_digest() == self.pin.server_artifact_digest()
    }

    /// Reads `positions` without a Channel guard. A position the map does not hold, or one whose
    /// facts are refused, is left out: the guarded read answers for it.
    pub async fn prefetch(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &SpellItemAuthority,
        room: &crate::content::QualifiedNativeEntryRoom,
        positions: impl IntoIterator<Item = MovementLocalPosition>,
    ) -> Result<CombatTilePrefetch, SpellItemError> {
        check_transaction(tx, authority).await?;
        let mut tiles = BTreeMap::new();
        if self.serves(authority) {
            for position in positions {
                match self.fetch(tx, room, position).await {
                    Ok(Some(facts)) => {
                        tiles.insert(cell(position), Some(facts));
                    }
                    Ok(None) => {}
                    Err(
                        NativeWorldReadError::MissingTileMetadata
                        | NativeWorldReadError::MissingDynamicProjectileFlags,
                    ) => {
                        tiles.insert(cell(position), None);
                    }
                    // A failed statement ends the transaction; a refused fact does not.
                    Err(NativeWorldReadError::Items(
                        error @ (SpellItemError::Database(_) | SpellItemError::Durability(_)),
                    )) => return Err(error),
                    Err(_) => {}
                }
            }
        }
        Ok(CombatTilePrefetch {
            map: self,
            transaction: authority.physical_transaction.clone(),
            tiles,
        })
    }

    /// One tile of a bundle map with its Items from the memory of the Channel. A bundle tile
    /// carries its complete source stack, so no initialization receipt is needed. An error that
    /// is not a refused tile means the memory cannot answer.
    pub fn kept_tile(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        facts: &crate::durability::monster_turn_facts::MonsterTurnFacts,
        position: MovementLocalPosition,
    ) -> Result<Option<CombatTileFacts>, NativeWorldReadError<Infallible>> {
        let Some(tile) = tile::<Infallible>(room, position)? else {
            return Ok(None);
        };
        if self.entry_blockers.contains(&cell(position)) {
            return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
        }
        let target = self
            .target(room, position)
            .map_err(NativeWorldReadError::GroundAddress)?;
        let items = facts
            .tile_items(position, target)
            .map_err(NativeWorldReadError::Items)?;
        Ok(Some(CombatTileFacts::join(&tile, &items)))
    }

    /// The caller has checked the transaction and the authority.
    async fn fetch(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<Option<CombatTileFacts>, NativeWorldReadError<Infallible>> {
        let Some(tile) =
            initialized_tile_at_binding(tx, room, self.binding, &self.pin, position).await?
        else {
            return Ok(None);
        };
        if self.entry_blockers.contains(&cell(position)) {
            return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
        }
        let target = self
            .target(room, position)
            .map_err(NativeWorldReadError::GroundAddress)?;
        let generation = self.binding.scope_generation().get();
        let rows = scoped_tile_rows(tx, self.binding.runtime_scope(), generation, &target, true)
            .await
            .map_err(NativeWorldReadError::Items)?;
        let items =
            decode_tile_rows(rows, generation, &target).map_err(NativeWorldReadError::Items)?;
        Ok(Some(CombatTileFacts::join(&tile, &items)))
    }

    pub fn target(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<SpellGroundTarget, &'static str> {
        SpellGroundTarget::for_pinned_tile_read(room, &self.pin, position)
    }

    pub async fn read_geometry<'room>(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &SpellItemAuthority,
        room: &'room crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<
        Option<std::borrow::Cow<'room, crate::content::QualifiedSpellTile>>,
        NativeWorldReadError<Infallible>,
    > {
        check_transaction(tx, authority)
            .await
            .map_err(NativeWorldReadError::Items)?;
        if !self.serves(authority) {
            return Err(NativeWorldReadError::AuthorityMismatch);
        }
        let Some(tile) =
            initialized_tile_at_binding(tx, room, self.binding, &self.pin, position).await?
        else {
            return Ok(None);
        };
        if self.entry_blockers.contains(&cell(position)) {
            return Err(NativeWorldReadError::MissingDynamicProjectileFlags);
        }
        Ok(Some(tile))
    }

    pub async fn read_tile(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &SpellItemAuthority,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<
        Option<(crate::content::QualifiedSpellTile, DurableTileItems)>,
        NativeWorldReadError<Infallible>,
    > {
        let Some(tile) = self.read_geometry(tx, authority, room, position).await? else {
            return Ok(None);
        };
        let target = self
            .target(room, position)
            .map_err(NativeWorldReadError::GroundAddress)?;
        let items = read_spell_tile_in_transaction(tx, authority, &target)
            .await
            .map_err(NativeWorldReadError::Items)?;
        Ok(Some((tile.into_owned(), items)))
    }
}

/// ARCH-SPELL-LOCK-2 §1.5: while the owner holds the Channel guards, tile reads of its
/// transaction answer from the prefetch, and a tile read in place is kept for the next reader.
/// The owner stops this before it releases the guards or writes a ground Item.
impl SpellItemAuthority {
    fn tiles(&self) -> MutexGuard<'_, Option<CombatTilePrefetch>> {
        self.served_tiles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Call with the Channel guards held. A prefetch of another transaction, or one whose map or
    /// blocking cells have changed since, is dropped.
    pub fn serve_tiles<O: NativeWorldObjectRead + ?Sized>(
        &self,
        prefetch: CombatTilePrefetch,
        room: &crate::content::QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &O,
    ) {
        let current = prefetch.transaction == self.physical_transaction
            && prefetch.map.serves(self)
            && prefetch.map.current_for(room, runtime, objects);
        *self.tiles() = current.then_some(prefetch);
    }

    pub fn stop_serving_tiles(&self) {
        *self.tiles() = None;
    }

    pub fn serves_tiles(&self) -> bool {
        self.tiles().is_some()
    }

    /// `None`: the tile has to be read in place.
    pub fn served_tile(
        &self,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<Option<CombatTileFacts>> {
        self.tiles()
            .as_ref()
            .filter(|served| served.map.binding == runtime.binding())
            .and_then(|served| served.tiles.get(&cell(position)).copied())
    }

    /// Keeps a tile that was read in place in this transaction.
    pub fn keep_tile(&self, position: MovementLocalPosition, facts: Option<CombatTileFacts>) {
        if let Some(served) = self.tiles().as_mut() {
            served.tiles.insert(cell(position), facts);
        }
    }
}
