use super::*;
use oteryn_world_bundle::sector::{Attrs, Item, Tile};
use oteryn_world_bundle::writer::Sector;

#[test]
fn unique_placement_keeps_spell_geometry_but_loose_pickup_stays_unknown() {
    let item = |palette, unique| Item {
        palette,
        depth: 0,
        attrs: Attrs {
            unique,
            ..Attrs::default()
        },
    };
    let tile = |x, unique| Tile {
        x,
        y: 0,
        flags: 0,
        house: 0,
        zones: Vec::new(),
        items: if x == 1 {
            vec![item(0, None)]
        } else {
            vec![item(0, None), item(5, unique), item(2, None)]
        },
    };
    let world = world_from_bundle(bundle(Some(vec![Sector {
        floor: -7,
        sx: 0,
        sy: 0,
        tiles: vec![tile(1, None), tile(2, Some(6062)), tile(3, None)],
    }])));
    let (_, cells) = cells(&world);
    let lookup = |x| cells.spell_tiles().lookup(cells.scope(), at(x));
    let bound = lookup(2).expect("bound pickup");
    assert_eq!(bound.top_source_ids(), &[3031, 1100]);
    assert!(bound.flags().block_projectile);
    assert_eq!(lookup(3), Err(SpellTileLookupError::Unknown));
}
