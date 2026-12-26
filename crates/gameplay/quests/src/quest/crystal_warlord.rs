//! Crystal Warlord's three voucher entitlements. The account owns the grants; durability shows
//! each as a track with the value 0 or 1, which a projected journal entry reads.

use super::rule_bindings::WORLD;

pub const GRANTS: [&str; 3] = [
    WORLD.grant_base,
    WORLD.grant_addon_one,
    WORLD.grant_addon_two,
];
pub const TRACKS: [&str; 3] = [WORLD.warlord_base, WORLD.warlord_cape, WORLD.warlord_shield];
