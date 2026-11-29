//! Captured native map inputs for ranged preparation without a Channel guard.

use super::*;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, check_transaction, read_spell_tile_in_transaction,
};
use crate::durability::spell_items_abi::DurableTileItems;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::carrier::ChannelRuntimeAssignmentBinding;
use std::collections::BTreeSet;
use std::convert::Infallible;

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

    pub fn target(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<SpellGroundTarget, &'static str> {
        SpellGroundTarget::for_native_tile_read_at_pin(room, &self.pin, position)
    }

    pub async fn read_combat_tile(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &SpellItemAuthority,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<crate::content::QualifiedSpellTile, NativeWorldReadError<Infallible>> {
        let tile = self
            .initialized_tile(tx, authority, room, position)
            .await?
            .ok_or(NativeWorldReadError::MissingTileMetadata)?;
        Ok(tile)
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
        let Some(tile) = self.initialized_tile(tx, authority, room, position).await? else {
            return Ok(None);
        };
        let target = self
            .target(room, position)
            .map_err(NativeWorldReadError::GroundAddress)?;
        let items = read_spell_tile_in_transaction(tx, authority, &target)
            .await
            .map_err(NativeWorldReadError::Items)?;
        Ok(Some((tile, items)))
    }

    async fn initialized_tile(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &SpellItemAuthority,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<Option<crate::content::QualifiedSpellTile>, NativeWorldReadError<Infallible>> {
        check_transaction(tx, authority)
            .await
            .map_err(NativeWorldReadError::Items)?;
        if authority.runtime_scope() != self.binding.runtime_scope()
            || authority.scope_generation() != self.binding.scope_generation().get()
            || authority.compatible_content_digest() != self.pin.server_artifact_digest()
        {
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
        Ok(Some(tile.into_owned()))
    }
}
