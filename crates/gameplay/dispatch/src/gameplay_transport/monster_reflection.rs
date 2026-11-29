use super::actor_spell::{ChannelSpellStates, native_public_death_cause};
use crate::durability::character_death::PublicDeathCause;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::player_lethal::PlayerHitKind;

pub(super) fn percent(definition: &[u8], element: &str) -> u32 {
    match (definition, element) {
        // TibiaWiki BR, Menacing Carnivor; Crystal menacing_carnivor.lua:117-119.
        (b"oteryn:creature.menacing_carnivor", "physical") => 100,
        _ => 0,
    }
}

pub(super) fn damage(post_block: u64, percent: u32, caster_max_health: u32) -> Option<u32> {
    // Crystal game.cpp:7283-7318,7345-7373 caps each post-block component
    // at 1% of the attacker's maximum HP, rounded up.
    let cap = u64::from(caster_max_health.div_ceil(100));
    let reflected = post_block.checked_mul(u64::from(percent))? / 100;
    u32::try_from(reflected.min(cap)).ok()
}

pub(super) struct SwingReflection {
    reflector: ExactActorRef,
    cause: Option<PublicDeathCause>,
    parts: [(u32, PlayerHitKind); 2],
}

impl SwingReflection {
    pub(super) fn prepare(
        runtime: &ChannelRuntimeV1,
        reflector: ExactActorRef,
        parts: [(i64, &str); 2],
        caster_max_health: u32,
    ) -> Option<Self> {
        let definition = runtime.current_live_creature_identity(reflector).ok()?;
        let parts = parts.map(|(post_block, element)| {
            let amount = u64::try_from(post_block)
                .ok()
                .and_then(|post_block| {
                    damage(post_block, percent(definition, element), caster_max_health)
                })
                .unwrap_or_default();
            (amount, PlayerHitKind::from_element(Some(element)))
        });
        parts.iter().any(|(amount, _)| *amount > 0).then(|| Self {
            reflector,
            cause: native_public_death_cause(runtime, reflector),
            parts,
        })
    }

    pub(super) fn apply(
        self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (attacker, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
    ) {
        let source = super::analyser::source(runtime, self.reflector);
        for (amount, kind) in self.parts.into_iter().filter(|(amount, _)| *amount > 0) {
            let _ = states.apply_creature_damage_kind_from(
                runtime, attacker, session, amount, kind, now, source, self.cause,
            );
        }
    }
}
