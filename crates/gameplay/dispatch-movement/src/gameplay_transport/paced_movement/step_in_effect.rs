//! Personal effects of committed StepIn movement.
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{
    ChannelSpellStates, MovementHost, MovementOwner, flag_lane_checkout, tile_entries,
    tile_position,
};
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_domain::domain::condition::{ConditionValues, SpeedRange};
use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionDefinition};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Effect {
    Heal(u64),
    Haste { duration_ms: u32, speed_delta: i32 },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StepInEffect<'a> {
    appearance: u16,
    reuse_key: &'a str,
    reuse_seconds: u32,
    effect: Effect,
    visual: u16,
    message: &'a str,
}

// Tibia Fandom, Grimvale Quest/Spoiler § Obtaining the Liquid Silver Trap
// supplies effects and text. Crystal 201189f8 movements_strangely_glowing_mark.lua
// supplies appearance bindings, visuals and independent reuse deadlines.
// Invalid embedded content is a build defect. Never load a partial rule set.
#[allow(clippy::expect_used)]
static RULES: std::sync::LazyLock<Vec<StepInEffect<'static>>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/step-in-effects.json"
    ))
    .expect("invalid embedded step-in effects")
});

impl StepInEffect<'static> {
    fn successor(
        &self,
        current: &PlayerSpellState,
        now: u64,
        digest: [u8; 32],
    ) -> Option<PlayerSpellState> {
        match self.effect {
            Effect::Heal(amount) => current.after_health_gain(amount).map(|(next, _)| next),
            Effect::Haste {
                duration_ms,
                speed_delta,
            } => {
                let revision = current.revision().checked_add(1)?;
                let mut next = current.clone();
                // Spell haste computes total speed as a * (base - 40) + b.
                // A unit slope cancels the base when the store derives the delta.
                let offset = speed_delta.checked_add(40)?;
                let definition = ConditionDefinition::new(
                    self.reuse_key,
                    1,
                    ConditionValues::Speed {
                        paralysis: false,
                        duration_ms,
                        range: SpeedRange {
                            a_min: 1000,
                            a_max: 1000,
                            b_min: offset,
                            b_max: offset,
                        },
                    },
                )?;
                let root = GameplayDecisionRoot::from_bytes(digest);
                next.conditions
                    .apply_spell_haste(
                        &definition,
                        None,
                        &[],
                        &ApplicationFacts {
                            now,
                            base_speed: current.owned_base_speed().try_into().ok()?,
                            mana_shield_capacity: 0,
                            target_reentry_protected: false,
                            source_reentry_protected: false,
                            target_is_player: true,
                            decision_root: &root,
                            occurrence: DecisionOccurrenceId::from_bytes([0; 16]),
                        },
                    )
                    .ok()?;
                next.source_set_batch_revision(revision);
                Some(next)
            }
        }
    }
}

fn current_player<'a>(
    runtime: &ChannelRuntimeV1,
    states: &'a ChannelSpellStates,
    actor: ExactActorRef,
    fence: &CurrentCharacterItemFence,
    movement: MovementPositionSnapshot,
) -> Option<&'a PlayerSpellState> {
    let session = fence.game_session_id;
    let lease = runtime.bound_attacker_lease(actor, session).ok()?;
    if states.is_dead(actor)
        || runtime.read_actor_position(actor).ok()? != movement
        || runtime.binding().runtime_scope() != fence.runtime_scope
        || runtime.binding().scope_generation() != fence.scope_ownership_generation
        || lease.character_id().as_bytes() != fence.character_id.as_bytes()
        || lease.generation() != fence.character_lease_generation
        || runtime.assert_actor_spell_unreserved(actor).is_err()
    {
        return None;
    }
    states
        .get(runtime, actor, session)
        .filter(|state| state.health != 0)
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    pub async fn apply_personal_step_in_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
    ) -> Option<()> {
        let Some(map) = self.host.bundle_map() else {
            return Some(());
        };
        let Some(tile) = tile_entries(map, movement.position()) else {
            return Some(());
        };
        let Some(position) = tile_position(movement.position()) else {
            return Some(());
        };
        for rule in RULES.iter().filter(|rule| {
            tile.entries
                .iter()
                .any(|(_, entry)| entry.appearance_id == rule.appearance)
        }) {
            // The lane keeps other batches off the player across the claim, so a claimed
            // deadline always gets its effect. A busy lane leaves the phase pending.
            let _permit =
                flag_lane_checkout(self.host.try_spell_lane_permit().await.checkout_outcome())?;
            let Ok(Some(fence)) = self.current_quest_fence(session).await else {
                return Some(());
            };
            let fence = fence.item_fence();
            // Stage first so an ineligible effect leaves the deadline untouched.
            {
                let runtime = self.runtime.lock().await;
                let states = self.host.spell_states().lock().await;
                let Some(current) = current_player(&runtime, &states, actor, &fence, movement)
                else {
                    return Some(());
                };
                if rule
                    .successor(
                        current,
                        self.host.owner_now().get(),
                        runtime.content_pin().server_artifact_digest(),
                    )
                    .is_none()
                {
                    continue;
                }
            }
            if !matches!(
                self.root
                    .claim_step_in_reuse(
                        self.character,
                        self.holder,
                        fence,
                        rule.reuse_key,
                        rule.reuse_seconds
                    )
                    .await,
                Ok(true)
            ) {
                continue;
            }
            let runtime = self.runtime.lock().await;
            let mut states = self.host.spell_states().lock().await;
            let Some(current) = current_player(&runtime, &states, actor, &fence, movement) else {
                return Some(());
            };
            // From the live state again: training moves without a new revision.
            let Some(next) = rule.successor(
                current,
                self.host.owner_now().get(),
                runtime.content_pin().server_artifact_digest(),
            ) else {
                continue;
            };
            if next.revision() == current.revision()
                || states.commit(&runtime, actor, session, next)
            {
                states.owner_wake.notify_one();
                map.facts.emit_movement_effect(position, rule.visual);
                self.host
                    .send_server_message(session, ServerMessage::Advance(rule.message.into()));
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::{
        FACTS, runtime_with_player,
    };
    use oteryn_simulation_determinism::SemanticTimeMicros;

    #[test]
    fn grimvale_step_in_heal_caps_at_maximum_and_haste_expires() -> Result<(), &'static str> {
        let (runtime, actor, session) = runtime_with_player(0x71);
        let mut states = ChannelSpellStates::default();
        let mut state = states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    max_health: 500,
                    ..FACTS
                },
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .ok_or("player")?
            .clone();
        let max = state.character_facts().max_health;
        state.health = 1;
        let healed = RULES[0].successor(&state, 1, [1; 32]).ok_or("heal")?;
        assert_eq!(healed.health, 251);
        state.health = max - 1;
        let healed = RULES[0].successor(&state, 1, [1; 32]).ok_or("heal")?;
        assert_eq!(healed.health, max);
        let full = RULES[0]
            .successor(&healed, 2, [1; 32])
            .ok_or("full health")?;
        assert_eq!(healed, full);
        let hasted = RULES[1].successor(&healed, 3, [1; 32]).ok_or("haste")?;
        assert_eq!(hasted.conditions.active_speed_delta(22_000_002), 90);
        assert_eq!(hasted.conditions.active_speed_delta(60_000_002), 90);
        assert_eq!(hasted.conditions.active_speed_delta(60_000_003), 0);
        Ok(())
    }
}
