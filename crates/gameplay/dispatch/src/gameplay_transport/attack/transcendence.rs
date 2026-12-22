use super::{ChannelAttackStates, ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::content::native_gameplay::NativeGameplayState;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::spell::{
    Execution,
    actor_conditions::{avatar_active, stage_forge_avatar},
    cast::PlayerSpellState,
    combat_batch::AvatarState,
};
use oteryn_gameplay_domain::domain::uniform_draw::uniform_draw;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};

const INTERVAL_US: u64 = 2_000_000;
const DURATION_MS: u64 = 7_000;

fn stage_three_avatar(
    content: &NativeGameplayState,
    state: &PlayerSpellState,
    now_ms: u64,
) -> Option<AvatarState> {
    let vocation = state.character_facts().vocation;
    let parameters = content.catalog().entries.iter().find_map(|entry| {
        let spell = entry.definition.as_ref().ok()?;
        let Execution::NativeProfile(profile) = &spell.execution else {
            return None;
        };
        let behavior = &profile.spell()["execution"]["native_behavior"];
        (spell.vocations.contains(&vocation) && behavior["key"] == "avatar_state")
            .then(|| &behavior["parameters"])
    })?;
    let number = |value: &serde_json::Value| u32::try_from(value.as_u64()?).ok();
    Some(AvatarState {
        expires_ms: now_ms.checked_add(DURATION_MS)?,
        outfit_look_type: number(&parameters["outfit_look_type"])?,
        incoming_reduction_percent: number(&parameters["incoming_damage_reduction_percent"]["3"])?,
        critical_chance_percent: number(&parameters["critical_chance_percent"])?,
        critical_extra_percentage_points: number(
            &parameters["critical_extra_damage_percentage_points"]["3"],
        )?,
    })
}

impl ChannelAttackStates {
    pub(in crate::gameplay_transport) fn prepare_transcendence(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        content: &NativeGameplayState,
        (actor, session): (ExactActorRef, GameSessionId),
        now: SemanticTimeMicros,
    ) -> Option<(u64, PlayerSpellState)> {
        if states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
            || runtime
                .player_control_facts(actor, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        let state = states.get(runtime, actor, session)?;
        let gear = state.equipped_offence();
        let bonus = oteryn_gameplay_foundation::scheduled_events::current_rates()
            .overload_profile
            .map_or(0, |event| event.transcendence_permyriad());
        if (gear.legs_tier == 0 && bonus == 0) || avatar_active(state, now.get()) {
            return None;
        }
        let entry = self.entry(runtime, actor, session)?;
        let last_action = entry.last_offensive_action?;
        let since_action = now.get().checked_sub(last_action.get())?;
        if since_action >= INTERVAL_US
            || entry
                .transcendence_tick_us
                .is_some_and(|last| now.get().saturating_sub(last) < INTERVAL_US)
        {
            return None;
        }
        let tick = now.get() / INTERVAL_US;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let entropy = deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(actor.placement_identity()),
            "forge.transcendence",
            tick,
        )
        .ok()?;
        if !gear.transcendence_with_bonus(uniform_draw(entropy, 0, 10_000) as u64, bonus) {
            entry.transcendence_tick_us = Some(now.get());
            return None;
        }
        let avatar = stage_three_avatar(content, state, now.get() / 1_000)?;
        // Observers see the outfit only through its qualified appearance selection.
        let selection = content
            .spell_appearances()
            .and_then(|registry| registry.for_look_type(avatar.outfit_look_type))
            .map(|member| member.selection());
        let next = stage_forge_avatar(state, &avatar, selection, now.get()).ok()?;
        Some((now.get(), next))
    }

    pub(in crate::gameplay_transport) fn commit_transcendence(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (actor, session): (ExactActorRef, GameSessionId),
        (trial_at, next): (u64, PlayerSpellState),
    ) {
        if let Some(entry) = self.entry(runtime, actor, session)
            && states.commit(runtime, actor, session, next)
        {
            entry.transcendence_tick_us = Some(trial_at);
        }
    }
}
