//! Core part of `gameplay_transport::actor_spell::soul_war_torment`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_gameplay_encounters::bosses::soul_war_torment::Pulse;

impl ChannelSpellStates {
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub fn apply_soul_war_torment_pulse(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<Pulse> {
        let prepared = super::super::soul_war_callbacks::torment::PreparedPulse::capture(
            runtime,
            native,
            source,
            now.get(),
        )?;
        self.apply_retained_soul_war_torment_pulse(runtime, native, &prepared, target, session, now)
    }

    pub fn apply_retained_soul_war_torment_pulse(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        prepared: &super::super::soul_war_callbacks::torment::PreparedPulse,
        target: ExactActorRef,
        session: GameSessionId,
        execution_now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<Pulse> {
        use oteryn_gameplay_encounters::bosses::soul_war_torment::{IconChange, PlayerCounter};
        if execution_now.get() < prepared.now()
            || !prepared.current_target(runtime, native, target, session)
        {
            return None;
        }
        let source = prepared.source();
        // The original source occurrence deduplicates this pulse independently
        // of the current physical HP/condition clock, including a later retry.
        let occurrence = (source.placement_identity(), prepared.now());
        let state = self.get(runtime, target, session)?;
        let mut counter = PlayerCounter::from_current(state.soul_war_torment_count())?;
        let pulse = counter.pulse(prepared.maximum(), prepared.boss_present());
        let visible = match pulse.icon {
            IconChange::Keep => state.soul_war_torment_icon_count().is_some(),
            IconChange::Set(_) => true,
            IconChange::Remove => false,
        };
        if self.is_dead(target) {
            if self.has_pending_spell_commit(target, session)
                || runtime.assert_actor_spell_unreserved(target).is_err()
            {
                return None;
            }
            let next = state.stage_soul_war_torment_counter_on_dead_player(
                counter.value(),
                visible,
                occurrence,
            )?;
            return self.commit(runtime, target, session, next).then_some(pulse);
        }
        self.apply_player_damage_stage(
            runtime,
            target,
            session,
            crate::player_lethal::PlayerHitKind::Death,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            // The pinned Torment player:addHealth call has a nil caster; source registration is not a killer.
            None,
            |state| {
                state.stage_soul_war_torment_pulse(
                    counter.value(),
                    visible,
                    occurrence,
                    pulse.damage,
                    execution_now.get(),
                )
            },
        )?;
        Some(pulse)
    }
}
