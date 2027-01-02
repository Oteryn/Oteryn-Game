//! Browse-field rules from Crystal `201189f`, independent of custody and session authority.

use oteryn_protocol_oteryn::browse_field::BROWSE_FIELD_CAPACITY;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

/// Facts read from the current item definition and its actual tile placement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemFacts {
    pub unique: bool,
    pub movable: bool,
    pub container: bool,
    pub wrappable: bool,
    pub blocks_path: bool,
}

/// Crystal `container.cpp:68-78`: immovable containers and nonblocking wrappable furniture
/// remain visible; a unique placement is never included, even when it is a container.
pub const fn eligible(facts: ItemFacts) -> bool {
    !facts.unique && (facts.container || facts.movable || (facts.wrappable && !facts.blocks_path))
}

/// Tibia Global Browse Field lists the lowest item first. The composed tile
/// already has that order, before any map-view truncation.
pub fn display_order<T>(items: &[T], facts: impl Fn(&T) -> ItemFacts) -> impl Iterator<Item = &T> {
    items.iter().filter(move |item| eligible(facts(item)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Adjacent,
    Walk,
    WrongFloor,
}

/// Crystal `game.cpp:5027-5047`: floor refusal precedes same-floor adjacent reach/walk.
pub const fn reach(actor: WorldTilePosition, target: WorldTilePosition) -> Reach {
    if actor.floor != target.floor {
        Reach::WrongFloor
    } else if actor.x.abs_diff(target.x) <= 1 && actor.y.abs_diff(target.y) <= 1 {
        Reach::Adjacent
    } else {
        Reach::Walk
    }
}

/// Crystal `game.cpp:5074`: adjacent tiles use distinct slots in the upper nine view ids.
pub const fn dummy_view_id(x: u16, y: u16) -> u8 {
    15 - ((x % 3) * 3 + y % 3) as u8
}

/// Crystal `game.cpp:5192`: opening an empty field is allowed, seeking it is not.
pub const fn valid_seek(index: u16, total: u16) -> bool {
    index.is_multiple_of(BROWSE_FIELD_CAPACITY as u16) && index < total
}

/// Keep a viewed page while it exists; move back when removals empty the current page.
/// Crystal `player.cpp:9077-9080` receives the size before `container.cpp:838` erases the item.
/// Here `total` is the authoritative size after the removal, including coalesced changes.
pub const fn refresh_index(index: u16, total: u16) -> u16 {
    let capacity = BROWSE_FIELD_CAPACITY as u16;
    let last = total.saturating_sub(1) / capacity * capacity;
    let current = index / capacity * capacity;
    if current > last { last } else { current }
}
