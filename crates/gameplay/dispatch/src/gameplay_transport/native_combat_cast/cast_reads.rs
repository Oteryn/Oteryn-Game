//! Where the preparation of a cast finds the facts that the Channel does not own: the rows of
//! its transaction, or the copies the Channel keeps in memory.
//!
//! The copy of the Ground, the parties and the Soul War taints is the one that monster turns
//! decide from. A question it cannot answer is noted: whatever the preparation then answers,
//! the cast is prepared again from the stored rows.
use super::*;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::native_world_read::NativeWorldReadError;

pub(in crate::gameplay_transport) enum CastReads<'a, 'c> {
    Stored(&'a mut Transaction<'c, Postgres>),
    Kept(Box<KeptCast<'a>>),
}

pub(in crate::gameplay_transport) struct KeptCast<'a> {
    facts: &'a MonsterTurnFacts,
    map: PreparedProjectileMap,
    missed: bool,
}

impl<'a, 'c> CastReads<'a, 'c> {
    pub(super) fn kept(facts: &'a MonsterTurnFacts, map: PreparedProjectileMap) -> Self {
        Self::Kept(Box::new(KeptCast {
            facts,
            map,
            missed: false,
        }))
    }

    /// The transaction, for a read that only the stored rows answer.
    pub(in crate::gameplay_transport) fn stored(
        &mut self,
    ) -> Option<&mut Transaction<'c, Postgres>> {
        match self {
            Self::Stored(tx) => Some(tx),
            Self::Kept(kept) => {
                kept.missed = true;
                None
            }
        }
    }

    /// The copies in memory, unless the cast reads its rows.
    pub(in crate::gameplay_transport) fn facts(&self) -> Option<&'a MonsterTurnFacts> {
        match self {
            Self::Stored(_) => None,
            Self::Kept(kept) => Some(kept.facts),
        }
    }

    /// Whether something was asked that memory does not hold.
    pub(super) fn missed(&self) -> bool {
        matches!(self, Self::Kept(kept) if kept.missed)
    }
}

impl KeptCast<'_> {
    fn projectile_tile(
        &mut self,
        room: &QualifiedNativeEntryRoom,
        position: TilePosition,
    ) -> Result<Option<(TileFlags, bool)>, SpellCastDisposition> {
        match self.map.kept_tile(room, self.facts, cell(position)) {
            Ok(None) => Ok(Some((OUTSIDE_MAP, false))),
            Ok(Some(facts)) => Ok(Some(tile_flags(facts))),
            Err(
                NativeWorldReadError::MissingTileMetadata
                | NativeWorldReadError::MissingDynamicProjectileFlags,
            ) => Ok(None),
            Err(_) => {
                self.missed = true;
                reject()
            }
        }
    }
}

/// [`read_projectile_tile`] from either source.
pub(super) async fn projectile_tile(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    position: TilePosition,
) -> Result<Option<(TileFlags, bool)>, SpellCastDisposition> {
    match reads {
        CastReads::Stored(tx) => {
            read_projectile_tile(tx, authority, room, runtime, objects, position).await
        }
        CastReads::Kept(kept) => kept.projectile_tile(room, position),
    }
}

/// [`read_tile`] from either source.
pub(super) async fn cast_tile(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    position: TilePosition,
) -> Result<TileFlags, SpellCastDisposition> {
    projectile_tile(reads, authority, room, runtime, objects, position)
        .await?
        .map(|(flags, _)| flags)
        .ok_or(SpellCastDisposition::Rejected)
}
