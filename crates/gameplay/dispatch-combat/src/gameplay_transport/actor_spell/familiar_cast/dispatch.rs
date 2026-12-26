//! Source-qualified transport dispatch and retries of the original familiar owner intent.
//! This child uses the existing Channel owners and registered access producer.

use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::actor_spell::familiar_cast::{
    CurrentFamiliarSourceOwner, source_registration,
};
use crate::spell::Execution;
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::{
    FamiliarBenefitUse, FamiliarSourceSettings,
};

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

/// Upstream FamiliarDeath and the familiar's lifetime expiry have no commercial/config
/// benefit reads. This private producer is usable only with the actual Death receipt or a
/// due expiry of the actual timer lane; its explicit N/A mode is refused by casts and other
/// lifecycle kinds. It neither grants nor denies an unknown Premium capability.
pub struct EndCleanupSource {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub digest: [u8; 32],
}

impl source_registration::Registered for EndCleanupSource {}

impl CurrentFamiliarSourceOwner for EndCleanupSource {
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        _: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        if binding.actor != self.actor
            || binding.session != self.session
            || binding.content_digest != self.digest
        {
            return None;
        }
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: binding.character_revision,
            valid_until_micros: u64::MAX,
            value: FamiliarSourceSettings {
                benefit_use: FamiliarBenefitUse::NotApplicableEnd,
                premium: false,
                premium_revision: 0,
                account_at_least_god: false,
                familiar_minutes: 0,
                vip: false,
                vip_reduction_minutes: 0,
                cooldown_rate: 0.0,
            },
        })
    }
}
