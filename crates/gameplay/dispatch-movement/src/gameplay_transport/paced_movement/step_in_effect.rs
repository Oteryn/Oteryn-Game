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

#[derive(Clone, Copy)]
enum Effect {
    Heal(u64),
    Haste {
        duration_ms: u32,
        slope: i32,
        offset: i32,
    },
}

struct StepInEffect {
    appearance: u16,
    reuse_key: &'static str,
    reuse_seconds: u32,
    effect: Effect,
    visual: u16,
    message: &'static str,
}

// Crystal 201189f8 and Canary 47dfd51f, grimvale/movements_strangely_glowing_mark.lua:1–35.
const RULES: &[StepInEffect] = &[
    StepInEffect {
        appearance: 22076,
        reuse_key: "grimvale-glowing-mark-heal",
        reuse_seconds: 60,
        effect: Effect::Heal(200),
        visual: 15,
        message: "The glowing mark restores your health.",
    },
    StepInEffect {
        appearance: 22077,
        reuse_key: "grimvale-glowing-mark-haste",
        reuse_seconds: 60,
        effect: Effect::Haste {
            duration_ms: 22_000,
            slope: 700,
            offset: -56,
        },
        visual: 13,
        message: "The glowing mark changes your speed.",
    },
];

impl StepInEffect {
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
                slope,
                offset,
            } => {
                let revision = current.revision().checked_add(1)?;
                let mut next = current.clone();
                let definition = ConditionDefinition::new(
                    self.reuse_key,
                    1,
                    ConditionValues::Speed {
                        paralysis: false,
                        duration_ms,
                        range: SpeedRange {
                            a_min: slope,
                            a_max: slope,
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
            let (revision, next) = {
                let runtime = self.runtime.lock().await;
                let states = self.host.spell_states().lock().await;
                let Some(current) = current_player(&runtime, &states, actor, &fence, movement)
                else {
                    return Some(());
                };
                let Some(next) = rule.successor(
                    current,
                    self.host.owner_now().get(),
                    runtime.content_pin().server_artifact_digest(),
                ) else {
                    continue;
                };
                (current.revision(), next)
            };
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
            let next = if current.revision() == revision {
                next
            } else {
                let Some(next) = rule.successor(
                    current,
                    self.host.owner_now().get(),
                    runtime.content_pin().server_artifact_digest(),
                ) else {
                    continue;
                };
                next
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
        assert_eq!(healed.health, 201);
        state.health = max - 1;
        let healed = RULES[0].successor(&state, 1, [1; 32]).ok_or("heal")?;
        assert_eq!(healed.health, max);
        let full = RULES[0]
            .successor(&healed, 2, [1; 32])
            .ok_or("full health")?;
        assert_eq!(healed, full);
        let hasted = RULES[1].successor(&healed, 3, [1; 32]).ok_or("haste")?;
        let base = i64::from(healed.owned_base_speed());
        assert_eq!(
            hasted.conditions.active_speed_delta(22_000_002),
            (7 * (base - 40) - 560) / 10 - base
        );
        assert_eq!(hasted.conditions.active_speed_delta(22_000_003), 0);
        Ok(())
    }
}
