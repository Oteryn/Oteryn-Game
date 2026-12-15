//! wld-005: species damage reflection back onto the attacking player.
use super::actor_spell::{ChannelSpellStates, public_death_cause_for_creature};
use crate::content::ReferenceResistanceKind;
use crate::durability::character_death::PublicDeathCause;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::player_lethal::PlayerHitKind;
use crate::spell::actor_conditions::stage_reflected_player_hit;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_items::equipment_effects::apply_protection;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;

fn species_percent(definition: &[u8], element: PlayerHitKind) -> u32 {
    include!(concat!(env!("OUT_DIR"), "/monster_reflection_lookup.rs"))
}

pub(super) fn percent(definition: &[u8], element: &str) -> u32 {
    species_percent(definition, PlayerHitKind::from_element(Some(element)))
}

pub(super) fn element(kind: PlayerHitKind) -> Option<(&'static str, ReferenceResistanceKind)> {
    use ReferenceResistanceKind as R;
    Some(match kind {
        PlayerHitKind::Physical => ("physical", R::Physical),
        PlayerHitKind::Fire => ("fire", R::Fire),
        PlayerHitKind::Earth => ("earth", R::Earth),
        PlayerHitKind::Energy => ("energy", R::Energy),
        PlayerHitKind::Ice => ("ice", R::Ice),
        PlayerHitKind::Holy => ("holy", R::Holy),
        PlayerHitKind::Death => ("death", R::Death),
        PlayerHitKind::LifeDrain => ("life_drain", R::LifeDrain),
        PlayerHitKind::ManaDrain => ("mana_drain", R::ManaDrain),
        PlayerHitKind::Drowning => ("drowning", R::Drown),
        _ => return None,
    })
}

pub(super) fn damage(post_block: u64, percent: u32, caster_max_health: u32) -> Option<u32> {
    // Crystal game.cpp:7283-7318,7345-7373 caps each post-block component
    // at 1% of the attacker's maximum HP, rounded up.
    let cap = u64::from(caster_max_health.div_ceil(100));
    let reflected = post_block.checked_mul(u64::from(percent))? / 100;
    u32::try_from(reflected.min(cap)).ok()
}

pub(super) fn defense_prey(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (attacker, session): (ExactActorRef, GameSessionId),
    race: &str,
    now: u64,
) -> u8 {
    states.prey_percent(runtime, attacker, session, race, 2, now)
}

pub(super) fn stage_hit(
    runtime: &ChannelRuntimeV1,
    attacker: ExactActorRef,
    state: &PlayerSpellState,
    parts: [(u32, PlayerHitKind); 2],
    now: u64,
    defense_prey: u8,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    // Crystal combat.cpp:906-938 applies Defense Prey after blocking the return
    // hit and before combatChangeHealth settles HP and mana shield.
    let shielding = state
        .wheel_battle_instinct(runtime, attacker, now)
        .ok_or(SpellCastDisposition::Rejected)?
        .shielding;
    let mut post_block = [0; 2];
    for ((amount, kind), post_block) in parts.into_iter().zip(&mut post_block) {
        if amount == 0 {
            continue;
        }
        let blocked = state
            .after_reflection_block(amount, kind, shielding, now, |amount| {
                match element(kind)
                    .and_then(|(_, resistance)| state.equipped_element_protection(resistance))
                {
                    Some(protection) => {
                        u32::try_from(apply_protection(i64::from(amount), protection)?).ok()
                    }
                    None => Some(amount),
                }
            })
            .ok_or(SpellCastDisposition::Rejected)?;
        let reduction = (u64::from(blocked) * u64::from(defense_prey.min(100)) / 100) as u32;
        *post_block = blocked - reduction;
    }
    stage_reflected_player_hit(state, post_block[0], post_block[1], now)
}

pub(super) struct SwingReflection {
    reflector: ExactActorRef,
    cause: Option<PublicDeathCause>,
    parts: [(u32, PlayerHitKind); 2],
}

impl SwingReflection {
    /// A final periodic hit can kill the reflector before recoil settles.
    pub(super) fn prepare(
        runtime: &ChannelRuntimeV1,
        reflector: ExactActorRef,
        parts: [(i64, &str); 2],
        caster_max_health: u32,
    ) -> Option<Self> {
        let snapshot = runtime.companion_snapshot_including_dead(reflector).ok()?;
        let definition = snapshot.state.policy.definition_key.as_bytes();
        let parts = parts.map(|(post_block, element)| {
            let amount = u64::try_from(post_block)
                .ok()
                .and_then(|post_block| {
                    let encounter = runtime.soul_war_reflection(reflector, element).ok()?;
                    damage(
                        post_block,
                        percent(definition, element).checked_add(encounter)?,
                        caster_max_health,
                    )
                })
                .unwrap_or_default();
            (amount, PlayerHitKind::from_element(Some(element)))
        });
        parts.iter().any(|(amount, _)| *amount > 0).then(|| Self {
            reflector,
            cause: public_death_cause_for_creature(runtime, &snapshot),
            parts,
        })
    }

    /// Crystal game.cpp:7398 swaps target and attacker: the reflected hit goes
    /// through the attacker's ordinary incoming-damage owner (block, protection).
    pub(super) fn apply(
        self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (attacker, session): (ExactActorRef, GameSessionId),
        race: &str,
        now: SemanticTimeMicros,
    ) {
        let source = super::analyser::source(runtime, self.reflector);
        let prey = defense_prey(runtime, states, (attacker, session), race, now.get());
        let mut parts = self.parts;
        for (amount, _) in &mut parts {
            if *amount == 0 {
                continue;
            }
            let Ok(adjusted) = runtime.tibiadrome_incoming_damage(attacker, *amount, now.get())
            else {
                return;
            };
            *amount = adjusted;
        }
        if parts.iter().all(|(amount, _)| *amount == 0) {
            return;
        }
        let _ = states.apply_player_damage_components(
            runtime,
            attacker,
            session,
            parts.map(|(_, kind)| kind),
            source,
            self.cause,
            |state| stage_hit(runtime, attacker, state, parts, now.get(), prey).ok(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{damage, percent};

    #[test]
    fn native_profiles_select_only_the_authored_return_element() {
        assert_eq!(percent(b"oteryn:creature.burster_spectre", "ice"), 133);
        assert_eq!(percent(b"oteryn:creature.burster_spectre", "physical"), 0);
        assert_eq!(
            percent(b"oteryn:creature.crazed_summer_vanguard", "fire"),
            70
        );
    }

    #[test]
    fn menacing_carnivor_reflects_physical_only() {
        let carnivor = b"oteryn:creature.menacing_carnivor";
        assert_eq!(percent(carnivor, "physical"), 100);
        assert_eq!(percent(carnivor, "fire"), 0);
        assert_eq!(percent(b"oteryn:creature.rat", "physical"), 0);
    }

    #[test]
    fn reflected_damage_is_capped_at_one_percent_of_max_health_rounded_up() {
        assert_eq!(damage(50, 100, 10_000), Some(50));
        assert_eq!(damage(500, 100, 10_000), Some(100));
        assert_eq!(damage(500, 100, 1_001), Some(11));
        assert_eq!(damage(0, 100, 1_000), Some(0));
    }
}
