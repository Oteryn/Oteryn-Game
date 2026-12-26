//! The embedded JSON tables equal the generated Rust tables item by item.

#[path = "map/floor_catalogue.rs"]
mod floor_generated;
#[path = "map/floor_catalogue_loader.rs"]
mod floor_json;
#[path = "map/spell_tiles/immovable_catalogue.rs"]
mod immovable_generated;
#[path = "map/spell_tiles/immovable_catalogue_loader.rs"]
mod immovable_json;

#[test]
fn the_embedded_floor_tables_equal_the_generated_tables() {
    assert_eq!(floor_json::OBJECT, floor_generated::OBJECT);
    assert_eq!(floor_json::TERRAIN, floor_generated::TERRAIN);
    assert_eq!(floor_json::ITEM, floor_generated::ITEM);
    assert_eq!(
        floor_json::WALKABLE_TRAVERSAL_FIXTURES,
        floor_generated::WALKABLE_TRAVERSAL_FIXTURES
    );
}

#[test]
fn the_embedded_immovable_flags_equal_the_generated_flags() {
    assert!(immovable_json::FLAGS == immovable_generated::FLAGS.as_bytes());
}
