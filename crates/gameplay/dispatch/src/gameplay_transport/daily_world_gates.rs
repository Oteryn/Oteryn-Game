//! W05b source step events, bound to selected compiler-admitted daily layers.
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::daily_world_gates::fury_admitted;

// Crystal 201189f fury_gates.lua:5–15; values are legacy z, as in movement's sealed proof.

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "daily_world_gates/tests.rs"]
mod tests;
