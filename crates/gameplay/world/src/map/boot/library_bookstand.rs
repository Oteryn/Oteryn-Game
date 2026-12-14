//! Crystal 201189f8 data/items/appearances.dat and the admitted Tibia 15.30
//! appearance asset agree: the two fixed bookstand pieces have no unpass or
//! unsight flags. Crystal items.xml:53184-53186,55137-55139 adds no override.
//! They overhang Ghulosh's first staging pad in both the donor and the shipped B3.
//! The Marapur workroom's i19957 border is likewise a fixed clip decoration with neither flag.
pub(super) fn is_passable_scenery(key: &str, revision: &str) -> bool {
    revision == "definition-r1"
        && matches!(
            key,
            "oteryn:item.tibia.i19957" | "oteryn:item.tibia.i28144" | "oteryn:item.tibia.i28891"
        )
}

// The pinned Tibia 15.30 appearances asset marks these Library floors as
// ground (bank) with no unsight flag. They are top-level Items on the shipped
// Ghulosh floor, so their unknown native flags otherwise block every beam.
pub(super) fn is_projectile_clear_floor(key: &str, revision: &str) -> bool {
    revision == "definition-r1"
        && matches!(
            key,
            "oteryn:item.tibia.i11422"
                | "oteryn:item.tibia.i11423"
                | "oteryn:item.tibia.i11424"
                | "oteryn:item.tibia.i11425"
                | "oteryn:item.tibia.i28284"
                | "oteryn:item.tibia.i28285"
                | "oteryn:item.tibia.i28286"
                | "oteryn:item.tibia.i28287"
                | "oteryn:item.tibia.i28288"
                | "oteryn:item.tibia.i28289"
        )
}
