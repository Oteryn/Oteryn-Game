//! EQMOD2: source monster hits reflect before HP and mana shield, never recursively.
#[cfg(test)]
#[allow(unused_imports)]
use super::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::owner_timer::SemanticTimeMicros;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
