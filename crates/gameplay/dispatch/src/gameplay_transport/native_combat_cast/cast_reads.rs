//! Where the preparation of a cast finds the facts that the Channel does not own: the rows of
//! its transaction, or the copies the Channel keeps in memory.
//!
//! The copy of the Ground, the parties and the Soul War taints is the one that monster turns
//! decide from. A question it cannot answer is noted: whatever the preparation then answers,
//! the cast is prepared again from the stored rows.
use super::*;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::cast_reads::CastReads;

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
