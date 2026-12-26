//! Source-qualified transport dispatch and retries of the original familiar owner intent.
//! This child uses the existing Channel owners and registered access producer.

use crate::foundation::ExactActorRef;
use crate::spell::Execution;

pub fn familiar_spell(spell: &crate::spell::SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile)
        if profile.spell()["execution"]["native_behavior"]["key"] == "familiar_summon")
}

pub fn matches_replayed_familiar_profile(
    binding: &[u8],
    profile: &crate::spell::native::CompiledNativeSpell,
) -> bool {
    let Ok(mut saved) = serde_json::from_slice::<serde_json::Value>(binding) else {
        return false;
    };
    let Some(object) = saved.as_object_mut() else {
        return false;
    };
    if object
        .get("source_companion_touches")
        .is_some_and(|v| !v.is_string())
    {
        return false;
    }
    object.remove("source_companion_touches");
    &saved == profile.spell()
}

/// #2199 Codex P1 4303261095: the live familiars the owner's death ends, each at its own
/// lifecycle epoch. An ordinary summon writes no familiar row (FAMILIARS0 F-I1).
pub fn owner_death_familiar_ends(
    owned: &[crate::foundation::CompanionSnapshot],
) -> Vec<(ExactActorRef, u64)> {
    owned
        .iter()
        .filter(|c| c.state.policy.is_familiar && c.health > 0)
        .map(|c| (c.actor, c.state.lifecycle_epoch))
        .collect()
}

/// Backoff between failed returns of one stored familiar, so an unavailable owner or store is
/// not re-read on every 1000 ms cadence tick.
pub const FAMILIAR_RETURN_RETRY_MICROS: u64 = 10_000_000;
