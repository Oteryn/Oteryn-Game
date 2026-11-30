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
    pub(super) fn tick_helmet_momentum(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        in_pz: Option<bool>,
        pve_in_fight: bool,
    ) -> Option<()> {
        if in_pz != Some(false)
            || self.is_dead(actor)
            || self.has_pending_spell_commit(actor, session)
            || (!pve_in_fight && !super::super::pvp_live::logout_blocked(self, actor, session, now))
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
        let roll =
            deterministic_decision_u64(&root, occurrence, "tier_momentum", interval).ok()? % 10_000;
        if !offence.helmet_momentum_succeeds(roll, wheel_momentum_milli) {
            return None;
        }

        let index = self.index(actor, session)?;
        let cooldowns = &mut self.actors[index].2.cooldowns;
        let before = cooldowns.clone();
        let secondary = cooldowns.groups.iter_mut().filter_map(|(key, deadline)| {
            // Closed S9 group keys corresponding to Crystal's groups above Support.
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
            .then_some(deadline)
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
        self.record_cooldown_changes(
            runtime,
            actor,
            session,
            &before,
            &self.actors[index].2.cooldowns,
            None,
        );
        Some(())
    }
}
