//! Crystal Warlord's three voucher entitlements. The account owns the grants; durability shows
//! each as a track with the value 0 or 1, which a projected journal entry reads.

pub const GRANTS: [&str; 3] = [
    "oteryn:item-grant.outfit.512-513.base",
    "oteryn:item-grant.outfit.512-513.addon1",
    "oteryn:item-grant.outfit.512-513.addon2",
];
pub const TRACKS: [&str; 3] = [
    "oteryn:quest-progress/crystal-warlord/base",
    "oteryn:quest-progress/crystal-warlord/cape-and-mask",
    "oteryn:quest-progress/crystal-warlord/shield-and-club",
];
