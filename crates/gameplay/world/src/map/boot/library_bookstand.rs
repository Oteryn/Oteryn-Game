//! Crystal 201189f8 data/items/appearances.dat and the admitted Tibia 15.30
//! appearance asset agree: the two fixed bookstand pieces have no unpass or
//! unsight flags. Crystal items.xml:53184-53186,55137-55139 adds no override.
//! They overhang Ghulosh's first staging pad in both the donor and the shipped B3.
//! The Marapur workroom's i19957 border is likewise a fixed clip decoration with neither flag.
type Key = &'static str;
oteryn_gameplay_world_change::content_constants! {
    "../../../../../../content/movement/library-bookstand.json",
    scenery: [Key; 3],
    floors: [Key; 10],
}

pub(super) fn is_passable_scenery(key: &str, revision: &str) -> bool {
    revision == "definition-r1" && FACTS.scenery.contains(&key)
}

// The pinned Tibia 15.30 appearances asset marks these Library floors as
// ground (bank) with no unsight flag. They are top-level Items on the shipped
// Ghulosh floor, so their unknown native flags otherwise block every beam.
pub(super) fn is_projectile_clear_floor(key: &str, revision: &str) -> bool {
    revision == "definition-r1" && FACTS.floors.contains(&key)
}
