//! Crystal's shared, weak browse-field cache: live viewers share one tile order.

#[cfg(test)]
#[allow(unused_imports)]
use super::super::item_view::{ItemKey, ViewItem};
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::overlay::TilePos;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
#[cfg(test)]
#[allow(unused_imports)]
use std::sync::Arc;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::browse_cache::BrowseLease;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::browse_cache::BrowseFields;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    type TestResult = Result<(), &'static str>;

    fn tile() -> TilePos {
        TilePos {
            x: 300,
            y: 301,
            floor: -7,
        }
    }

    fn item(id: u8) -> ViewItem {
        ViewItem {
            appearance_id: 0,
            key: ItemKey::Instance([id; 16]),
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        }
    }

    fn items(ids: &[u8]) -> Vec<ViewItem> {
        ids.iter().copied().map(item).collect()
    }

    #[test]
    fn browse_cache_second_viewer_reuses_live_order_and_updates_current_values() -> TestResult {
        let cache = BrowseFields::default();
        let (first, lease_a) = cache
            .observe([1; 32], 0, tile(), items(&[3, 2, 1]))
            .ok_or("first")?;
        assert_eq!(first, items(&[3, 2, 1]));
        let mut changed = items(&[4, 5, 3, 1]);
        changed[2].count = NonZeroU32::new(7).ok_or("count")?;
        let (second, lease_b) = cache
            .observe([1; 32], 0, tile(), changed.clone())
            .ok_or("second")?;
        let mut expected = items(&[3, 1, 4, 5]);
        expected[0].count = NonZeroU32::new(7).ok_or("count")?;
        assert_eq!(second, expected);
        assert_eq!(lease_a, lease_b);
        let (refreshed, lease_c) = cache
            .observe([1; 32], 0, tile(), changed)
            .ok_or("refresh")?;
        assert_eq!(refreshed, second);
        assert_eq!(lease_a, lease_c);
        Ok(())
    }

    #[test]
    fn browse_cache_last_close_recreates_current_tile_order() -> TestResult {
        let cache = BrowseFields::default();
        let (_, lease_a) = cache
            .observe([1; 32], 0, tile(), items(&[2, 1]))
            .ok_or("first")?;
        let lease_b = lease_a.clone();
        let expired = Arc::downgrade(&lease_a.0);
        drop(lease_a);
        let (while_open, live) = cache
            .observe([1; 32], 0, tile(), items(&[3, 2, 1]))
            .ok_or("live")?;
        assert_eq!(while_open, items(&[2, 1, 3]));
        assert_eq!(lease_b, live);
        drop(lease_b);
        drop(live);
        assert!(expired.upgrade().is_none());
        let (reopened, _) = cache
            .observe([1; 32], 0, tile(), items(&[3, 2, 1]))
            .ok_or("reopen")?;
        assert_eq!(reopened, items(&[3, 2, 1]));
        Ok(())
    }

    #[test]
    fn browse_cache_isolates_bundle_epoch_and_tile_while_views_remain_open() -> TestResult {
        let cache = BrowseFields::default();
        let (_, original) = cache
            .observe([1; 32], 0, tile(), items(&[2, 1]))
            .ok_or("original")?;
        let alternatives = [
            ([2; 32], 0, tile()),
            ([1; 32], 1, tile()),
            ([1; 32], 0, TilePos { x: 301, ..tile() }),
            (
                [1; 32],
                0,
                TilePos {
                    floor: -6,
                    ..tile()
                },
            ),
        ];
        let mut leases = Vec::new();
        for (digest, epoch, tile) in alternatives {
            let (separate, lease) = cache
                .observe(digest, epoch, tile, items(&[3, 2, 1]))
                .ok_or("separate")?;
            assert_eq!(separate, items(&[3, 2, 1]));
            assert_ne!(original, lease);
            leases.push(lease);
        }
        let (updated, lease) = cache
            .observe([1; 32], 0, tile(), items(&[3, 2, 1]))
            .ok_or("updated")?;
        assert_eq!(updated, items(&[2, 1, 3]));
        assert_eq!(original, lease);
        assert_eq!(leases.len(), alternatives.len());
        Ok(())
    }

    #[test]
    fn browse_cache_rejects_duplicate_keys_without_changing_the_live_order() -> TestResult {
        let cache = BrowseFields::default();
        let (_, original) = cache
            .observe([1; 32], 0, tile(), items(&[2, 1]))
            .ok_or("original")?;
        assert!(cache.observe([1; 32], 0, tile(), items(&[1, 1])).is_none());
        let (updated, lease) = cache
            .observe([1; 32], 0, tile(), items(&[3, 2, 1]))
            .ok_or("updated")?;
        assert_eq!(updated, items(&[2, 1, 3]));
        assert_eq!(original, lease);
        Ok(())
    }

    #[test]
    fn browse_cache_pickup_and_redrop_appends_without_an_intermediate_observation() -> TestResult {
        let cache = BrowseFields::default();
        let (_, original) = cache
            .observe([1; 32], 0, tile(), items(&[2, 1]))
            .ok_or("original")?;
        let other = TilePos { x: 302, ..tile() };
        let (_, other_lease) = cache
            .observe([1; 32], 0, other, items(&[4, 3]))
            .ok_or("other")?;
        let destination = WorldTilePosition {
            x: i32::from(tile().x),
            y: i32::from(tile().y),
            floor: i16::from(tile().floor),
        };
        cache.committed_move(item(2).key, None);
        cache.committed_move(item(2).key, Some(destination));
        let (redropped, lease) = cache
            .observe([1; 32], 0, tile(), items(&[2, 1]))
            .ok_or("redropped")?;
        assert_eq!(redropped, items(&[1, 2]));
        assert_eq!(original, lease);
        let (unchanged, lease) = cache
            .observe([1; 32], 0, other, items(&[4, 3]))
            .ok_or("unchanged")?;
        assert_eq!(unchanged, items(&[4, 3]));
        assert_eq!(other_lease, lease);
        Ok(())
    }
}
