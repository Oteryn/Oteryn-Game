//! The native point for a possession-gated visit remains dormant between visits.
oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/creatures/visit-spawn.json"),
    entry: Key,
    creature: Key,
    required_item: Key,
    remains: Key,
    taunt: Key,
);
pub const ENTRY: &str = PROFILE.entry;
pub const CREATURE: &str = PROFILE.creature;
pub const REQUIRED_ITEM: &str = PROFILE.required_item;
pub const REMAINS: &str = PROFILE.remains;
pub const TAUNT: &str = PROFILE.taunt;
