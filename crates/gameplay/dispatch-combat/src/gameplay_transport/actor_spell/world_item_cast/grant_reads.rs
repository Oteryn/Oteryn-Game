//! Where a cast that makes items finds the tile of its caster and the carried stacks: the rows
//! of its transaction, or the copies that the Channel keeps in memory.
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::item_mint::GroundPlacement;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::native_world_read::PreparedProjectileMap;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::{
    DurableInventoryConsumption, DurableInventoryGrantReservation, QualifiedItemDefinition,
};
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sqlx::{Postgres, Transaction};

pub enum GrantReads<'a, 'c> {
    Stored(&'a mut Transaction<'c, Postgres>),
    Kept(Box<KeptGrant<'a>>),
}

pub struct KeptGrant<'a> {
    facts: &'a MonsterTurnFacts,
    map: PreparedProjectileMap,
    carried: &'a ItemUseInventory,
    /// Items of a use whose commit is unknown.
    reserved: Vec<[u8; 16]>,
    grant: Option<items::CarriedGrant>,
}

impl<'a> GrantReads<'a, '_> {
    pub fn kept(
        (facts, map): (&'a MonsterTurnFacts, PreparedProjectileMap),
        carried: &'a ItemUseInventory,
        reserved: Vec<[u8; 16]>,
    ) -> Self {
        Self::Kept(Box::new(KeptGrant {
            facts,
            map,
            carried,
            reserved,
            grant: None,
        }))
    }

    /// Whether what does not fit may fall on the tile of the caster. Memory leaves such a cast to
    /// its transaction.
    pub const fn reaches_the_ground(&self) -> bool {
        matches!(self, Self::Stored(_))
    }

    /// What was planned from the carried copy.
    pub fn into_grant(self) -> Option<items::CarriedGrant> {
        match self {
            Self::Stored(_) => None,
            Self::Kept(kept) => kept.grant,
        }
    }

    /// Whether the caster stands in a protection zone. Refused where no ground is.
    pub async fn in_protection_zone(
        &mut self,
        authority: &items::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        objects: &LocalObjectRuntime,
        position: MovementLocalPosition,
    ) -> Result<bool, SpellCastDisposition> {
        let (ground, protected) = match self {
            Self::Stored(tx) => {
                let tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
                    tx, authority, room, runtime, objects, position,
                )
                .await
                .map_err(|_| SpellCastDisposition::NotAvailable)?;
                (tile.ground_present(), tile.protection_zone())
            }
            Self::Kept(kept) => {
                let tile = kept
                    .map
                    .kept_tile(room, kept.facts, position)
                    .ok()
                    .flatten()
                    .ok_or(SpellCastDisposition::NotAvailable)?;
                (tile.ground_present, tile.protection_zone)
            }
        };
        if ground {
            Ok(protected)
        } else {
            Err(SpellCastDisposition::Rejected)
        }
    }

    /// Before the first item of the cast.
    pub fn open(
        &mut self,
        backpack: &QualifiedItemDefinition,
        placement: &GroundPlacement,
    ) -> Result<(), SpellCastDisposition> {
        if let Self::Kept(kept) = self {
            let grant = items::CarriedGrant::new(kept.carried, backpack, placement)
                .ok_or(SpellCastDisposition::Rejected)?;
            kept.grant = Some(grant);
        }
        Ok(())
    }

    /// One unit of the reagent.
    pub async fn reagent(
        &mut self,
        authority: &items::SpellItemAuthority,
        reagent: &QualifiedItemDefinition,
        placement: &GroundPlacement,
    ) -> Result<DurableInventoryConsumption, SpellCastDisposition> {
        match self {
            Self::Stored(tx) => items::prepare_inventory_consumption_in_transaction(
                tx, authority, reagent, 1, None, placement,
            )
            .await
            .ok(),
            Self::Kept(kept) => {
                let KeptGrant {
                    grant, reserved, ..
                } = &mut **kept;
                grant
                    .as_mut()
                    .and_then(|grant| grant.consume(reagent, reserved))
            }
        }
        .ok_or(SpellCastDisposition::Rejected)
    }

    /// The stacks that take a part of the made items, and how many are left to make.
    pub async fn merges(
        &mut self,
        authority: &items::SpellItemAuthority,
        definition: &QualifiedItemDefinition,
        quantity: u32,
        backpack: &QualifiedItemDefinition,
        placement: &GroundPlacement,
    ) -> Result<(Vec<DurableInventoryGrantReservation>, u32), SpellCastDisposition> {
        match self {
            Self::Stored(tx) => items::prepare_inventory_merges_in_transaction(
                tx, authority, definition, quantity, backpack, placement,
            )
            .await
            .ok(),
            Self::Kept(kept) => kept
                .grant
                .as_mut()
                .and_then(|grant| grant.merge(definition, quantity)),
        }
        .ok_or(SpellCastDisposition::Rejected)
    }

    /// A new item. The writer of a stored cast finds its place itself.
    pub fn mint(
        &mut self,
        item: [u8; 16],
        definition: &QualifiedItemDefinition,
        quantity: u32,
    ) -> Result<(), SpellCastDisposition> {
        match self {
            Self::Stored(_) => Some(()),
            Self::Kept(kept) => kept
                .grant
                .as_mut()
                .and_then(|grant| grant.mint(item, definition, quantity)),
        }
        .ok_or(SpellCastDisposition::Rejected)
    }
}
