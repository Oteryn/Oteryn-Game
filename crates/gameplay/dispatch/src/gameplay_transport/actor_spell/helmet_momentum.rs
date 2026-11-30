use super::{
    ChannelRuntimeV1, ChannelSpellStates, DecisionOccurrenceId, ExactActorRef, GameSessionId,
    GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};
use std::collections::BTreeSet;

// IMBUE-FORGE-0 §12 and Crystal player.cpp:10443-10455.
const ROLL_INTERVAL_US: u64 = 2_000_000;
const COOLDOWN_REDUCTION_US: u64 = 2_000_000;

#[derive(Debug, Default)]
pub(super) struct Rolls {
    interval: u64,
    actors: BTreeSet<[u8; 16]>,
}

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn tick_helmet_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
        in_pz: Option<bool>,
        in_fight: bool,
        book: Option<&crate::spell::SpellBook>,
    ) -> Option<()> {
        if in_pz != Some(false)
            || self.is_dead(actor)
            || !self.spell_idle(runtime, actor, session)
            || (!in_fight && !super::super::pvp_live::logout_blocked(self, actor, session, now))
            || runtime
                .player_control_facts(actor, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        runtime.owner_fence().ok()?;
        let state = self.get(runtime, actor, session)?;
        let offence = state.equipped_offence();
        if offence.helmet_tier == 0 {
            return None;
        }
        let wheel_momentum_milli = state
            .wheel_effects_at(now.get())
            .and_then(|wheel| u64::try_from(wheel.gem_value_milli("momentum_chance", "")).ok())
            .unwrap_or_default();

        // Crystal checks the even-second phase of each interval.
        if now.get() % ROLL_INTERVAL_US >= ROLL_INTERVAL_US / 2 {
            return None;
        }
        let interval = now.get() / ROLL_INTERVAL_US;
        let identity = actor.placement_identity();
        let rolls = &mut self.helmet_momentum;
        if interval > rolls.interval {
            rolls.interval = interval;
            rolls.actors.clear();
        }
        if interval < rolls.interval || !rolls.actors.insert(identity) {
            return None;
        }
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let occurrence = DecisionOccurrenceId::from_bytes(identity);
        // Crystal draws from 0 through 10,000 inclusive.
        let roll =
            deterministic_decision_u64(&root, occurrence, "tier_momentum", interval).ok()? % 10_001;
        if !offence.helmet_momentum_succeeds(roll, wheel_momentum_milli) {
            return None;
        }

        let state = self.get(runtime, actor, session)?;
        let mut next = state.clone();
        let cooldowns = &mut next.cooldowns;
        let secondary = cooldowns.groups.iter_mut().filter_map(|(key, deadline)| {
            // Closed S9 group keys corresponding to Crystal's groups above Support.
            let is_secondary = if let Some(book) = book {
                let matches = |group: &crate::content::spell_data::CooldownGroup| group.key == *key;
                book.spells
                    .iter()
                    .any(|spell| spell.groups.get(1).is_some_and(matches))
                    && !book
                        .spells
                        .iter()
                        .any(|spell| spell.groups.first().is_some_and(matches))
            } else {
                matches!(
                    key.as_str(),
                    "special"
                        | "burstsofnature"
                        | "crippling"
                        | "focus"
                        | "greatbeams"
                        | "stance"
                        | "ultimatestrikes"
                        | "virtue"
                )
            };
            is_secondary.then_some(deadline)
        });
        for deadline in cooldowns.spells.values_mut().chain(secondary) {
            if *deadline > now {
                *deadline = SemanticTimeMicros::from_micros(
                    deadline
                        .get()
                        .saturating_sub(COOLDOWN_REDUCTION_US)
                        .max(now.get()),
                );
            }
        }
        if next.cooldowns == state.cooldowns {
            return None;
        }
        next.advance_batch_revision().ok()?;
        self.commit(runtime, actor, session, next).then_some(())
    }
}
