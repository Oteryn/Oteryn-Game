//! Core part of `gameplay_transport::world_map`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::item_view::ItemKey;
use crate::map::overlay::ChannelOverlay;
use crate::map::overlay::TilePos;
use crate::map::view;
use crate::map::view::MapEntryKey;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_map::MAP_TARGET_BYTES;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

/// What a map view reads: the Channel overlay over its base, the per-entry facts, and the
/// binding of the view.
pub struct MapViewSource<'a, F> {
    pub overlay: &'a ChannelOverlay,
    pub facts: &'a F,
    /// The World's existing content generation.
    pub content_generation: [u8; 32],
    /// The Channel's current World reset epoch.
    pub reset_epoch: u64,
}

impl<F: MapFacts> MapViewSource<'_, F> {
    pub fn digest(&self) -> [u8; 32] {
        self.overlay.base().digest()
    }

    /// The handle-table key of a handle-bearing entry.
    pub fn item_key(&self, key: MapEntryKey) -> ItemKey {
        match key {
            MapEntryKey::Base(placement_key) => ItemKey::MapBase {
                bundle_digest: self.digest(),
                placement_key,
                reset_epoch: self.reset_epoch,
            },
            MapEntryKey::Added(id) => ItemKey::MapAdded(id.get()),
            MapEntryKey::Ground(id) | MapEntryKey::House(id) => ItemKey::Instance(id),
        }
    }
}

/// A resolved 40-byte map target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapObjectTarget<C> {
    pub pos: TilePos,
    pub ordinal: u8,
    pub placement_key: u64,
    /// The canonical key of a RewardClaim placement bound to the entry: the `source_placement`
    /// of the MINT and audit.
    pub canonical: Option<C>,
}

/// Why a map target does not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapTargetRefusal {
    /// Another bundle digest: `STATE_REVISION_MISMATCH`, and the client resyncs.
    StateRevisionMismatch,
    /// A `USE` outcome: `NOTHING_TO_USE` or `STALE`.
    Use(UseDisposition),
}

/// Whether top-level base entry `ordinal` of `pos` exists and the overlay does not hide it.
fn unhidden_base_entry(overlay: &ChannelOverlay, pos: TilePos, ordinal: u8) -> bool {
    let Some(tile) = overlay.base().tile(pos.x, pos.y, pos.floor) else {
        return false;
    };
    let exists = tile.depths().iter().filter(|depth| **depth == 0).count() > usize::from(ordinal);
    exists
        && !overlay
            .tile(pos)
            .is_some_and(|view| view.is_hidden(ordinal))
}

pub fn placement_key_for_target(
    bundle: [u8; 32],
    target: &WorldObjectTarget,
) -> Result<u64, MapTargetRefusal> {
    let nothing = MapTargetRefusal::Use(UseDisposition::NothingToUse);
    let placement: &[u8; MAP_TARGET_BYTES] = target
        .placement
        .as_slice()
        .try_into()
        .map_err(|_| nothing)?;
    let (digest, key) = placement.split_at(32);
    if digest != bundle {
        return Err(MapTargetRefusal::StateRevisionMismatch);
    }
    Ok(u64::from_be_bytes(key.try_into().map_err(|_| nothing)?))
}

/// Resolves the 40-byte `WorldObjectTargetV1` of a bundle World (contract §4): the active digest,
/// an unhidden base entry, its `expected_revision`, then its RewardClaim binding through
/// `binding`, which writes nothing.
pub fn resolve_map_target<F: MapFacts, C>(
    source: &MapViewSource<'_, F>,
    target: &WorldObjectTarget,
    binding: impl FnOnce(u64) -> Option<C>,
) -> Result<MapObjectTarget<C>, MapTargetRefusal> {
    let nothing = MapTargetRefusal::Use(UseDisposition::NothingToUse);
    let placement_key = placement_key_for_target(source.digest(), target)?;
    let (pos, ordinal) = view::placement_of(placement_key).ok_or(nothing)?;
    if !unhidden_base_entry(source.overlay, pos, ordinal) || source.facts.base_hidden(placement_key)
    {
        return Err(nothing);
    }
    if target.expected_revision != source.facts.object_revision(placement_key) {
        return Err(MapTargetRefusal::Use(UseDisposition::StaleState));
    }
    Ok(MapObjectTarget {
        pos,
        ordinal,
        placement_key,
        canonical: binding(placement_key),
    })
}

/// The map entry a handle-bearing key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapHandleTarget {
    Base {
        pos: TilePos,
        ordinal: u8,
        placement_key: u64,
    },
    Added {
        pos: TilePos,
        id: u64,
    },
    Ground {
        pos: TilePos,
        item_instance_id: [u8; 16],
    },
}

/// Resolves the map entry of a handle's key (contract §3 Move source); `STALE` when the bundle,
/// the reset epoch or the overlay no longer holds it.
pub fn resolve_map_handle<F: MapFacts>(
    source: &MapViewSource<'_, F>,
    key: ItemKey,
) -> Result<MapHandleTarget, UseDisposition> {
    let stale = UseDisposition::StaleState;
    match key {
        ItemKey::MapBase {
            bundle_digest,
            placement_key,
            reset_epoch,
        } => {
            if bundle_digest != source.digest() || reset_epoch != source.reset_epoch {
                return Err(stale);
            }
            let (pos, ordinal) = view::placement_of(placement_key).ok_or(stale)?;
            if !unhidden_base_entry(source.overlay, pos, ordinal)
                || source.facts.base_hidden(placement_key)
            {
                return Err(stale);
            }
            Ok(MapHandleTarget::Base {
                pos,
                ordinal,
                placement_key,
            })
        }
        ItemKey::MapAdded(id) => source
            .facts
            .movement_item(id)
            .map(|(pos, _)| MapHandleTarget::Added { pos, id })
            .or_else(|| {
                source.overlay.tiles().find_map(|(pos, view)| {
                    view.added()
                        .iter()
                        .any(|entry| entry.id().get() == id)
                        .then_some(MapHandleTarget::Added { pos, id })
                })
            })
            .ok_or(stale),
        ItemKey::Instance(item_instance_id) => source
            .overlay
            .ground_entry(&item_instance_id)
            .map(|(pos, _)| MapHandleTarget::Ground {
                pos,
                item_instance_id,
            })
            .ok_or(stale),
        ItemKey::Inbox
        | ItemKey::InboxEntry(_)
        | ItemKey::Entity(_)
        | ItemKey::BrowseField { .. } => Err(stale),
    }
}
