use super::*;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_mint::{GroundItemInstance, GroundPlacement};
use crate::foundation::{RuntimeScopeRefV1, WorldId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const fn id(tag: u8) -> [u8; 16] {
    [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}

fn scope() -> Result<RuntimeScopeRefV1, Box<dyn std::error::Error>> {
    Ok(RuntimeScopeRefV1::Instance {
        world_id: WorldId::decode(&id(1))?,
        instance_id: id(2),
    })
}

fn lying(tag: u8, x: i32, ordinal: u64) -> Result<LoopGroundItem, Box<dyn std::error::Error>> {
    Ok(LoopGroundItem {
        native_corpse: false,
        player_corpse: false,
        source_native_ground: false,
        source_plain_corpse: false,
        field_collision: None,
        stack_ordinal: ordinal,
        item: GroundItemInstance {
            item_instance_id: id(tag),
            world_id: WorldId::decode(&id(1))?,
            runtime_scope: scope()?,
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i3031".into(),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            runtime_scope_ownership_generation: 1,
            ground: GroundPlacement {
                spatial_position: ground_cell(x, 0, -7),
                corpse_ref: vec![1],
                map_revision: "map".into(),
                content_revision: "content".into(),
                native_room_placement_context: Vec::new(),
            },
            minted_transaction_id: id(9),
        },
    })
}

fn told(rows: &[LoopGroundItem]) -> Vec<(u8, u64)> {
    rows.iter()
        .map(|row| (row.item.item_instance_id[15], row.stack_ordinal))
        .collect()
}

#[test]
fn unsaved_drops_and_pickups_are_put_on_the_rows_once() -> TestResult {
    let rows = [lying(3, 1, 4)?, lying(4, 1, 7)?];
    let drop = Arc::new(lying(5, 1, 0)?);
    let none = BTreeSet::new();
    assert!(with_unsaved(&rows, &[], &none).is_none());

    let shown = with_unsaved(&rows, std::slice::from_ref(&drop), &none).ok_or("the drop")?;
    assert_eq!(told(&shown), [(3, 4), (4, 7), (5, 8)], "on top");
    // The rows have it too, before or after its save.
    assert!(with_unsaved(&shown, std::slice::from_ref(&drop), &none).is_none());

    let lifted = BTreeSet::from([id(4), id(5)]);
    let shown = with_unsaved(&shown, &[drop], &lifted).ok_or("the pickup")?;
    assert_eq!(told(&shown), [(3, 4)]);
    assert!(with_unsaved(&shown, &[], &lifted).is_none());
    Ok(())
}

#[test]
fn an_item_that_was_dropped_elsewhere_lies_there_alone() -> TestResult {
    let rows = [lying(3, 1, 4)?, lying(4, 1, 7)?];
    let moved = Arc::new(lying(3, 2, 0)?);
    let shown = with_unsaved(&rows, &[Arc::clone(&moved)], &BTreeSet::new()).ok_or("the move")?;
    assert_eq!(told(&shown), [(4, 7), (3, 8)]);
    assert_eq!(shown[1].item.ground, moved.item.ground);
    Ok(())
}

#[test]
fn the_last_change_of_an_item_since_the_read_began_counts() -> TestResult {
    let drop = Arc::new(lying(3, 1, 0)?);
    let mut since = Unsaved::default();
    since.note(&[Arc::clone(&drop)], &BTreeSet::new());
    since.note(&[], &BTreeSet::from([id(3)]));
    assert!(since.drops.is_empty() && since.lifted.contains(&id(3)));
    since.note(&[drop], &BTreeSet::new());
    assert!(since.lifted.is_empty() && since.drops.contains_key(&id(3)));
    Ok(())
}

#[test]
fn a_read_replaces_only_what_began_before_it() -> TestResult {
    let index = ItemDefinitionIndex::decode(
        br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"]]}"#,
    )?;
    let (bytes, pins) = crate::map::boot::tests::bundle();
    let base = Arc::new(crate::map::load(&bytes, &pins)?);
    let scope = scope()?;
    let read = || {
        let pin = ([7; 32], [8; 32], 2);
        let native = None;
        Arc::new(LoopGroundOverlay::build_with_native(
            base.clone(),
            scope,
            &index,
            pin,
            Vec::new(),
            native,
        ))
    };
    let shows = |cache: &LoopGroundCache, ground: &Arc<LoopGroundOverlay>| {
        cache
            .last_read()
            .is_some_and(|last| Arc::ptr_eq(&last, ground))
    };
    let cache = LoopGroundCache::default();
    let began = cache.epoch().ok_or("epoch")?;
    cache.invalidate();
    // Something changed meanwhile: polls may show it, but it is not the picture of now.
    let (early, late) = (read(), read());
    cache.keep_refreshed(began, true, &early);
    assert!(shows(&cache, &early) && cache.cached().1.is_none());

    let epoch = cache.epoch().ok_or("epoch")?;
    cache.keep_refreshed(epoch, false, &late);
    assert!(shows(&cache, &late), "an origin is not settled");
    assert!(cache.cached().1.is_none(), "no command may use it");
    cache.keep_refreshed(began, true, &early);
    assert!(shows(&cache, &late), "an older read came later");
    cache.keep_refreshed(epoch, true, &early);
    assert!(cache.cached().1.is_some());

    // A magic wall cast after the read closes the way of a throw, not a tile beside the player.
    assert!(cache.throw_picture(false).is_some());
    cache.invalidate();
    assert!(cache.throw_picture(false).is_none());
    assert!(cache.throw_picture(true).is_some());
    Ok(())
}

#[test]
fn live_polls_read_for_themselves_when_the_background_ends() {
    let cache = LoopGroundCache::default();
    assert!(!cache.is_kept());
    let kept = cache.keep();
    assert!(cache.is_kept());
    drop(kept);
    assert!(!cache.is_kept());
}

/// The ground, and whatever the map puts on it.
struct GroundFirst;

impl MapFacts for GroundFirst {
    fn base_entry(&self, _pos: TilePos, ordinal: u8, _id: u32) -> Option<EntryFacts> {
        use oteryn_world_bundle::bundle::TerrainKind;
        Some(EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: Some(if ordinal == 0 {
                TerrainKind::Ground
            } else {
                TerrainKind::Common
            }),
            appearance_id: 1,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        })
    }
    fn added_entry(&self, _item: &AddedItem) -> Option<EntryFacts> {
        None
    }
    fn house_tile(&self, _pos: TilePos) -> bool {
        false
    }
    fn base_text(&self, _placement_key: u64) -> Option<&str> {
        None
    }
    fn object_revision(&self, _placement_key: u64) -> u64 {
        0
    }
}

/// Crystal `Player:onMoveItem`: `tile:getItemCount() > 20`, the ground not counted.
#[test]
fn the_twenty_second_item_does_not_go_on_a_tile() -> TestResult {
    let index = ItemDefinitionIndex::decode(
        br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"]]}"#,
    )?;
    let (bytes, pins) = crate::map::boot::tests::bundle();
    let base = Arc::new(crate::map::load(&bytes, &pins)?);
    let at = WorldTilePosition {
        x: 1,
        y: 0,
        floor: -7,
    };
    let holding = |items: usize| -> Result<LoopGroundOverlay, Box<dyn std::error::Error>> {
        let mut rows = Vec::new();
        for n in 0..items {
            let tag = u8::try_from(n)? + 10;
            let mut row = lying(tag, 1, u64::from(tag))?;
            row.item.ground.map_revision = map_revision(&base);
            rows.push(row);
        }
        Ok(LoopGroundOverlay::build_with_native(
            base.clone(),
            scope()?,
            &index,
            ([7; 32], [8; 32], 1),
            rows,
            None,
        ))
    };
    let count = |ground: &LoopGroundOverlay| {
        items_on_tile(ground.overlay(), &ground.facts(&GroundFirst), at).ok_or("tile")
    };
    let full = |ground: &LoopGroundOverlay| {
        tile_is_full(ground.overlay(), &ground.facts(&GroundFirst), at)
    };
    let of_the_map = count(&holding(0)?)?;
    let twenty = holding(20 - of_the_map)?;
    assert_eq!(count(&twenty)?, 20);
    assert!(!full(&twenty), "the 21st item goes on it");
    let more = holding(21 - of_the_map)?;
    assert_eq!(count(&more)?, 21);
    assert!(full(&more));
    Ok(())
}
