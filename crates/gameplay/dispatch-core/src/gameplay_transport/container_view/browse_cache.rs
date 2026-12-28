//! Core part of `gameplay_transport::container_view::browse_cache`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::item_view::ItemKey;
use super::super::item_view::ViewItem;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Weak;

/// Retained only while a connection has the field open. It never enters session continuity.
#[derive(Debug, Clone)]
pub struct BrowseLease(pub Arc<()>);

impl PartialEq for BrowseLease {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for BrowseLease {}

pub type FieldKey = ([u8; 32], u64, u16, u16, i8);

#[derive(Debug)]
pub struct CachedField {
    order: Vec<ItemKey>,
    pub lease: Weak<()>,
}

/// Channel-owned ephemeral metadata; expired entries are removed on the next observation.
#[derive(Debug, Default)]
pub struct BrowseFields {
    fields: Mutex<BTreeMap<FieldKey, CachedField>>,
}

impl BrowseFields {
    /// A successful ordinary move supplies the tile notifications that polling could miss.
    /// In particular, pickup and redrop of the same instance must append it even when no
    /// viewer observed its absence (Crystal `tile.cpp:379-393`, `:504-518`). Call while the
    /// existing move lane is retained; this leaf metadata update never writes custody.
    pub fn committed_move(&self, source: ItemKey, destination: Option<WorldTilePosition>) {
        let Ok(mut fields) = self.fields.lock() else {
            return;
        };
        fields.retain(|_, field| field.lease.strong_count() > 0);
        for (key, field) in fields.iter_mut() {
            field.order.retain(|item| *item != source);
            if matches!(source, ItemKey::Instance(_))
                && destination.is_some_and(|to| {
                    to.x == i32::from(key.2)
                        && to.y == i32::from(key.3)
                        && to.floor == i16::from(key.4)
                })
            {
                field.order.push(source);
            }
        }
    }

    /// `fresh` is the complete initial browse order, filtered from the bottom-first stack.
    /// Crystal `game.cpp:5064-5072` reuses a live tile container; `tile.cpp:379-393`
    /// appends later additions while retaining the order of surviving entries.
    pub fn observe(
        &self,
        bundle_digest: [u8; 32],
        reset_epoch: u64,
        tile: TilePos,
        fresh: Vec<ViewItem>,
    ) -> Option<(Vec<ViewItem>, BrowseLease)> {
        // The full item count has the same u16 bound as browse page metadata.
        u16::try_from(fresh.len()).ok()?;
        let mut remaining = BTreeMap::new();
        for entry in &fresh {
            if remaining.insert(entry.key, *entry).is_some() {
                return None;
            }
        }
        let key = (bundle_digest, reset_epoch, tile.x, tile.y, tile.floor);
        let mut fields = self.fields.lock().ok()?;
        fields.retain(|_, field| field.lease.strong_count() > 0);
        if let Some(field) = fields.get_mut(&key)
            && let Some(lease) = field.lease.upgrade()
        {
            let mut ordered = Vec::with_capacity(fresh.len());
            for previous in &field.order {
                if let Some(current) = remaining.remove(previous) {
                    ordered.push(current);
                }
            }
            // New entries are already in tile order.
            for entry in &fresh {
                if remaining.remove(&entry.key).is_some() {
                    ordered.push(*entry);
                }
            }
            field.order = ordered.iter().map(|entry| entry.key).collect();
            return Some((ordered, BrowseLease(lease)));
        }
        let lease = Arc::new(());
        fields.insert(
            key,
            CachedField {
                order: fresh.iter().map(|entry| entry.key).collect(),
                lease: Arc::downgrade(&lease),
            },
        );
        Some((fresh, BrowseLease(lease)))
    }
}
