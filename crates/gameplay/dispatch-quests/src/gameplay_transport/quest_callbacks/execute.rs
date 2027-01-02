//! Durable callback commit followed by its prepared map effects.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_state::{QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::quest_world_callback::{QuestWorldContext, may_debit};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::admission::stateless_observation_required;
use crate::gameplay_transport::quest_callbacks::refusal::refused;
use crate::gameplay_transport::quest_callbacks::{
    ObservedWorldCallback, ReadOnlyGate, callback_source_entry, hex, stage_quest_step_stairhop,
    visible_base_appearance,
};
use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::MapFacts;
use crate::map::view::placement_key;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::ghost_swimming_blocked;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    CallbackGuards, Pending, ROUTES, local, matches, native, party_transfer::base_vocation, tile,
    world_requirements_match,
};
use oteryn_gameplay_quests::quest::source_world_objects::source_is_ready;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback, Position, Trigger, VampireCoffinKind,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use std::sync::OnceLock;

// Project only the fields used here. The quest owner validates both complete records.
#[derive(serde::Deserialize)]
pub struct MeadStages {
    pub drinking: i64,
    pub passed: i64,
}

#[derive(serde::Deserialize)]
pub struct FairyRelease<'a> {
    pub fairy_appearance: u16,
    pub fairy_effect: u16,
    pub fairy_release: &'a str,
}

#[allow(clippy::expect_used)]
pub static MEAD: std::sync::LazyLock<MeadStages> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/barbarian-mead.json"
    ))
    .expect("invalid mead stages")
});

#[allow(clippy::expect_used)]
pub static FAIRY: std::sync::LazyLock<FairyRelease<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/mechanic-facts/threatened-dreams.json"
    ))
    .expect("invalid fairy release")
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffects<'a> {
    pub nest: &'a str,
    pub nest_creatures: Vec<(u8, u8, &'a str)>,
    pub nest_outfit: u32,
    pub pythius_portal: u16,
    pub restored_tree: u16,
    pub smithhammer: &'a str,
    pub mechanism_prefix: &'a str,
    pub mechanism_source: &'a str,
    pub asura: &'a str,
    pub library_door: &'a str,
    pub mead_reply: &'a str,
    pub flame_reply: &'a str,
    pub public_travel: [u16; 2],
    pub first_mechanism: u16,
    pub last_mechanism: u16,
    pub door_suffixes: Vec<&'a str>,
    pub flame_effect: u16,
    pub observations: Vec<&'a str>,
    pub garden: Vec<&'a str>,
    pub loot_effect: u16,
    pub fairy_transform: u16,
    pub merchant_effect: u16,
    pub tree_effect: u16,
    pub speech: Vec<&'a str>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static EFFECTS: std::sync::LazyLock<CallbackEffects<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/callback-effects.json"
        ))
        .expect("invalid embedded callback-effects")
    });

#[test]
pub fn loads_callback_effects() {
    assert!(
        MEAD.drinking != MEAD.passed
            && FAIRY.fairy_effect > 0
            && !EFFECTS.nest_creatures.is_empty()
            && EFFECTS
                .nest_creatures
                .iter()
                .all(|&(lo, hi, key)| lo <= hi && hi <= 100 && !key.is_empty())
    );
}

pub fn nest_creature(draw: u8) -> Option<&'static str> {
    EFFECTS
        .nest_creatures
        .iter()
        .find_map(|&(low, high, creature)| (low..=high).contains(&draw).then_some(creature))
}

pub fn shared_projection_target(
    projection: Option<&QuestCallbackProjection>,
    source: u64,
) -> Result<Option<u64>, UseDisposition> {
    // An unknown acknowledgement keeps the affected placement reserved for replay.
    Ok(match projection {
        Some(QuestCallbackProjection::MerchantTrap { barricade, .. }) => match barricade {
            Some((at, _)) => {
                Some(crate::map::view::placement_key(*at, 0).ok_or(UseDisposition::Rejected)?)
            }
            None => Some(source),
        },
        Some(
            QuestCallbackProjection::ReleaseMerchant { .. }
            | QuestCallbackProjection::TimedRemoval { .. },
        ) => Some(source),
        Some(QuestCallbackProjection::TimedTransform { .. }) => Some(source),
        Some(QuestCallbackProjection::TimedTargetTransform { key, .. }) => Some(*key),
        Some(QuestCallbackProjection::ReadsetTransforms { entries, .. }) if entries.len() == 1 => {
            entries.first().map(|(key, _, _)| *key)
        }
        Some(QuestCallbackProjection::TimedPassages { entries, .. }) if entries.len() == 1 => {
            entries.first().map(|entry| entry.key)
        }
        _ => None,
    })
}

pub fn refresh_source_reset(projection: Option<&mut QuestCallbackProjection>, published_due: u64) {
    if let Some(
        QuestCallbackProjection::TimedTransform { due, .. }
        | QuestCallbackProjection::TimedRemoval { due, .. }
        | QuestCallbackProjection::TimedAmphoras { due, .. }
        | QuestCallbackProjection::Scene {
            source_reset: Some((due, _)),
            ..
        }
        | QuestCallbackProjection::ReadsetTransforms {
            reset: Some((due, _)),
            ..
        },
    ) = projection
    {
        *due = published_due;
    }
}

pub struct CallbackFence {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementPositionSnapshot,
    pub key: u64,
    pub revision: u64,
    pub character: CurrentCharacterGameplayFence,
    pub lease: Option<crate::foundation::CharacterLease>,
}

impl CallbackFence {
    pub fn current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &BundleMap,
    ) -> bool {
        let f = self.character;
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == f.runtime_scope
            && runtime.binding().scope_generation() == f.scope_ownership_generation
            && runtime.read_actor_position(self.actor) == Ok(self.position)
            && map.facts.object_revision(self.key) == self.revision
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && !states.is_dead(self.actor)
            && states.spell_idle(runtime, self.actor, self.session)
            && states.current_cooldown_transport(
                self.actor,
                self.session,
                f.connection_generation.get(),
            )
            && self.lease_current(runtime)
    }

    pub fn lease_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.unfenced_player_lease(self.actor, self.session) == Ok(self.lease)
    }
}

/// The command identity fixes the outcome across retries of the same ingress.
pub fn roll_world_tool(
    runtime: &ChannelRuntimeV1,
    cause: &QuestCause,
    key: &str,
    percent: u8,
) -> bool {
    use oteryn_simulation_determinism::DecisionOccurrenceId;
    use oteryn_simulation_determinism::GameplayDecisionRoot;
    use oteryn_simulation_determinism::deterministic_decision_u64;
    use sha2::Digest;
    use sha2::Sha256;

    let QuestCause::Use(command) = cause else {
        return false;
    };
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-tool-success:v1")
        .chain_update(command.game_session_id().as_bytes())
        .chain_update(command.command_id().get().to_be_bytes())
        .chain_update(key.as_bytes())
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    deterministic_decision_u64(
        &root,
        DecisionOccurrenceId::from_bytes(occurrence),
        "quest.tool.success",
        0,
    )
    .is_ok_and(|draw| crate::spell::uniform_draw(draw, 1, 100) <= i64::from(percent))
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_quest_callback<'a>(
        &'a self,
        permit: &SpellLanePermit,
        guards: &mut Option<CallbackGuards<'a>>,
        required_position: Option<MovementPositionSnapshot>,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        cause: QuestCause,
        fence: Option<CurrentCharacterGameplayFence>,
        slot: Option<&mut RevisionSlot>,
        observed_world: Option<&ObservedWorldCallback>,
        optional_pvp: Option<bool>,
        read_only_gate: Option<&ReadOnlyGate>,
        selected_tool: Option<&([u8; 16], Vec<u8>)>,
        scene_publication: Option<
            &mut Option<crate::gameplay_transport::quest_callbacks::scene_items::ScenePublication>,
        >,
        publication: Option<&std::sync::atomic::AtomicBool>,
        ingress_settled: bool,
        final_position: Option<&mut Option<MovementPositionSnapshot>>,
        source_boss_use: Option<
            &mut Option<(
                crate::map::view::EntryFacts,
                crate::durability::boss_encounter::SourceBossLever,
            )>,
        >,
        stations: Option<
            &crate::gameplay_transport::quest_callbacks::annihilator::StationAdmission,
        >,
        stage_refused: Option<&mut bool>,
    ) -> UseDisposition {
        let visit = callback.key == oteryn_gameplay_content::content::visit_spawn::ENTRY;
        if visit {
            let Some(current) = fence else {
                return refused();
            };
            drop(guards.take());
            let carried = self.carries_visit_item(current).await;
            *guards = Some(self.lock_callback_guards().await);
            if !carried {
                return refused();
            }
        }
        let Some((runtime, states)) = guards.as_mut() else {
            return refused();
        };
        let (mut runtime, mut states) = (&mut **runtime, &mut **states);
        if let Some(publication) = publication
            && (scene_publication.is_some()
                || VampireCoffinKind::for_callback(&callback.key).is_some())
        {
            publication.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if required_position
            .is_some_and(|expected| runtime.read_actor_position(actor) != Ok(expected))
        {
            return UseDisposition::StaleState;
        }
        let Ok(timira_group) = crate::gameplay_transport::quest_callbacks::timira_bonus::group_turn(
            &self.states.quest_callbacks,
            runtime,
            (actor, session),
            callback,
            cause,
            self.owner_now().get(),
        ) else {
            return refused();
        };
        let shared_entry = timira_group.filter(|turn| turn.joins_existing()).map(|_| {
            let mut callback = callback.clone();
            callback.effects.encounter = None;
            callback
        });
        let callback = shared_entry.as_ref().unwrap_or(callback);
        if !crate::gameplay_transport::world_respawns::timira_water::shore_available(map, callback)
        {
            return UseDisposition::StaleState;
        }
        if !self.states.quest_callbacks.permits_thalassara_gate(
            runtime,
            actor,
            session,
            &callback.key,
        ) {
            return refused();
        }
        if let Some(room) = world_callbacks::timira_chest::room(callback)
            && !self
                .states
                .quest_callbacks
                .timira_bonus
                .lock()
                .is_ok_and(|bonus| {
                    bonus
                        .as_ref()
                        .is_some_and(|attempt| attempt.admits(runtime, (actor, session), room))
                })
        {
            return refused();
        }
        // Another user may have obtained the lane after this caller's first
        // receipt check. Only the original batch or its exact receipt can
        // release this placement for a new close.
        if callback.trigger == Trigger::StepIn
            && let Some(required) = callback.effects.base_vocation.as_deref()
            && states
                .get(runtime, actor, session)
                .and_then(|state| base_vocation(state.source_party_vocation()))
                != Some(required)
        {
            return refused();
        }
        if callback.level_only_step().is_some_and(|minimum| {
            states
                .get(runtime, actor, session)
                .is_none_or(|state| state.character_facts().level < minimum)
        }) {
            return refused();
        }
        if self.scene_receipt_pending(map, key) {
            return refused();
        }
        if (may_debit(callback)
            || callback.effects.source_appearance.is_some()
            || callback.key == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY)
            && !self.paid_callback_can_start(session, session, |pending| {
                pending.cause == cause && pending.callback == callback.key
            })
        {
            return refused();
        }
        if callback.effects.encounter.is_none()
            && let Some(catalogue) = self.quest_catalogue.as_deref()
            && let Some(bindings) = catalogue.authored_bindings()
        {
            let sources: Vec<_> = bindings
                .quests
                .iter()
                .filter(|quest| quest.quest == callback.quest)
                .flat_map(|quest| &quest.stages)
                .filter_map(|stage| match &stage.trigger {
                    oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter }
                        if callback.storage.iter().any(|gate| {
                            gate.track == counter.track && gate.minimum >= counter.maximum
                        }) =>
                    {
                        counter.encounter_source.as_deref()
                    }
                    _ => None,
                })
                .collect();
            if !sources.is_empty() {
                let Some(hash) = catalogue.definition_hash(&callback.quest) else {
                    return refused();
                };
                let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                    return refused();
                };
                let Ok(attack) = self.states.attack.try_lock() else {
                    return refused();
                };
                let Ok(capture) = attack.kills().1.lock() else {
                    return refused();
                };
                if sources.iter().any(|source| {
                    !capture.encounter_door_allowed(
                        source,
                        hash,
                        actor,
                        session,
                        lease.generation(),
                    )
                }) {
                    return refused();
                }
            }
        }
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|f| f.control_loss.is_none())
            || (callback.key.starts_with(EFFECTS.nest)
                && !ingress_settled
                && !states.get(runtime, actor, session).is_some_and(|state| {
                    state.owned_conditions().outfit_at(self.owner_now().get())
                        == Some(EFFECTS.nest_outfit)
                }))
            || (callback.key.starts_with(ROUTES.spike_transform)
                && !states.get(runtime, actor, session).is_some_and(|state| {
                    let now = self.owner_now().get();
                    let outfit = crate::domain::condition::ConflictKey::Outfit;
                    state.owned_conditions().active_at(outfit, now).is_none()
                        && runtime
                            .actor_conditions_at(actor, Some(session), now)
                            .is_ok_and(|conditions| conditions.active_at(outfit, now).is_none())
                }))
            || (callback.requires_live_drunk()
                && !states.get(runtime, actor, session).is_some_and(|state| {
                    state.owned_conditions().has_status(
                        oteryn_gameplay_domain::domain::condition::StatusKind::Drunk,
                        self.owner_now().get(),
                    )
                }))
            || states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
            || oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                runtime,
                self.active_generation,
            )
            .is_none()
            || !self.states.player_trades.physical(session, None)
        {
            return refused();
        }
        if callback.effects.direct_use_area.is_some()
            && callback.effects.place_item.is_some()
            && (selected_tool.is_none()
                || !self
                    .states
                    .player_trades
                    .physical(session, selected_tool.map(|(id, _)| *id)))
        {
            return refused();
        }
        let room_action = crate::gameplay_transport::encounter_phases::room_action(&callback.key);
        let action_time = self.owner_now().get();
        if let Some(action) = room_action.clone()
            && !states.encounter_phases.interact(
                runtime,
                (actor, session),
                action,
                action_time,
                false,
            )
        {
            return refused();
        }
        if callback.effects.party_transfer.is_some()
            && self
                .states
                .quest_callbacks
                .records
                .lock()
                .map_or(true, |records| {
                    records.iter().any(|(owner, pending)| {
                        *owner != session && pending.key == key && !pending.participants.is_empty()
                    })
                })
        {
            return refused();
        }
        let Some((pos, mut after)) = callback_source_entry(map, callback, key) else {
            return refused();
        };
        if !crate::gameplay_transport::quest_callbacks::phosphorus::allows_step(
            states,
            runtime,
            actor,
            session,
            &callback.key,
            self.owner_now().get(),
        ) {
            return refused();
        }
        let Ok(shared_objectives) = oteryn_gameplay_quests::quest::death_objectives::shared()
        else {
            return refused();
        };
        for (index, definition) in shared_objectives.iter().enumerate() {
            let ledger = &states.encounter_phases.shared_deaths;
            let now = self.owner_now().get();
            if let Some(side) = definition
                .mechanisms
                .iter()
                .position(|id| id == &callback.key)
            {
                let Some([off, on]) = callback.lever else {
                    return refused();
                };
                let open = after.appearance_id == off;
                if !open && after.appearance_id != on {
                    return refused();
                }
                let Some(replacement) = map
                    .facts
                    .quest_callback_replacement(key, if open { on } else { off })
                else {
                    return refused();
                };
                return if ledger.activate(
                    index,
                    side,
                    definition,
                    self.movement_cells(),
                    now,
                    open,
                    || {
                        map.facts.apply_quest_callback(
                            key,
                            expected_revision,
                            replacement,
                            &[],
                            &[],
                            false,
                            None,
                        )
                    },
                ) {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                };
            }
            if definition.entry == callback.key {
                // The copy of the quest state in memory, loaded at login.
                let stored = self
                    .states
                    .quest_sessions
                    .lock()
                    .map_or([false; 2], |sessions| {
                        let copy = sessions.get(&session).and_then(|state| state.copy.as_ref());
                        let rules = oteryn_gameplay_quests::quest::source_deaths::rules();
                        copy.zip(rules.ok()).map_or([false; 2], |(copy, rules)| {
                            definition.stored(rules, &callback.quest, copy.tracks())
                        })
                    });
                if !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        ledger.admits(index, definition, (lease.character_id(), stored), now)
                    })
                {
                    return refused();
                }
            }
        }
        let binding = runtime.binding();
        let activation = runtime.content_pin().activation_sequence();
        let skinning = callback.skinning_target();
        let accepted_revision = map.facts.object_revision(key);
        // The terrain cadence may project this quest's own committed replacement first.
        let skinning_already_projected = skinning.is_some()
            && expected_revision.checked_add(1) == Some(accepted_revision)
            && callback
                .item_on_target
                .as_ref()
                .and_then(|tool| tool.target_replacement)
                == Some(after.appearance_id)
            && self
                .states
                .quest_callbacks
                .records
                .lock()
                .is_ok_and(|pending| {
                    pending.get(&session).is_some_and(|record| {
                        record.ingress_settled
                            && record.cause == cause
                            && record.key == key
                            && record.callback == callback.key
                            && record.revision == expected_revision
                    })
                });
        if accepted_revision != expected_revision && !skinning_already_projected {
            // A known-commit source visual batch may have published its first
            // fixed object before a retry. Only that retained exact post-CAS
            // revision is replayable; a later party's revision never aliases it.
            let retained_flame =
                self.states
                    .quest_callbacks
                    .records
                    .lock()
                    .ok()
                    .and_then(|records| {
                        records
                            .get(&session)
                            .filter(|p| {
                                p.actor == actor
                                    && p.cause == cause
                                    && p.callback == callback.key
                                    && p.key == key
                                    && p.revision == expected_revision
                            })
                            .and_then(|p| p.flame.clone())
                    });
            let replayed_visual = retained_flame.as_ref().is_some_and(|input| {
                input.current_scope(runtime)
                    && input.visual_changes().iter().flatten().any(|visual| {
                        visual.key == key
                            && visual.revision == expected_revision
                            && visual.revision.checked_add(1) == Some(accepted_revision)
                            && after.appearance_id == visual.after
                    })
            });
            if !replayed_visual {
                return UseDisposition::StaleState;
            }
        }
        let mut source_callback = callback;
        let source_flame =
            oteryn_gameplay_quests::quest::rotten_blood::flames::by_key(&callback.key).is_some();
        let opening;
        let callback = if callback.key
            == crate::gameplay_transport::quest_callbacks::serpentine_lever::JOURNEY
            && map.facts.quest_callback_source_bound(key)
        {
            let Some(source) =
                self.serpentine_opening_source(callback, map, key, after.appearance_id)
            else {
                return refused();
            };
            // Retain the authored transition key for durable admission and receipt replay.
            // Project the same forcefield removal as the native AID route.
            source_callback = source;
            opening = {
                let mut opening = callback.clone();
                opening.passages.clone_from(&source.passages);
                opening.effects.scene.clone_from(&source.effects.scene);
                opening
            };
            &opening
        } else {
            callback
        };
        if crate::gameplay_transport::quest_callbacks::goblin_elevator::owns(&callback.key) {
            if callback.selector.appearance != Some(after.appearance_id) {
                return UseDisposition::NothingToUse;
            }
            return self.execute_goblin_elevator(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                optional_pvp,
            );
        }
        if (callback.effects.remove_until_reset && map.facts.base_hidden(key))
            || callback
                .effects
                .source_appearance
                .is_some_and(|id| id != after.appearance_id)
            || (!skinning_already_projected && !source_is_ready(callback, after.appearance_id))
        {
            return UseDisposition::NothingToUse;
        }
        if callback.effects.shared_latch.is_some() {
            return self.pull_shared_latch(
                runtime,
                states,
                actor,
                callback,
                map,
                key,
                expected_revision,
                after,
            );
        }
        if callback.key == oteryn_gameplay_quests::quest::barbarian_mead::AWAKE_BEAR {
            let QuestCause::Use(command) = cause else {
                return refused();
            };
            return self.bite_awake_bear(runtime, states, map, actor, command);
        }
        let Ok(expected) = runtime.read_actor_position(actor) else {
            return refused();
        };
        let owns_reservation = |record: &Pending| {
            record.actor == actor
                && record.cause == cause
                && record.key == key
                && record.revision == expected_revision
                && record.expected == expected
                && record.callback == callback.key
        };
        let Ok(lease) = runtime.unfenced_player_lease(actor, session) else {
            return refused();
        };
        if let (Some(lease), Some(fence)) = (lease, fence)
            && (lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation)
        {
            return UseDisposition::StaleState;
        }
        let turn = |character| CallbackFence {
            lease,
            actor,
            session,
            position: expected,
            key,
            revision: expected_revision,
            character,
        };
        if let Some(percent) = callback.effects.success_percent
            && (selected_tool.is_none()
                || !roll_world_tool(runtime, &cause, &callback.key, percent))
        {
            if let Some(message) = &callback.failure_message {
                self.states.chat.push_quest_feedback(session, message);
            }
            if let QuestCause::Use(command) = cause {
                let at = Position {
                    x: pos.x,
                    y: pos.y,
                    floor: pos.floor,
                };
                let turn = oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn::of_player(actor, command, at);
                self.run_missed_scripts((runtime, states), map, (&turn, &callback.key));
            }
            return UseDisposition::NothingToUse;
        }
        if let Some(door) = &callback.effects.reward_door {
            let Some(fence) = fence else {
                return refused();
            };
            drop(guards.take());
            let claim = self
                .root
                .reward_claim_is_claimed(
                    self.character,
                    self.holder,
                    fence.item_fence(),
                    door.claim.clone(),
                )
                .await;
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if !turn(fence).current(runtime, states, map) {
                return UseDisposition::StaleState;
            }
            match claim {
                Ok(false) => {}
                Ok(true) => {
                    if let Some(message) = &callback.failure_message {
                        self.states.chat.push_quest_feedback(session, message);
                    }
                    return UseDisposition::NotPossible;
                }
                Err(_) => return refused(),
            }
            return self.execute_reward_door(
                runtime,
                states,
                actor,
                session,
                map,
                key,
                expected_revision,
                optional_pvp,
            );
        }
        if callback.key == crate::gameplay_transport::quest_callbacks::pythius_portal::FIGHT
            && !map.facts.movement_items(pos).iter().any(|entry| {
                entry.facts.appearance_id == EFFECTS.pythius_portal
                    && matches!(entry.source, crate::map::view::EntrySource::Added(id)
                        if map.facts.quest_callback_presence_readset(pos, id).is_some())
            })
        {
            return refused();
        }
        let tree_reset = oteryn_gameplay_quests::quest::dreamer_death_ring::shared_reset(callback);
        let group_lease = callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|encounter| encounter.group_lease.is_some());
        let lever_on = callback
            .lever
            .is_some_and(|pair| after.appearance_id == pair[1]);
        let close = match crate::gameplay_transport::quest_callbacks::scene::closes_scene(
            map,
            callback,
            after.appearance_id,
        ) {
            Ok(close) => {
                tree_reset || callback.trigger == Trigger::StepOut || (!group_lease && close)
            }
            Err(disposition) => return disposition,
        };
        let close = if callback.effects.passage_exit.is_some() {
            let Some(hidden) = super::linked_passages::hidden(map, callback) else {
                return refused();
            };
            hidden
        } else {
            close
        };
        let paired = callback
            .effects
            .scene
            .as_ref()
            .filter(|s| s.opposite_lever.is_some());
        if let Some(scene) = paired
            && native(expected.position())
                .is_none_or(|at| super::scene::opposite::occupied(runtime, actor, at, scene, close))
        {
            return UseDisposition::Occupied;
        }
        if callback.chayenne_timed_lever()
            && let Some([resting, _]) = callback.lever
        {
            if close {
                return if map.facts.apply_quest_callback(
                    key,
                    expected_revision,
                    crate::map::view::EntryFacts {
                        appearance_id: resting,
                        ..after
                    },
                    &[],
                    &[],
                    true,
                    None,
                ) {
                    UseDisposition::Committed
                } else {
                    UseDisposition::StaleState
                };
            }
            if map
                .facts
                .quest_callback_cooldown_pending(key, self.owner_now().get())
            {
                return UseDisposition::NothingToUse;
            }
        }
        if callback.key == crate::gameplay_transport::quest_callbacks::amphoras::GATE {
            map.facts.expire_movement_items(self.owner_now().get());
        }
        if !close && crate::gameplay_transport::quest_callbacks::puzzle::swap_refused(map, callback)
        {
            return UseDisposition::NotPossible;
        }
        if !close
            && (!world_requirements_match(map, callback)
                || !self.ground_requirements_match(runtime, map, callback)
                || !crate::gameplay_transport::quest_callbacks::clear_area::area_is_clear(
                    runtime, callback,
                )
                || (callback.key == oteryn_gameplay_quests::quest::dreamer_puzzles::WALL_EXIT
                    && !crate::gameplay_transport::quest_callbacks::dreamer_puzzles::walls_open(
                        map,
                        self.host.callback_content(),
                    )))
        {
            if !world_requirements_match(map, callback)
                && self.ground_requirements_match(runtime, map, callback)
                && crate::gameplay_transport::quest_callbacks::clear_area::area_is_clear(
                    runtime, callback,
                )
                && crate::gameplay_transport::quest_callbacks::timed_passages::lion_is_busy(
                    map, callback,
                )
            {
                return UseDisposition::NothingToUse;
            }
            if !callback.requires_durable_commit()
                && callback.trigger == Trigger::Use
                && let Some(message) = &callback.failure_message
            {
                if callback.key == oteryn_gameplay_quests::quest::koshei_amulet::SUNDIAL {
                    self.states.chat.publish_private_monster_speech(
                        runtime,
                        actor,
                        session,
                        oteryn_protocol_oteryn::world_spatial::ActorPosition {
                            x: i32::from(pos.x),
                            y: i32::from(pos.y),
                            floor: -i16::from(pos.floor),
                        },
                        message,
                    );
                } else {
                    self.states.chat.push_quest_feedback(session, message);
                }
            }
            return refused();
        }
        if callback.opens_quest_door() {
            let Ok(expected) = runtime.read_actor_position(actor) else {
                return refused();
            };
            if !read_only_gate.is_some_and(|gate| {
                gate.actor == actor
                    && gate.session == session
                    && gate.callback == callback.key
                    && expected == gate.expected
            }) || !matches(map, callback, key)
                || !callback
                    .effects
                    .transform
                    .is_some_and(|appearance| map.facts.doors().opens_as(key, appearance))
                || !matches!(
                    map.facts.doors().opening_requirement(key),
                    Some(crate::map::door::DoorEntryRequirement::Storage(_))
                )
                || after.appearance_id != callback.selector.appearance.unwrap_or_default()
            {
                return refused();
            }
            let Some(origin) = native(expected.position()) else {
                return refused();
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let used = oteryn_gameplay_dispatch_core::gameplay_transport::map_door::use_owned_door(
                map,
                self.movement_cells(),
                runtime,
                actor,
                session,
                expected,
                origin,
                states,
                true,
                self.owner_now(),
                &WorldObjectTarget {
                    placement,
                    expected_revision,
                },
                || true,
            );
            if used.disposition == UseDisposition::Committed {
                let Ok(snapshot) = runtime.read_actor_position(actor) else {
                    return used.disposition;
                };
                states.stage_special_movement_step(
                    runtime,
                    map,
                    actor,
                    session,
                    self.owner_now().get(),
                    Some(expected.position()),
                    snapshot.position(),
                    optional_pvp,
                );
                states.stage_underwater_step(
                    runtime,
                    actor,
                    session,
                    self.owner_now().get(),
                    underwater(map, expected.position()),
                    underwater(map, snapshot.position()),
                );
                self.states.chat.close_out_of_range(runtime, session);
            }
            return used.disposition;
        }
        if close && callback.lever.is_some() && !callback.reversible {
            return UseDisposition::NothingToUse;
        }
        if crate::gameplay_transport::quest_callbacks::annihilator::owns(callback)
            && !stations.is_some_and(|admission| admission.still_current(runtime, callback))
        {
            return refused();
        }
        if oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(callback)
            && !self.personal_trial_ready(runtime, callback, key)
        {
            return UseDisposition::Occupied;
        }
        if !crate::gameplay_transport::quest_callbacks::scene::player_pads_occupied(
            runtime, states, callback,
        ) {
            return UseDisposition::NothingToUse;
        }
        if callback.effects.random_outcome.is_some()
            && (selected_tool.is_none()
                || callback
                    .selector
                    .native
                    .as_ref()
                    .map(|selector| selector.appearance)
                    .or(callback.selector.appearance)
                    != Some(after.appearance_id))
        {
            return UseDisposition::StaleState;
        }
        let before = after;
        if skinning.is_some()
            && !selected_tool
                .is_some_and(|(tool, _)| self.states.player_trades.physical(session, Some(*tool)))
        {
            return refused();
        }
        if let Some(source) = &skinning
            && (tile(source.position) != pos
                || crate::map::view::placement_of(key)
                    .is_none_or(|(_, ordinal)| ordinal != source.ordinal)
                || (!skinning_already_projected && before.appearance_id != source.appearance)
                || before.bound
                || before.count != 1
                || before.sub_type != 0
                || map.facts.house_tile(pos))
        {
            return UseDisposition::NothingToUse;
        }
        if let Some(pair) = callback.lever {
            let reopens = paired.is_some() || callback.effects.passage_exit.is_some();
            let appearance = pair[usize::from((!close || reopens) && !lever_on)];
            if callback.effects.paired_transform.is_some() {
                if !pair.contains(&before.appearance_id) || before.pickupable {
                    return UseDisposition::NothingToUse;
                }
                let Some(replacement) = map
                    .facts
                    .quest_callback_replacement(key, appearance)
                    .filter(|replacement| !replacement.pickupable)
                else {
                    return refused();
                };
                after = replacement;
            } else {
                after.appearance_id = appearance;
            }
        }
        if let Some(appearance) = callback.effects.transform {
            let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
                return refused();
            };
            after = replacement;
            if callback.monk_reward.is_some() {
                after.bound = before.bound;
                after.count = before.count;
                after.sub_type = before.sub_type;
            }
        }
        let mut projection = match self.prepare_quest_projection(map, callback, close, &mut after) {
            Ok(projection) => projection,
            Err(result) => {
                #[cfg(any(test, feature = "test-support"))]
                if callback.effects.scene.is_some() {
                    eprintln!("QUEST_SCENE_REFUSED projection close={close} result={result:?}");
                }
                return result;
            }
        };
        // Both lifecycle deadlines belong to this operation, even when preparing
        // its remote object read set takes time.
        let lifecycle_now = self.owner_now().get();
        if callback.effects.random_outcome.is_some()
            && callback.effects.reset_after_ms.is_some()
            && expected_revision.checked_add(2).is_none()
        {
            return UseDisposition::Exhausted;
        }
        let random = |purpose, index| {
            use oteryn_simulation_determinism::DecisionOccurrenceId;
            use oteryn_simulation_determinism::GameplayDecisionRoot;
            use oteryn_simulation_determinism::deterministic_decision_u64;
            let mut occurrence = [0; 16];
            occurrence[..8].copy_from_slice(&key.to_be_bytes());
            occurrence[8..].copy_from_slice(&expected_revision.to_be_bytes());
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            deterministic_decision_u64(
                &root,
                DecisionOccurrenceId::from_bytes(occurrence),
                purpose,
                index,
            )
        };
        let reset_delay_ms = match callback.effects.random_reset_seconds {
            Some([minimum, maximum]) => {
                let Ok(draw) = random("quest.crystal-keeper.reset", 0) else {
                    return refused();
                };
                let seconds =
                    crate::spell::uniform_draw(draw, i64::from(minimum), i64::from(maximum));
                let Ok(seconds) = u32::try_from(seconds) else {
                    return refused();
                };
                Some(seconds * 1000)
            }
            None => callback.effects.reset_after_ms,
        };
        if !close && let Some(delay) = reset_delay_ms {
            let restore = if let Some(outcome) = &callback.effects.random_outcome {
                let Some(restore) = map
                    .facts
                    .quest_callback_replacement(key, outcome.base_appearance)
                else {
                    return refused();
                };
                restore
            } else if let Some(appearance) = callback.effects.reset_to {
                let Some(restore) = map.facts.quest_callback_replacement(key, appearance) else {
                    return refused();
                };
                restore
            } else {
                before
            };
            let Some(due) = lifecycle_now.checked_add(u64::from(delay) * 1_000) else {
                return UseDisposition::Exhausted;
            };
            let restore =
                if callback.monk_reward.is_some() && before == after {
                    // A second pilgrim can honour the same lit shrine. Refresh the
                    // timer without turning the lit form into its own decay target.
                    let Some(mut unlit) = callback.selector.appearance.and_then(|appearance| {
                        map.facts.quest_callback_replacement(key, appearance)
                    }) else {
                        return refused();
                    };
                    unlit.bound = before.bound;
                    unlit.count = before.count;
                    unlit.sub_type = before.sub_type;
                    unlit
                } else {
                    restore
                };
            if let Some(crate::map::facts::QuestCallbackProjection::Scene {
                source_reset, ..
            }) = projection.as_mut()
            {
                *source_reset = Some((due, restore));
            } else {
                projection = Some(
                    if callback.effects.remove_until_reset
                        || callback
                            .item_on_target
                            .as_ref()
                            .is_some_and(|tool| tool.target_remove)
                    {
                        crate::map::facts::QuestCallbackProjection::TimedRemoval { due, restore }
                    } else {
                        crate::map::facts::QuestCallbackProjection::TimedTransform { due, restore }
                    },
                );
            }
        }
        if let Some(decay) = &callback.effects.target_decay {
            projection =
                match crate::gameplay_transport::quest_callbacks::source_transforms::prepare_decay(
                    map, key, pos, after, decay.to,
                ) {
                    Ok(projection) => Some(projection),
                    Err(disposition) => return disposition,
                };
        }
        if crate::gameplay_transport::quest_callbacks::amphoras::is_strike(callback) {
            projection = match crate::gameplay_transport::quest_callbacks::amphoras::prepare(
                self.host.callback_content(),
                map,
                key,
                before,
                projection,
            ) {
                Ok(projection) => projection,
                Err(refusal) => return refusal,
            };
        }
        if callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE {
            let Some(crate::map::facts::QuestCallbackProjection::TimedTransform { due, restore }) =
                projection
            else {
                return refused();
            };
            projection = Some(crate::map::facts::QuestCallbackProjection::TimedEntrance {
                due,
                restore,
                position: tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE),
                destination: tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION),
            });
        }
        projection = match crate::gameplay_transport::quest_callbacks::conditional_cells::prepare(
            map, callback, projection,
        ) {
            Ok(projection) => projection,
            Err(result) => return result,
        };
        let projection_target = match &projection {
            Some(crate::map::facts::QuestCallbackProjection::TimedTargetTransform {
                key, ..
            }) => Some(*key),
            _ => callback.effects.encounter_deployment.as_ref().map(|_| key),
        };
        if let Some(target) =
            projection_target.or_else(|| callback.has_fenced_regrowth_reward().then_some(key))
            && !self
                .states
                .quest_callbacks
                .source_target_available(actor, session, &cause, key, target)
        {
            return refused();
        }
        let mut remove_source_with_presence = false;
        if callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.target_remove)
            && callback.effects.reset_after_ms.is_none()
        {
            match projection {
                Some(crate::map::facts::QuestCallbackProjection::TimedRemoval { .. }) => {}
                Some(QuestCallbackProjection::ItemPresence { .. })
                    if !close
                        && callback.key
                            == crate::gameplay_transport::quest_callbacks::pythius_portal::OPEN =>
                {
                    remove_source_with_presence = true;
                }
                None => {
                    projection = Some(crate::map::facts::QuestCallbackProjection::ItemCycle {
                        position: pos,
                        remove: Some(key),
                        create: None,
                    });
                }
                Some(_) => return refused(),
            }
        }
        if callback.effects.loot_merchant {
            if projection.is_some() {
                return refused();
            }
            projection =
                Some(crate::map::facts::QuestCallbackProjection::ReleaseMerchant { position: pos });
        }
        if let Some(appearance) = callback.effects.place_item {
            let Some(facts) = map.facts.movement_item_facts(appearance) else {
                return refused();
            };
            let pos = if callback.effects.direct_use_area.is_some() {
                let Some(at) = runtime
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|p| native(p.position()))
                else {
                    return refused();
                };
                if !callback.admits_direct_use(Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                }) {
                    return UseDisposition::TooFar;
                }
                at
            } else {
                pos
            };
            if projection.is_some() || facts.pickupable || map.facts.house_tile(pos) {
                return refused();
            }
            let barricade = if let Some(entrance) = callback.effects.merchant_entrance {
                let at = tile(entrance);
                let Some(tree) = map.facts.movement_item_facts(EFFECTS.restored_tree) else {
                    return refused();
                };
                if tree.pickupable
                    || at == pos
                    || map.facts.house_tile(at)
                    || map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), at, false)
                {
                    return refused();
                }
                Some((at, tree))
            } else {
                None
            };
            projection = Some(crate::map::facts::QuestCallbackProjection::MerchantTrap {
                position: pos,
                entry: facts,
                barricade,
            });
        }
        let shared_until_save = callback
            .effects
            .startup_transform
            .is_some_and(|rule| rule.server_save);
        if !shared_until_save
            && let Some(appearance) = callback
                .item_on_target
                .as_ref()
                .and_then(|item| item.target_replacement)
        {
            let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
                return refused();
            };
            after = replacement;
        }
        let closes_source = callback
            .passages
            .iter()
            .any(|p| p.replacement_passable == Some(false));
        let closing_position = if closes_source {
            Some(pos)
        } else if let Some(crate::map::facts::QuestCallbackProjection::ItemCycle {
            position,
            create: Some(_),
            ..
        }) = &projection
        {
            Some(*position)
        } else {
            None
        };
        if let Some(position) = closing_position {
            let Some(at) = runtime
                .read_actor_position(actor)
                .ok()
                .and_then(|p| native(p.position()))
            else {
                return refused();
            };
            // The entering actor leaves in this same transaction. Still reject a
            // second occupant or a pending relocation into the restored stone.
            let occupied_at = if at == position && callback.effects.elemental_gate.is_some() {
                callback.teleport.map(tile).unwrap_or(at)
            } else {
                at
            };
            if oteryn_gameplay_dispatch_core::gameplay_transport::map_door::doorway_occupied(
                runtime,
                actor,
                occupied_at,
                position,
            ) {
                return UseDisposition::Occupied;
            }
        }
        let mut restored_trees = Vec::new();
        let mut passages = Vec::new();
        let mut replacements = Vec::new();
        if callback.effects.elemental_gate.is_some() {
            replacements.push((key, after, false));
        }
        if remove_source_with_presence {
            // Publish the removed target with the other passages and the portal.
            passages.push(key);
        }
        if callback.effects.startup_transform.is_some() && !shared_until_save {
            let Some(passable) = map.facts.timed_tile_replacement(after) else {
                return refused();
            };
            replacements.push((key, after, passable));
        }
        if let Some(name) = &callback.effects.passage_exit {
            let Some(exit) = self
                .host
                .callback_content()
                .iter()
                .find(|exit| exit.key == *name && exit.quest == callback.quest)
            else {
                return refused();
            };
            if self.ground_requirements_match(runtime, map, exit) {
                let Some(replacement) = super::linked_passages::portal(map, exit, lever_on) else {
                    return refused();
                };
                replacements.push(replacement);
            }
        }
        for passage_definition in &callback.passages {
            let passage = passage_definition;
            let p = tile(passage.position);
            if (close || passage_definition.replacement_passable == Some(false))
                && !tree_reset
                // Whoever stands there is moved off by `puzzle::publish`.
                && callback
                    .effects
                    .eject_players
                    .as_ref()
                    .is_none_or(|eject| !eject.contains(passage.position))
                && oteryn_gameplay_dispatch_core::gameplay_transport::map_door::doorway_occupied(
                    runtime,
                    actor,
                    native(runtime.read_actor_position(actor).map_or(
                        MovementLocalPosition {
                            x: 0,
                            y: 0,
                            floor: 0,
                        },
                        |s| s.position(),
                    ))
                    .unwrap_or(pos),
                    p,
                )
            {
                return UseDisposition::Occupied;
            }
            let Some(t) = map.overlay.base().tile(p.x, p.y, p.floor) else {
                return refused();
            };
            let candidates = t
                .ids()
                .iter()
                .zip(t.depths())
                .filter(|(_, d)| **d == 0)
                .enumerate()
                .filter_map(|(o, (id, _))| {
                    let ordinal = u8::try_from(o).ok()?;
                    let k = placement_key(p, ordinal)?;
                    let f = map.facts.base_entry(p, ordinal, *id)?;
                    ((f.appearance_id == passage.appearance
                        || passage.replacement == Some(f.appearance_id)
                        || passage.create_on_close == Some(f.appearance_id))
                        && !map.facts.house_tile(p)
                        && (!passage.if_present || !map.facts.base_hidden(k)))
                    .then_some(k)
                })
                .collect::<Vec<_>>();
            if candidates.is_empty() && passage.if_present {
                continue;
            }
            let [passage] = candidates.as_slice() else {
                return refused();
            };
            if let Some(appearance) = passage_definition.create_on_close {
                let Some(created) = map.facts.quest_callback_replacement(*passage, appearance)
                else {
                    return refused();
                };
                let Some((_, wall_ordinal)) = crate::map::view::placement_of(*passage) else {
                    return refused();
                };
                let remove = !close
                    && !map.facts.base_hidden(*passage)
                    && t.ids()
                        .iter()
                        .zip(t.depths())
                        .filter(|(_, d)| **d == 0)
                        .nth(usize::from(wall_ordinal))
                        .and_then(|(id, _)| map.facts.base_entry(p, wall_ordinal, *id))
                        .is_some_and(|f| f.appearance_id == passage_definition.appearance);
                if !remove && !close {
                    // Source line9-10 creates1025 without transforming lever2772.
                    after.appearance_id =
                        callback.lever.map_or(after.appearance_id, |pair| pair[0]);
                }
                return if map.facts.apply_quest_wall_cycle(
                    key,
                    expected_revision,
                    after,
                    *passage,
                    created,
                    remove,
                ) {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Exhausted
                };
            }
            // Crystal giant_smithhammer/lever.lua:7-14 handles every USE but
            // changes neither object in the two discordant source states.
            if callback.key == EFFECTS.smithhammer && map.facts.base_hidden(*passage) != close {
                return UseDisposition::Committed;
            }
            // Source asymmetric levers refuse to toggle if a remote passage is
            // already in the requested state. Check before any map/quest write.
            if passage_definition.require_state && map.facts.base_hidden(*passage) != close {
                return UseDisposition::NothingToUse;
            }
            if let Some(appearance) = passage_definition.replacement {
                let Some(facts) = map.facts.quest_callback_replacement(
                    *passage,
                    if close {
                        passage_definition.appearance
                    } else {
                        appearance
                    },
                ) else {
                    return refused();
                };
                replacements.push((
                    *passage,
                    facts,
                    passage_definition.replacement_passable.unwrap_or(!close),
                ));
            } else {
                if tree_reset && map.facts.base_hidden(*passage) {
                    restored_trees.push(p);
                }
                passages.push(*passage);
            }
        }
        projection = match crate::gameplay_transport::quest_callbacks::timed_passages::prepare(
            map,
            callback,
            (key, expected_revision),
            lifecycle_now,
            projection,
            &mut passages,
            &mut replacements,
        ) {
            Ok(projection) => projection,
            Err(result) => return result,
        };
        let passage_effect = super::passage_feedback::select(map, &callback.key, &passages);
        let projection_target = if remove_source_with_presence
            || matches!(
                callback.key.as_str(),
                crate::gameplay_transport::quest_callbacks::serpentine_lever::JOURNEY
                    | crate::gameplay_transport::quest_callbacks::serpentine_lever::SOURCE
            )
            || (matches!(&projection, Some(QuestCallbackProjection::Scene { .. }))
                && callback.lever.is_some())
            || crate::gameplay_transport::quest_callbacks::amphoras::is_strike(callback)
            || callback.effects.timed_item_placement.is_some()
            || callback.effects.source_appearance.is_some()
            || callback.effects.timed_item_placement.is_some()
            || callback.effects.weapon_destruction.is_some()
            || (callback.effects.direct_use_area.is_some() && callback.effects.place_item.is_some())
            || callback.effects.random_outcome.is_some()
        {
            Some(key)
        } else {
            match shared_projection_target(projection.as_ref(), key) {
                Ok(target) => target,
                Err(refusal) => return refusal,
            }
        };
        if let Some(target) = projection_target
            && !self
                .states
                .quest_callbacks
                .source_target_available(actor, session, &cause, key, target)
        {
            return UseDisposition::Exhausted;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                states,
                actor,
                session,
                self.owner_now(),
            );
        // The lowered N4 bindings preserve the exact Crystal mechanism source.
        // Its default teleportTo call uses FLAG_NOLIMIT and derives arrival facing.
        let yalahar_mechanism = callback
            .key
            .as_str()
            .strip_prefix(EFFECTS.mechanism_prefix)
            .and_then(|uid| uid.parse::<u16>().ok())
            .filter(|uid| {
                EFFECTS.public_travel.contains(uid)
                    || (EFFECTS.first_mechanism..=EFFECTS.last_mechanism).contains(uid)
            })
            .filter(|_| {
                callback.trigger == Trigger::Use
                    && callback.effects.teleport_departure_effect
                    && callback.remote_teleport.is_none()
                    && callback
                        .sources
                        .iter()
                        .any(|source| source.starts_with(EFFECTS.mechanism_source))
            });
        if blocked && callback.effects.requires_no_pz_lock {
            return UseDisposition::NotPossible;
        }
        if !self
            .states
            .quest_callbacks
            .endurance_permits((actor, session), callback)
        {
            return refused();
        }
        if let Some(source) = callback.effects.encounter_victory.as_deref()
            && !self.has_encounter_victory(
                runtime,
                callback,
                source,
                actor,
                session,
                expected.position(),
            )
        {
            return refused();
        }
        if !states
            .quest_combat_gates
            .allows(runtime, callback, self.owner_now().get() / 1_000)
        {
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return refused();
            };
            // A durable attempt admitted while the window was open must settle
            // even if its acknowledgment arrives after the window closes.
            let retry = records.get(&session).is_some_and(|pending| {
                pending.actor == actor
                    && pending.cause == cause
                    && pending.expected == expected
                    && pending.callback == callback.key
                    && pending.key == key
                    && pending.revision == expected_revision
                    && pending.context.is_some()
            });
            if !retry {
                if records
                    .get(&session)
                    .is_some_and(|pending| pending.context.is_none() && pending.cause == cause)
                {
                    records.remove(&session);
                }
                return refused();
            }
        }
        let mut destination = if close && callback.opening_only {
            None
        } else {
            callback.teleport
        };
        if let Some(rank) = &callback.effects.rank_destination {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return refused();
            };
            let Some(state) = sessions
                .get(&session)
                .and_then(|session| session.copy.as_ref())
            else {
                return refused();
            };
            if state
                .tracks()
                .get(&rank.track)
                .is_some_and(|value| *value >= rank.minimum)
            {
                destination = Some(rank.position);
            }
        }
        if let Some(target) = destination
            && callback.key.starts_with(EFFECTS.asura)
            && EFFECTS
                .door_suffixes
                .iter()
                .any(|suffix| callback.key.ends_with(*suffix))
            && let Some(at) = native(expected.position())
        {
            // The same authorized USE can cross in either direction.
            if target.x != pos.x && at.x == target.x {
                let Some(x) = pos
                    .x
                    .checked_add_signed(if target.x > pos.x { -1 } else { 1 })
                else {
                    return refused();
                };
                destination = Some(Position {
                    x,
                    y: pos.y,
                    floor: pos.floor,
                });
            } else if target.x == pos.x && at.y == target.y {
                let Some(y) = pos
                    .y
                    .checked_add_signed(if target.y > pos.y { -1 } else { 1 })
                else {
                    return refused();
                };
                destination = Some(Position {
                    x: pos.x,
                    y,
                    floor: pos.floor,
                });
            }
        }
        if callback.key == EFFECTS.library_door
            && let Some(landing) = destination
            && let Ok(arrival) = crate::map::floor::resolve_teleport_arrival(
                self.movement_cells(),
                crate::content::LogicalCell {
                    x: i32::from(landing.x),
                    y: i32::from(landing.y),
                    z: -i32::from(landing.floor),
                },
            )
        {
            let (Ok(x), Ok(y), Ok(floor)) = (
                u16::try_from(arrival.x),
                u16::try_from(arrival.y),
                i8::try_from(-arrival.z),
            ) else {
                return refused();
            };
            destination = Some(Position { x, y, floor });
        }
        if let Some(remote) = &callback.remote_teleport {
            let matched = remote.select_destination(|position, appearance| {
                visible_base_appearance(
                    map,
                    tile(position),
                    appearance,
                    callback.trigger == Trigger::Use,
                )
            });
            destination = matched.or(destination);
            if destination.is_none() {
                return UseDisposition::NothingToUse;
            }
        }
        let mut random_relocation = callback.effects.random_relocation;
        if random_relocation.is_some() && may_debit(callback) {
            let Ok(records) = self.states.quest_callbacks.records.lock() else {
                return refused();
            };
            if let Some(pending) = records.get(&session).filter(|p| p.context.is_some()) {
                // A receipt replay must project the same landing (or no landing)
                // that shared the original payment, even if occupancy changed.
                destination = match pending.paid_arrivals.as_slice() {
                    [] => None,
                    [arrival] => match arrival.destination() {
                        Some(to) => Some(to),
                        None => return refused(),
                    },
                    _ => return refused(),
                };
                random_relocation = None;
            }
        }
        let scene_moves = match self
            .host
            .prepare_quest_scene_moves(runtime, states, map, callback, close)
        {
            Ok(proof) => proof,
            Err(disposition) => {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("QUEST_SCENE_REFUSED prepare close={close} result={disposition:?}");
                return disposition;
            }
        };
        let scene_observations = scene_moves
            .as_ref()
            .map(|proof| proof.observations())
            .unwrap_or_default();
        use crate::foundation::MovementFacing;
        let facing = match callback.facing {
            None => None,
            Some(0) => Some(MovementFacing::North),
            Some(1) => Some(MovementFacing::East),
            Some(2) => Some(MovementFacing::South),
            Some(3) => Some(MovementFacing::West),
            Some(_) => return refused(),
        };
        use crate::map::floor::QuestTeleportPolicy;
        let default_policy = if callback.effects.scripted_teleport {
            QuestTeleportPolicy::Scripted
        } else {
            QuestTeleportPolicy::Strict
        };
        let mut teleport = if let Some(recipe) =
            oteryn_gameplay_quests::quest::carried_step::recipe(&callback.key)
        {
            let (Some(fence), QuestCause::Step(command), Some(native)) = (
                fence,
                cause,
                self.active_generation.and_then(|g| g.native_gameplay()),
            ) else {
                return refused();
            };
            let prepare = |to| {
                if ghost_swimming_blocked(runtime, map, actor, local(to)) {
                    return None;
                }
                crate::map::floor::prepare_quest_teleport_with_policy(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(to),
                    blocked,
                    &closed,
                    facing.or(callback
                        .effects
                        .facing
                        .map(crate::gameplay_transport::quest_callbacks::effects::facing)),
                    default_policy,
                )
                .ok()
            };
            let success = prepare(recipe.success);
            let missing = prepare(recipe.missing);
            let context = QuestWorldContext {
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_revision: format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                ),
                placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: expected.revision(),
                party: Vec::new(),
            };
            let context = if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                let pending = records.entry(session).or_insert(Pending {
                    actor,
                    session,
                    expected,
                    callback: callback.key.clone(),
                    key,
                    revision: expected_revision,
                    cause,
                    origin: None,
                    context: None,
                    paid_arrivals: Vec::new(),
                    flame: None,
                    gate_admitted: false,
                    ingress_settled: false,
                    nest_spawn: None,
                    participants: Vec::new(),
                    flame_effect_sent: false,
                    projection_target: None,
                    ground_actors: None,
                    selected_tool: None,
                    fenced_scene: None,
                });
                if !owns_reservation(pending) {
                    return UseDisposition::StaleState;
                }
                pending.context.get_or_insert(context).clone()
            } else {
                return refused();
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            // Reserve the same projection capacity before any physical debit.
            // The original post-prepare check below remains for ordinary callbacks.
            if !map
                .facts
                .quest_callback_capacity(key, expected_revision, callback.passages.len())
            {
                if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                    records.remove(&session);
                }
                return UseDisposition::Exhausted;
            }
            let operation = self.root.commit_carried_step(
                permit,
                self.character,
                self.holder,
                fence,
                command,
                native,
                crate::durability::quest_world_callback::carried_step::Request {
                    recipe: recipe.key.into(),
                    placement,
                    object_revision: expected_revision,
                    context,
                    success: success
                        .as_ref()
                        .and_then(|proof| self.paid_arrival(runtime, states, session, proof)),
                    missing_prepared: missing.is_some(),
                },
            );
            drop(guards.take());
            let result = operation.await;
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if !turn(fence).current(runtime, states, map) {
                return UseDisposition::StaleState;
            }
            if !self
                .states
                .quest_callbacks
                .records
                .lock()
                .is_ok_and(|records| records.get(&session).is_some_and(owns_reservation))
            {
                return UseDisposition::StaleState;
            }
            match result {
                Ok(Some(receipt)) => {
                    #[cfg(any(test, feature = "test-support"))]
                    if self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        return refused();
                    }
                    let selected = if receipt.consumed { success } else { missing };
                    let Some(selected) = selected else {
                        return UseDisposition::NotPossible;
                    };
                    Some(selected)
                }
                Ok(None) => {
                    if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                        records.remove(&session);
                    }
                    return refused();
                }
                Err(error) => {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("CARRIED_STEP commit error: {error:?}");
                    #[cfg(not(any(test, feature = "test-support")))]
                    let _ = error;
                    return refused();
                }
            }
        } else if let Some(rule) = random_relocation {
            const PURPOSE: &str = "quest.spike-lodestone.relocation";
            let Ok(draw) = random(PURPOSE, 0) else {
                return refused();
            };
            let refuse_threshold = 100 - i64::from(rule.chance_percent);
            if crate::spell::uniform_draw(draw, 1, 100) <= refuse_threshold {
                None
            } else {
                let coordinate = |index, minimum, maximum| {
                    random(PURPOSE, index)
                        .ok()
                        .map(|draw| crate::spell::uniform_draw(draw, minimum, maximum))
                };
                (0..u64::from(rule.attempts)).find_map(|attempt| {
                    let next = 1 + 3 * attempt;
                    let x = coordinate(next, rule.minimum.x.into(), rule.maximum.x.into())?;
                    let y = coordinate(next + 1, rule.minimum.y.into(), rule.maximum.y.into())?;
                    let floor = coordinate(
                        next + 2,
                        rule.minimum.floor.into(),
                        rule.maximum.floor.into(),
                    )?;
                    crate::map::floor::prepare_quest_teleport_with_policy(
                        runtime,
                        self.movement_cells(),
                        actor,
                        session,
                        expected,
                        local(Position {
                            x: x.try_into().ok()?,
                            y: y.try_into().ok()?,
                            floor: floor.try_into().ok()?,
                        }),
                        blocked,
                        &closed,
                        facing,
                        QuestTeleportPolicy::Strict,
                    )
                    .ok()
                })
            }
        } else {
            // Crystal movements_lava.lua:23-26 moves every winner onto one tile with
            // teleportTo, which ignores the players who already stand there.
            // It also moves a player onto the cell where a townsman stands. Another player or
            // a creature there still closes an ordinary landing, and so does a zone lock.
            let npc_landing = default_policy == QuestTeleportPolicy::Strict
                && !blocked
                && destination.is_some_and(|to| {
                    let stands = |npc: bool| {
                        runtime.current_bottom_actor_on_cell_matching(local(to), |other| {
                            other != actor && runtime.npc_key(other).is_some() == npc
                        })
                    };
                    matches!(stands(true), Ok(Some(_))) && matches!(stands(false), Ok(None))
                });
            let policy = if npc_landing
                || yalahar_mechanism.is_some()
                || matches!(
                    callback.effects.shared_trial,
                    Some(oteryn_gameplay_quests::quest::world_callbacks::SharedTrial::Exit { .. })
                ) {
                QuestTeleportPolicy::SourceNoLimit
            } else {
                default_policy
            };
            match destination {
                Some(to) if ghost_swimming_blocked(runtime, map, actor, local(to)) => {
                    return UseDisposition::NotPossible;
                }
                Some(to) => match crate::map::floor::prepare_quest_teleport_with_policy(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(to),
                    blocked,
                    &closed,
                    facing.or(callback
                        .effects
                        .facing
                        .map(crate::gameplay_transport::quest_callbacks::effects::facing)),
                    policy,
                ) {
                    Ok(proof) => Some(proof),
                    Err(error) => {
                        let from = expected.position();
                        let to = local(to);
                        // The typed movement error remains available here. The wire
                        // disposition is the existing world-object refusal.
                        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                            &format!(
                                "event=quest_teleport_refused callback={} source={},{},{} destination={},{},{} error={error:?}",
                                callback.key, from.x, from.y, from.floor, to.x, to.y, to.floor,
                            ),
                        );
                        return UseDisposition::NotPossible;
                    }
                },
                None => None,
            }
        };
        if !callback.is_read_only()
            && !map.facts.quest_callback_capacity(
                key,
                if source_flame {
                    map.facts.object_revision(key)
                } else {
                    expected_revision
                },
                if source_flame {
                    3
                } else if callback
                    .effects
                    .scene
                    .as_ref()
                    .is_some_and(|scene| scene.portable_output)
                    || callback.effects.place_item.is_some()
                    || callback.effects.loot_merchant
                    || (callback.effects.random_outcome.is_some() && projection.is_some())
                    || matches!(
                        &projection,
                        Some(crate::map::facts::QuestCallbackProjection::Scene {
                            source_reset: Some(_),
                            ..
                        })
                    )
                {
                    8
                } else {
                    callback.passages.len() + usize::from(remove_source_with_presence)
                },
            )
        {
            return UseDisposition::Exhausted;
        }
        let direct_placement = if callback.effects.direct_use_area.is_some()
            && callback.effects.place_item.is_some()
        {
            let Some(staged) = map.facts.stage_scene_close(
                key,
                expected_revision,
                after,
                &[],
                &[],
                projection.as_ref(),
            ) else {
                return UseDisposition::Exhausted;
            };
            Some(staged)
        } else {
            None
        };
        if oteryn_gameplay_quests::quest::shared_switches::recipe(&callback.key).is_some() {
            if expected_revision.checked_add(2).is_none()
                || !map.facts.quest_callback_capacity(key, expected_revision, 8)
            {
                return UseDisposition::Exhausted;
            }
            let (Some(fence), QuestCause::Use(command), Some(native)) = (
                fence,
                cause,
                self.active_generation.and_then(|g| g.native_gameplay()),
            ) else {
                return refused();
            };
            let context = QuestWorldContext {
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_revision: format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                ),
                placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: expected.revision(),
                party: Vec::new(),
            };
            let context = if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                let pending = records.entry(session).or_insert(Pending {
                    actor,
                    session,
                    expected,
                    callback: callback.key.clone(),
                    key,
                    revision: expected_revision,
                    cause,
                    origin: None,
                    context: None,
                    paid_arrivals: Vec::new(),
                    flame: None,
                    gate_admitted: false,
                    ingress_settled: false,
                    nest_spawn: None,
                    participants: Vec::new(),
                    flame_effect_sent: false,
                    projection_target: None,
                    ground_actors: None,
                    selected_tool: None,
                    fenced_scene: None,
                });
                if !owns_reservation(pending) {
                    return UseDisposition::StaleState;
                }
                pending.context.get_or_insert(context).clone()
            } else {
                return refused();
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let operation = self.root.activate_shared_switch(
                permit,
                self.character,
                self.holder,
                fence,
                command,
                native,
                {
                    #[allow(unused_mut)]
                    let mut request =
                        crate::durability::quest_world_callback::shared_switch::Request::new(
                            callback.key.clone(),
                            placement,
                            expected_revision,
                            context,
                        );
                    #[cfg(any(test, feature = "test-support"))]
                    if let Some(occurred) = self
                        .states
                        .quest_callbacks
                        .shared_switch_occurred_test
                        .lock()
                        .ok()
                        .and_then(|v| *v)
                    {
                        request = request.for_test_occurrence(occurred);
                    }
                    request
                },
            );
            drop(guards.take());
            let result = operation.await;
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if !turn(fence).current(runtime, states, map) {
                return UseDisposition::StaleState;
            }
            if !self
                .states
                .quest_callbacks
                .records
                .lock()
                .is_ok_and(|records| records.get(&session).is_some_and(owns_reservation))
            {
                return UseDisposition::StaleState;
            }
            match result {
                Ok(Some(receipt)) => {
                    // The response observation is current even on replay. Anchor after
                    // the RPC so transport latency cannot restore the lever early.
                    let remaining = receipt
                        .expires_at_unix_ms
                        .saturating_sub(receipt.observed_at_unix_ms)
                        .max(0);
                    let Some(due) = u64::try_from(remaining)
                        .ok()
                        .and_then(|ms| ms.checked_mul(1_000))
                        .and_then(|us| self.owner_now().get().checked_add(us))
                    else {
                        return refused();
                    };
                    projection = Some(crate::map::facts::QuestCallbackProjection::TimedTransform {
                        due,
                        restore: before,
                    });
                    #[cfg(any(test, feature = "test-support"))]
                    if self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        return refused();
                    }
                }
                Ok(None) => {
                    if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                        records.remove(&session);
                    }
                    return refused();
                }
                Err(error) => {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("SHARED_SWITCH commit error: {error:?}");
                    #[cfg(not(any(test, feature = "test-support")))]
                    let _ = error;
                    return refused();
                }
            }
        }
        if let Some(gate) = oteryn_gameplay_quests::quest::shared_switches::gate(&callback.key) {
            let Some(fence) = fence else {
                return refused();
            };
            let context = QuestWorldContext {
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_revision: format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                ),
                placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: expected.revision(),
                party: Vec::new(),
            };
            drop(guards.take());
            let admitted = self
                .admit_shared_switch_gate(
                    permit,
                    context,
                    actor,
                    session,
                    gate,
                    key,
                    expected_revision,
                    cause,
                    Some(fence),
                    expected,
                )
                .await;
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if !turn(fence).current(runtime, states, map) {
                return UseDisposition::StaleState;
            }
            let Some(admitted) = admitted else {
                return refused();
            };
            if matches!(admitted, crate::gameplay_transport::quest_callbacks::shared_gate::GateObservation::OpenUntil(due) if self.owner_now().get() >= due)
            {
                return refused();
            }
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return refused();
            };
            let Some(record) = records.get_mut(&session).filter(|p| owns_reservation(p)) else {
                return UseDisposition::StaleState;
            };
            if matches!(
                admitted,
                crate::gameplay_transport::quest_callbacks::shared_gate::GateObservation::Closed
            ) {
                records.remove(&session);
                return refused();
            }
            if gate.progress.is_some() {
                record.gate_admitted = true;
            } else {
                records.remove(&session);
            }
        }
        if stateless_observation_required(callback) {
            let Some(observed) = observed_world else {
                return refused();
            };
            if runtime.owner_fence().is_err()
                || observed.actor != actor
                || observed.session != session
                || observed.callback != callback.key
                || observed.key != key
                || observed.revision != expected_revision
                || observed.expected != expected
                || runtime.read_actor_position(actor) != Ok(observed.expected)
                || map.facts.object_revision(key) != expected_revision
                || !matches(map, callback, key)
                || observed.context.reset_epoch != self.reset_epoch
                || observed.context.map_revision
                    != crate::map::overlay::map_revision(map.overlay.base())
                || observed.context.placement_context.as_slice()
                    != runtime.content_pin().frame_binding_digest().as_slice()
                || observed.context.content_revision
                    != format!(
                        "sha256:{}",
                        hex(&runtime.content_pin().server_artifact_digest())
                    )
            {
                return UseDisposition::StaleState;
            }
        }
        if callback.is_read_only()
            && !read_only_gate.is_some_and(|gate| {
                gate.actor == actor
                    && gate.session == session
                    && gate.callback == callback.key
                    && runtime.read_actor_position(actor) == Ok(gate.expected)
            })
        {
            return refused();
        }
        if let Some(effect) = &callback.effects.shared_trial
            && let Some(result) = self.shared_trial_gate(
                runtime,
                states,
                map,
                (actor, session),
                key,
                effect,
                expected,
            )
        {
            return result;
        }
        let party = if let Some(party) = &callback.effects.party_transfer {
            if after.appearance_id != party.activation_appearance {
                return if map.facts.apply_quest_callback(
                    key,
                    expected_revision,
                    after,
                    &[],
                    &[],
                    close,
                    None,
                ) {
                    UseDisposition::Committed
                } else {
                    UseDisposition::StaleState
                };
            }
            match self.prepare_party_transfer(runtime, states, &closed, callback, session) {
                Ok(plan) => Some(plan),
                Err(refusal) if party.carried_admission.is_some() => return refusal,
                Err(refusal) => {
                    // Source toggles before validating the rite. Refusal changes
                    // only that appearance; no participant or offering changes.
                    return if map.facts.apply_quest_callback(
                        key,
                        expected_revision,
                        after,
                        &[],
                        &[],
                        close,
                        None,
                    ) {
                        refusal
                    } else {
                        UseDisposition::StaleState
                    };
                }
            }
        } else {
            None
        };
        let party_context = if let Some(plan) = &party {
            let Some(fence) = fence else {
                return refused();
            };
            // Read participant fences without holding the runtime and spell owners.
            drop(guards.take());
            let Some(fences) = self.party_fences(plan).await else {
                return refused();
            };
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if runtime.binding() != binding
                || runtime.content_pin().activation_sequence() != activation
                || !turn(fence).current(runtime, states, map)
            {
                return UseDisposition::StaleState;
            }
            let Some(context) = plan.context(self, session, callback, runtime, states, fences)
            else {
                return UseDisposition::StaleState;
            };
            context
        } else {
            Vec::new()
        };
        let publish_owner_effects = !close || callback.trigger == Trigger::StepOut;
        let condition = if let Some(effect) = callback
            .effects
            .condition
            .as_ref()
            .filter(|_| publish_owner_effects)
        {
            let Some(condition) = crate::gameplay_transport::quest_callbacks::condition::prepare(
                &callback.key,
                effect,
                self.active_generation
                    .and_then(|generation| generation.native_gameplay()),
                runtime.content_pin().server_artifact_digest(),
            ) else {
                return refused();
            };
            Some(condition)
        } else {
            None
        };
        let durable = callback.requires_durable_commit()
            && !callback.is_read_only()
            && !(close && callback.opening_only);
        let mut shared_room_kills = None;
        let recovering_ritual = callback.effects.shared_ritual.is_some()
            && self
                .states
                .quest_callbacks
                .records
                .lock()
                .is_ok_and(|pending| {
                    pending.get(&session).is_some_and(|record| {
                        record.cause == cause
                            && record.callback == callback.key
                            && record.context.is_some()
                    })
                });
        let shared_ritual = if callback.effects.shared_ritual.is_some() {
            match self.prepare_shared_ritual(
                runtime,
                actor,
                map,
                callback,
                key,
                expected_revision,
                cause,
            ) {
                Ok(plan) => Some(plan),
                Err(disposition) => {
                    if disposition == UseDisposition::Occupied
                        && let Some(message) = &callback.failure_message
                    {
                        self.states.chat.push_quest_feedback(session, message);
                    }
                    return disposition;
                }
            }
        } else {
            None
        };
        let wave = match self.prepare_callback_wave(runtime, map, actor, session, callback, cause) {
            Ok(wave) => wave,
            Err(disposition) => return disposition,
        };
        let mut fresh_effects = !durable;
        let mut committed_effect = None;
        let mut success_message = if !durable {
            callback.success_message.clone()
        } else {
            None
        };
        let shared_offering = callback.shared_encounter_offering().is_some();
        if shared_offering {
            let ready = self.prepare_encounter_offering(
                runtime,
                map,
                callback,
                key,
                expected_revision,
                session,
            );
            if ready != UseDisposition::Committed {
                return ready;
            }
        }
        let deploy = callback.effects.encounter_deployment.is_some();
        if durable && callback.effects.encounter.is_some() && !shared_offering && !deploy {
            if visit
                && (self.states.quest_callbacks.native_visit_occupied(runtime)
                    || !super::encounter::visit::admit(runtime, actor, callback))
            {
                return refused();
            }
            let preflight = self.execute_quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                true,
                cause,
                None,
                projection.as_ref(),
            );
            if preflight != UseDisposition::Committed {
                return preflight;
            }
        }
        let mut success_preface = None;
        let mut mead_blackout = None;
        if callback.effects.encounter.is_some() && callback.has_personal_state() && !durable {
            return refused();
        }
        let mut personal_reservation = if callback.effects.encounter.is_some()
            && callback.has_personal_state()
        {
            let (Some(fence), Some(definition)) = (
                fence,
                self.quest_catalogue
                    .as_ref()
                    .and_then(|catalogue| catalogue.definition_hash(&callback.quest)),
            ) else {
                return refused();
            };
            match self.states.quest_callbacks.personal.reserve(
                    runtime,
                    callback.encounter_reservation_key(),
                    oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::personal_encounter::Origin::new(
                        *fence.character_id.as_bytes(),
                        cause,
                        definition,
                        &callback.quest,
                        fence.expected_character_revision.get(),
                    ),
                ) {
                    Ok(reservation) => Some(reservation),
                    Err(disposition) => return disposition,
                }
        } else {
            None
        };
        if callback.effects.encounter.is_some() && callback.has_personal_state() && !deploy {
            let ready = self.preflight_personal_quest_encounter(
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                cause,
                projection.as_ref(),
            );
            if ready != UseDisposition::Committed {
                return ready;
            }
        }
        // A scene without personal state has no receipt to fence. It publishes
        // through the ordinary shared map path below.
        let fenced_scene = if callback.has_fenced_scene() && callback.requires_durable_commit() {
            if !durable
                || close
                || !passages.is_empty()
                || !replacements.is_empty()
                || (teleport.is_some()
                    && scene_observations
                        .iter()
                        .any(|(moving, _, _)| *moving == actor))
            {
                return refused();
            }
            if let Some(proof) = scene_moves.as_ref()
                && runtime
                    .stage_source_scene_relocations(proof.clone())
                    .is_err()
            {
                return refused();
            }
            let held = self
                .states
                .quest_callbacks
                .records
                .lock()
                .ok()
                .and_then(|records| {
                    records
                        .get(&session)
                        .filter(|record| record.cause == cause && record.callback == callback.key)
                        .and_then(|record| record.fenced_scene.clone())
                });
            let reservation = match held {
                Some(held) => held,
                None => {
                    let Some(scene) = map.facts.stage_fenced_scene(
                        key,
                        expected_revision,
                        after,
                        projection.as_ref(),
                    ) else {
                        return UseDisposition::Exhausted;
                    };
                    std::sync::Arc::new(std::sync::Mutex::new(Some(scene)))
                }
            };
            Some(reservation)
        } else {
            None
        };
        let coffin = VampireCoffinKind::for_callback(&callback.key);
        let mut recover_ordinary_coffin = false;
        let offering_fields = if let Some(field) = callback.effects.offering_field {
            if !durable || close {
                return refused();
            }
            let Some(batch) = map.facts.reserve_offering_fields(
                callback.offerings.iter().map(|item| tile(item.position)),
                field.appearance,
            ) else {
                return refused();
            };
            Some((batch, u64::from(field.lifetime_ms) * 1_000))
        } else {
            None
        };
        let ground_conversion = if !close
            && callback
                .effects
                .scene
                .as_ref()
                .is_some_and(|scene| scene.ground_conversion)
        {
            let Some(scene) = map.facts.stage_scene(
                key,
                expected_revision,
                after,
                &passages,
                &replacements,
                projection.as_ref(),
                close,
            ) else {
                return refused();
            };
            Some(scene)
        } else {
            None
        };
        let paid_scene = if callback.key
            == crate::gameplay_transport::quest_callbacks::paid_projection::DREAD_LORD_SCROLL
            && !callback
                .effects
                .scene
                .as_ref()
                .is_some_and(|scene| scene.portable_output)
        {
            let (QuestCause::Use(payment), Some(projection), Some(delay)) =
                (cause, projection.as_mut(), callback.effects.reset_after_ms)
            else {
                return refused();
            };
            if !durable
                || close
                || scene_moves.is_some()
                || !passages.is_empty()
                || !replacements.is_empty()
            {
                return refused();
            }
            let QuestCallbackProjection::Scene { mutations, .. } = projection else {
                return refused();
            };
            let [
                crate::map::facts::QuestSceneMutation::Create {
                    payment: identity,
                    passable: true,
                    ..
                },
            ] = mutations.as_mut_slice()
            else {
                return refused();
            };
            *identity = Some(payment);
            let Some(scene) =
                map.facts
                    .stage_timed_scene_creation(key, expected_revision, after, projection)
            else {
                return refused();
            };
            Some((scene, u64::from(delay) * 1_000))
        } else {
            None
        };
        let timed_placement = if let Some(placement) = callback.effects.timed_item_placement {
            if !durable
                || close
                || projection.is_some()
                || !passages.is_empty()
                || !replacements.is_empty()
            {
                return refused();
            }
            let Some(staged) = map.facts.stage_timed_item_placement(
                key,
                expected_revision,
                after,
                placement.appearance,
            ) else {
                return refused();
            };
            Some((staged, u64::from(placement.lifetime_ms) * 1_000))
        } else {
            None
        };
        let mut nest_spawn = None;
        let transient = if callback.effects.transient_spawn.is_some() {
            let source = Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            };
            match self.prepare_transient_spawn(runtime, map, callback, source) {
                Ok(prepared) => Some(prepared),
                Err(refusal) => return refusal,
            }
        } else {
            None
        };
        let source_transform = if callback.effects.source_appearance.is_some() {
            if !durable
                || close
                || projection.is_some()
                || !passages.is_empty()
                || !replacements.is_empty()
                || scene_moves.is_some()
            {
                return refused();
            }
            let Some(reserved) = map
                .facts
                .reserve_source_boss_lever(key, expected_revision, after)
            else {
                return refused();
            };
            Some(reserved)
        } else {
            None
        };
        let mut deployment = None;
        if durable {
            let (Some(fence), Some(slot), Some(catalogue)) =
                (fence, slot, self.quest_catalogue.as_ref())
            else {
                return refused();
            };
            let paid_arrivals = if !may_debit(callback) {
                Vec::new()
            } else if let Some(plan) = &party {
                let Some(arrivals) = plan.paid_arrivals(self, runtime, states) else {
                    return refused();
                };
                arrivals
            } else if let Some(proof) = &teleport {
                let Some(arrival) = self.paid_arrival(runtime, states, session, proof) else {
                    return refused();
                };
                vec![arrival]
            } else {
                Vec::new()
            };
            let context = QuestWorldContext {
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_revision: format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                ),
                placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: expected.revision(),
                party: party_context,
            };
            if callback.key
                == crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS
                    .lure_ratha
                && !crate::gameplay_transport::quest_callbacks::cook_quest::ratha_present(
                    &self.states.quest_callbacks.personal,
                    runtime,
                    fence,
                    session,
                )
            {
                return refused();
            }
            let mut ground_actor_turn = if callback.key
                == crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS
                    .fire_catapult
            {
                let QuestCause::Use(command) = cause else {
                    return refused();
                };
                let Some(rival) = crate::gameplay_transport::quest_callbacks::cook_quest::rival_for(
                    &self.states.quest_callbacks.personal,
                    runtime,
                    callback,
                    fence,
                    session,
                ) else {
                    return refused();
                };
                let Some(turn) = self.reserve_ground_actors(
                    runtime,
                    actor,
                    command,
                    fence,
                    callback,
                    vec![rival],
                ) else {
                    return refused();
                };
                Some(turn)
            } else if callback.key == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY {
                let QuestCause::Use(command) = cause else {
                    return refused();
                };
                let Some(turn) = self.reserve_tomb_entry(runtime, actor, command, fence, callback)
                else {
                    return refused();
                };
                Some(turn)
            } else {
                None
            };
            let context = if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                let recovering_offering = shared_offering
                    && pending
                        .get(&session)
                        .is_some_and(|record| record.cause == cause && record.context.is_some());
                let record = pending.entry(session).or_insert(Pending {
                    actor,
                    session,
                    expected,
                    callback: callback.key.clone(),
                    key,
                    revision: expected_revision,
                    cause,
                    origin: None,
                    context: None,
                    paid_arrivals: Vec::new(),
                    flame: None,
                    gate_admitted: false,
                    ingress_settled: false,
                    nest_spawn: None,
                    participants: party.as_ref().map_or_else(Vec::new, |plan| plan.sessions()),
                    flame_effect_sent: false,
                    projection_target: None,
                    ground_actors: None,
                    selected_tool: None,
                    fenced_scene: None,
                });
                if let Some(actors) = ground_actor_turn.as_ref().and_then(|turn| turn.affected()) {
                    if record
                        .ground_actors
                        .as_ref()
                        .is_some_and(|original| original.actors != actors)
                    {
                        pending.remove(&session);
                        drop(pending);
                        self.schedule_quest_refresh(session);
                        return UseDisposition::StaleState;
                    }
                    record
                        .ground_actors
                        .get_or_insert_with(|| oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::definition_target::PendingGroundActors::new(actors));
                }
                if !owns_reservation(record) {
                    return UseDisposition::StaleState;
                }
                record.projection_target = projection_target;
                record.fenced_scene.clone_from(&fenced_scene);
                // The tool is bound with the first durable context. A replay keeps
                // that exact binding instead of the replaying caller's tool.
                if record.context.is_none() {
                    if callback.key.starts_with(EFFECTS.nest)
                        && let QuestCause::Use(command) = cause
                    {
                        use std::hash::BuildHasher;
                        use std::hash::RandomState;
                        static DRAW: OnceLock<RandomState> = OnceLock::new();
                        let draw = 1
                            + (DRAW.get_or_init(RandomState::new).hash_one((command, key)) % 100)
                                as u8;
                        #[cfg(any(test, feature = "test-support"))]
                        let draw = match self
                            .states
                            .quest_callbacks
                            .nest_draw
                            .swap(0, std::sync::atomic::Ordering::AcqRel)
                        {
                            0 => draw,
                            forced => forced,
                        };
                        record.nest_spawn = nest_creature(draw);
                    }
                    record.selected_tool = selected_tool.cloned();
                    record.paid_arrivals = paid_arrivals;
                }
                nest_spawn = record.nest_spawn;
                (
                    // A retained context ties this publication to an earlier attempt of the same USE or STEP.
                    record.context.is_some(),
                    record.context.get_or_insert(context).clone(),
                    record.selected_tool.clone(),
                    record.paid_arrivals.clone(),
                    recovering_offering,
                    record.ground_actors.clone(),
                )
            } else {
                return refused();
            };
            let (
                resuming_publication,
                context,
                selected_tool,
                paid_arrivals,
                recovering_offering,
                ground_actors,
            ) = context;
            let context = if let Some((source, intent)) = selected_tool {
                let projected =
                    crate::durability::quest_world_callback::projected_barrier::is_hit(callback)
                        || oteryn_gameplay_quests::quest::world_callbacks::timira_water::is_sparkle_callback(callback)
                        || callback.key
                            == oteryn_gameplay_quests::quest::shards_laboratory::MAGNOLIA_ROPE
                        || oteryn_gameplay_items::event_planting::world_change_item_source(key)
                            .is_some_and(|(appearance, x, y, z)| {
                                let floor = -(z as i8);
                                callback.is_world_change_station(
                                    oteryn_gameplay_quests::quest::world_callbacks::Position { x, y, floor },
                                    appearance,
                                )
                            });
                let matched = if projected {
                    context.with_selected_projected_tool(source, intent, key)
                } else {
                    context.with_selected_tool(source, intent)
                };
                let Some(context) = matched else {
                    if !resuming_publication
                        && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
                    {
                        pending.remove(&session);
                    }
                    return refused();
                };
                context
            } else {
                context.into()
            };
            let context = if let Some(turn) = timira_group {
                let admission = turn.admission();
                context.with_timira_group(
                    *admission.game_session_id().as_bytes(),
                    admission.command_id().get(),
                )
            } else {
                context
            };
            let mut context = context;
            if oteryn_gameplay_quests::quest::make_believe::phosphorus_encounter(callback)
                && let QuestCause::Use(command) = cause
            {
                let Ok(selections) = self.states.quest_callbacks.phosphorus_selections.lock()
                else {
                    return refused();
                };
                if let Some(selection) = selections.get(&command) {
                    context = context.with_phosphorus(selection.clone());
                }
            }
            if callback.effects.floor_reward_at_actor {
                let Some(position) = native(expected.position()) else {
                    return refused();
                };
                context = context.with_floor_reward_position(Position {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                });
            }
            if callback
                .effects
                .scene
                .as_ref()
                .is_some_and(|scene| scene.ground_conversion && scene.retry_transfers.is_some())
                && let [offering] = callback.offerings.as_slice()
            {
                let Some(items) = map.facts.scene_deliveries(tile(offering.position)) else {
                    return refused();
                };
                context = context.with_scene_inputs(items);
            }
            let context = context.with_paid_arrivals(paid_arrivals);
            let reward_weights = self
                .active_generation
                .and_then(|g| g.native_gameplay())
                .map(|native| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                        .for_admission(&self.0)
                });
            let needs_disguise = callback.effects.requires_item_disguise.is_some()
                || callback.key == oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL;
            let condition_proof = if needs_disguise {
                let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                    return refused();
                };
                let Some(current) = states.get(runtime, actor, session) else {
                    return refused();
                };
                let Some(proof) = crate::durability::reward_claim_mint::QuestActorConditionProof::read_world_current(
                    runtime, actor, fence, cause, &callback.key, native, current.owned_conditions(), self.owner_now().get(),
                ) else { return refused(); };
                Some(proof)
            } else {
                None
            };
            let reward_admission = if callback.has_item_reward() || needs_disguise {
                self.active_generation
                    .and_then(|g| g.native_gameplay())
                    .zip(reward_weights.as_ref())
                    .map(|(native, weights)| {
                        crate::durability::reward_claim_mint::QuestRewardAdmission {
                            selected_fish: None,
                            actor_conditions: condition_proof.as_ref(),
                            carried_use: None,
                            creature_use: None,
                            peer_use: None,

                            native,
                            weights,
                            fee_payment: None,
                        }
                    })
            } else {
                None
            };
            let flame =
                if oteryn_gameplay_quests::quest::rotten_blood::flames::by_key(&callback.key)
                    .is_some()
                {
                    let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                        return refused();
                    };
                    let Some(record) = records.get_mut(&session) else {
                        return refused();
                    };
                    if record.flame.is_none() {
                        record.flame =
                            crate::gameplay_transport::quest_callbacks::rotten_flame::qualify(
                                self,
                                runtime,
                                actor,
                                cause,
                                (*context).clone(),
                                map,
                                key,
                                expected_revision,
                            );
                    }
                    let Some(input) = record.flame.clone() else {
                        return refused();
                    };
                    Some(input)
                } else {
                    None
                };
            deployment = if deploy {
                let target = match projection.as_ref() {
                    Some(QuestCallbackProjection::TimedTargetTransform {
                        key,
                        expected,
                        after,
                        ..
                    }) => Some((*key, *expected, *after)),
                    None => None,
                    _ => return refused(),
                };
                let Some(objects) = map
                    .facts
                    .reserve_encounter_objects((key, expected_revision, after), target)
                else {
                    self.states
                        .quest_callbacks
                        .release_unstaged_encounter(session);
                    return refused();
                };
                let Some(reservation) = personal_reservation.as_mut() else {
                    return refused();
                };
                let native = match self.reserve_encounter_deployment(
                    runtime,
                    states,
                    actor,
                    session,
                    map,
                    callback,
                    key,
                    expected_revision,
                    after,
                    cause,
                    reservation,
                ) {
                    Ok(native) => native,
                    Err(disposition) => {
                        self.states
                            .quest_callbacks
                            .release_unstaged_encounter(session);
                        return disposition;
                    }
                };
                let Ok(mut pending) = self.states.quest_callbacks.records.lock() else {
                    return refused();
                };
                let Some(record) = pending.get_mut(&session) else {
                    return refused();
                };
                let participants = native.participant_sessions(session);
                if !record.participants.is_empty() && record.participants != participants {
                    return refused();
                }
                record.participants = participants;
                Some((native, objects))
            } else {
                None
            };
            // Pending retains the exact source and receipt so the Character
            // commit can run without the Channel guards.
            if let (Some(guard), Some(ground_actors)) = (&mut ground_actor_turn, &ground_actors)
                && !ground_actors.retain(guard)
            {
                return refused();
            }
            drop(guards.take());
            #[cfg(any(test, feature = "test-support"))]
            if matches!(
                callback.key.as_str(),
                "oteryn:quest-callback/rookie-stone-pile-1"
                    | "oteryn:quest-callback/qc-twenty-miles-pile-1"
                    | "oteryn:quest-callback/qc-twenty-miles-hoard-1"
                    | "oteryn:quest-callback/authored-top-of-the-city-dig"
                    | oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY
            ) && let Some(pause) = self
                .states
                .quest_callbacks
                .before_commit
                .lock()
                .ok()
                .and_then(|mut pause| pause.take())
            {
                pause.0.notify_one();
                pause.1.notified().await;
            }
            let outcome = if let Some(input) = &flame {
                slot.commit_rotten_flame_use(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                    input.clone(),
                    std::sync::Arc::clone(catalogue),
                    permit,
                )
                .await
            } else {
                slot.commit_world_callback_with_items_selected(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                    QuestTransitionRequest {
                        transition_key: callback.key.clone(),
                        cause,
                    },
                    std::sync::Arc::clone(catalogue),
                    permit,
                    context,
                    self.active_generation
                        .and_then(|generation| generation.native_gameplay()),
                    reward_admission,
                    &self.premium_coordinator,
                )
                .await
            };
            let legacy_claimed = if callback.key == world_callbacks::OUTFOX_CACHE
                && matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Refused(
                        oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch
                    ))
                )
                && let Ok(Some(claim)) = world_callbacks::legacy_world_claim(callback)
            {
                self.root
                    .reward_claim_is_claimed(
                        self.character,
                        self.holder,
                        fence.item_fence(),
                        claim.key.clone(),
                    )
                    .await
                    .is_ok_and(|claimed| claimed)
            } else {
                false
            };
            // Without a runtime combat lease, settlement must still belong to
            // the same durable character fence after the database round trip.
            let durable_fence_current = lease.is_some()
                || self
                    .current_quest_fence(session)
                    .await
                    .ok()
                    .flatten()
                    .is_some_and(|current| current.item_fence() == fence.item_fence());
            #[cfg(any(test, feature = "test-support"))]
            if callback.key == "oteryn:quest-callback/rookie-stone-pile-1" {
                let _ = crate::gameplay_transport::quest_callbacks::ROOKIE_SNAPSHOT_WAIT
                    .try_with(|ready| ready.notify_one());
            }
            let kill_queue = self.states.attack.lock().await.kills().clone();
            if callback.key == crate::gameplay_transport::quest_callbacks::timira::FIGHT
                && shared_entry.is_some()
            {
                shared_room_kills = Some(kill_queue.clone());
            }
            *guards = Some(self.lock_callback_guards().await);
            let Some((current_runtime, current_states)) = guards.as_mut() else {
                return refused();
            };
            (runtime, states) = (&mut **current_runtime, &mut **current_states);
            if let Some(turn) = timira_group
                && matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_))
                )
            {
                crate::gameplay_transport::quest_callbacks::timira_bonus::group_settle(
                    &self.states.quest_callbacks.timira_bonus,
                    runtime,
                    map,
                    turn,
                    (actor, session),
                    cause,
                );
            }
            if let Some(ground_actors) = &ground_actors {
                #[cfg(any(test, feature = "test-support"))]
                if matches!(&outcome, Ok(QuestTransitionOutcome::Committed(_)))
                    && self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return refused();
                }
                if matches!(&outcome, Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) {
                    return refused();
                }
                if callback.key
                    == crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS
                        .fire_catapult
                {
                    let committed = matches!(
                        &outcome,
                        Ok(QuestTransitionOutcome::Committed(_)
                            | QuestTransitionOutcome::AlreadyCommitted(_))
                    );
                    if !crate::gameplay_transport::quest_callbacks::cook_quest::settle(
                        runtime,
                        ground_actors,
                        committed,
                    ) {
                        return UseDisposition::StaleState;
                    }
                } else {
                    ground_actors.release(runtime);
                }
            }
            {
                let current_actor = runtime.owner_fence().is_ok()
                    && runtime.binding().runtime_scope() == fence.runtime_scope
                    && runtime.binding().scope_generation() == fence.scope_ownership_generation
                    && (runtime
                        .bound_attacker_lease(actor, session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                && lease.generation() == fence.character_lease_generation
                        })
                        || (ground_actors.is_none()
                            && lease.is_none()
                            && durable_fence_current
                            && turn(fence).lease_current(runtime)))
                    && runtime.read_actor_position(actor) == Ok(expected)
                    && runtime
                        .player_control_facts(actor, session)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                    && !states.is_dead(actor)
                    && states.spell_idle(runtime, actor, session);
                if !current_actor
                    || map.facts.object_revision(key) != accepted_revision
                    || (accepted_revision == expected_revision
                        && !matches(map, source_callback, key))
                {
                    let disposition = match &outcome {
                        Ok(QuestTransitionOutcome::Committed(receipt)
                            | QuestTransitionOutcome::AlreadyCommitted(receipt)) => {
                            self.apply_committed_quest_copy(
                                session, matches!(outcome, Ok(QuestTransitionOutcome::Committed(_))), receipt,
                            );
                            self.states.loop_ground.invalidate();
                            self.schedule_quest_refresh(session);
                            // Keep the original USE recoverable across disconnect before
                            // retiring its obsolete Channel projection.
                            if let QuestCause::Use(command) = cause
                                && self.states.command_ingress
                                    .complete_item_use(command, UseDisposition::Committed)
                                    .is_none()
                            {
                                return refused();
                            }
                            UseDisposition::Committed
                        }
                        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(_)) => {
                            return refused();
                        }
                        _ => UseDisposition::StaleState,
                    };
                    if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                        records.remove(&session);
                    }
                    return disposition;
                }
            }
            let reserved = self
                .states
                .quest_callbacks
                .records
                .lock()
                .is_ok_and(|records| records.get(&session).is_some_and(owns_reservation));
            if !reserved
                || runtime.owner_fence().is_err()
                || runtime.read_actor_position(actor) != Ok(expected)
                || map.facts.object_revision(key) != accepted_revision
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || !durable_fence_current
                || !turn(fence).lease_current(runtime)
                || runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                // Preserve the original reservation and receipt identity for reconciliation.
                return UseDisposition::StaleState;
            }
            if let Some(stage_refused) = stage_refused {
                *stage_refused = matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Refused(
                        oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch
                    ))
                );
            }
            if callback.key == oteryn_gameplay_quests::quest::dreamer_carrot::KEY
                && matches!(&outcome,Ok(QuestTransitionOutcome::Refused(
                    oteryn_gameplay_quests::quest::QuestRefusal::SourceOfferingMissing
                    | oteryn_gameplay_quests::quest::QuestRefusal::SourceOfferingPremiumRequired)))
            {
                if matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Refused(
                        oteryn_gameplay_quests::quest::QuestRefusal::SourceOfferingPremiumRequired
                    ))
                ) {
                    self.states.chat.publish_quest_speech(
                        runtime,
                        actor,
                        session,
                        oteryn_gameplay_quests::quest::dreamer_carrot::PREMIUM_SPEECH,
                    );
                }
                if let Ok(mut refusal) = self.states.quest_callbacks.carrot_refusal.lock() {
                    *refusal = Some((actor, session, expected));
                }
            }
            let fresh = matches!(&outcome, Ok(QuestTransitionOutcome::Committed(_)));
            if callback.has_item_reward()
                && matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_))
                )
            {
                self.states.loop_ground.invalidate();
            }

            #[cfg(any(test, feature = "test-support"))]
            if !matches!(
                &outcome,
                Ok(QuestTransitionOutcome::Committed(_)
                    | QuestTransitionOutcome::AlreadyCommitted(_))
            ) {
                eprintln!(
                    "QUEST_CALLBACK commit refused key={} outcome={outcome:?}",
                    callback.key
                );
            }
            match outcome {
                Ok(
                    QuestTransitionOutcome::Committed(ref committed)
                    | QuestTransitionOutcome::AlreadyCommitted(ref committed),
                ) => {
                    if let Some(plan) = shared_ritual {
                        if fresh || recovering_ritual {
                            self.publish_shared_ritual(states, plan);
                        }
                        self.apply_committed_quest_copy(session, fresh, committed);
                        self.states.loop_ground.invalidate();
                        self.schedule_quest_refresh(session);
                        if (fresh || recovering_ritual)
                            && let (Some(ritual), QuestCause::Use(command)) = (&callback.effects.shared_ritual, cause) {
                            let seed = world_callbacks::SharedRitual::seed(
                                actor.placement_identity(), command.game_session_id().as_bytes(), command.command_id().get(),
                            );
                            let message = if ritual.consumes(&seed) { &ritual.consumed_message } else { &ritual.retained_message };
                            self.states.chat.publish_quest_speech(runtime, actor, session, message);
                        }
                        if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                            records.remove(&session);
                        }
                        return UseDisposition::Committed;
                    }
                    fresh_effects = fresh || resuming_publication;
                    if fresh_effects && let Some((batch, lifetime)) = offering_fields {
                        batch.publish(self.owner_now().get().saturating_add(lifetime));
                        states.owner_wake.notify_one();
                    }
                    if fresh && let Some(prepared) = transient {
                        self.publish_transient_spawn(runtime, states, map, callback, prepared);
                    }
                    if fresh_effects {
                        committed_effect = callback.committed_effect(&committed.changes);
                        success_message = committed.hoard_reward.as_deref().and_then(crate::gameplay_transport::quest_callbacks::committed_copy::hoard_message)
                            .or_else(|| committed.reward_roll
                                .and_then(|ticket| callback.effects.reward_draw.as_ref()?.outcome(ticket))
                                .map(|entry| entry.message.clone()))
                            .or_else(|| callback.committed_message(&committed.changes).map(str::to_owned));
                        if let Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::CitadelCrystals { interaction }) = callback.native_rule {
                            success_message = interaction.message(&committed.changes);
                        }
                        // Crystal action_mead.lua:8-11 says both lines on the winning sip.
                        if callback.native_rule == Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::BarbarianMead)
                            && committed.changes.iter().any(|change|
                                change.track == oteryn_gameplay_quests::quest::barbarian_mead::TRACKS[0]
                                    && change.before == MEAD.drinking && change.after == MEAD.passed)
                        {
                            success_preface = Some(EFFECTS.mead_reply);
                        }
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    if self.states.quest_callbacks.interrupt_after_commit.swap(false, std::sync::atomic::Ordering::AcqRel) {
                        return refused();
                    }
                    if fresh_effects
                        && callback.native_rule == Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::BarbarianMead)
                        && let QuestCause::Use(command) = cause {
                        mead_blackout = Some((command, committed.changes.clone()));
                    }
                    if fresh_effects && let Some(spawn) = &callback.effects.actor_relative_spawn {
                        self.spawn_relative_quest_creature(runtime, map, actor, spawn);
                    }
                    // A use whose answer was lost still owes its creatures: the retained command is
                    // published once, by the pass that resumes it.
                    if fresh_effects && let QuestCause::Use(command) = cause {
                        self.spawn_quest_ambush(runtime, map, actor, command, &callback.effects.ambush);
                    }
                    if fresh_effects
                        && let Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::MakeBelieveGong { interaction }) = callback.native_rule
                        && let Some(pattern) = interaction.commit_pattern(&committed.changes)
                    {
                        self.start_recifar_gong(runtime, states, actor, session, pattern);
                    }
                    self.apply_committed_quest_copy(session, fresh, committed);
                    if fresh && let Some(chance) = &callback.effects.reward_chance {
                        let (speech, effect) = chance.feedback(&committed.changes);
                        self.states.chat.publish_quest_speech(runtime, actor, session, speech);
                        if let Some(at) = native(expected.position()) {
                            map.facts.emit_movement_effect(at, effect);
                        }
                    }
                    if shared_offering {
                        if fresh || recovering_offering {
                            self.publish_encounter_offering(runtime, map, key, expected_revision, &states.owner_wake);
                        }
                        if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                            pending.remove(&session);
                        }
                        return UseDisposition::Committed;
                    }
                    if callback.effects.encounter.is_some()
                        && !deploy
                        && !self.refresh_grizzly_kill_snapshot_in_turn(runtime, session)
                    {
                        self.schedule_quest_refresh(session);
                        return refused();
                    }
                    if callback.effects.encounter.is_none() {
                        self.refresh_grizzly_kill_snapshot_in_runtime(runtime, session, &kill_queue);
                    }
                    // The scheduled refresh publishes objective eligibility for the tomb.
                    if ground_actor_turn.is_none() {
                        self.refresh_native_objective_snapshot_in_runtime(runtime, session, &kill_queue);
                    }
                    self.states.loop_ground.invalidate();
                    self.schedule_quest_refresh(session);
                }
                Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(ref error)) => {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("quest callback {} unavailable: {error:?}", callback.key);
                    crate::gameplay_transport::quest_callbacks::refusal::note_unavailable(
                        error,
                        matches!(cause, QuestCause::Step(_)),
                    );
                    // A storage error can hide a committed receipt; reconcile its original cause.
                    return refused();
                }
                Ok(QuestTransitionOutcome::Refused(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch))
                    if flame.as_ref().and_then(|input|input.no_change()).is_some() => {
                    if flame.as_ref().and_then(|input|input.no_change())==Some(crate::durability::quest_state::rotten_flame::FlameNoChange::AlreadyActive){
                        self.states.chat.push_quest_feedback(session,EFFECTS.flame_reply);
                    }
                    if let Ok(mut pending)=self.states.quest_callbacks.records.lock(){pending.remove(&session);}
                    return UseDisposition::Committed;
                }
                Ok(QuestTransitionOutcome::Refused(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch))
                    if coffin == Some(VampireCoffinKind::Ordinary) =>
                {
                    // The original transition stays stage-8 only. A separate
                    // fenced delivery may still find its undelivered encounter.
                    recover_ordinary_coffin = true;
                }
                ended => {
                    crate::gameplay_transport::quest_callbacks::refusal::note_unpaid(&ended);
                    if oteryn_gameplay_quests::quest::death_objectives::load().is_ok_and(|objectives|
                        objectives.iter().any(|objective| objective.quest == callback.quest && objective.guardian.is_some()))
                    {
                        self.schedule_quest_refresh(session);
                    }
                    if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                        pending.remove(&session);
                    }
                    if legacy_claimed {
                        return UseDisposition::NothingToUse;
                    }
                    // Returning STEP callbacks emit their refusal after restoring
                    // the origin in refuse_quest_step. Only one owner emits it.
                    if let Ok(QuestTransitionOutcome::Refused(reason)) = &ended
                        && let Some(text) = oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::chest_feedback::refusal(&callback.key, reason)
                    {
                        self.states.chat.push_quest_feedback(session, text);
                    } else if (callback.trigger != Trigger::StepIn || !callback.return_on_failure)
                        && let Some(message) = &callback.failure_message
                    {
                        self.states.chat.push_quest_feedback(session, message);
                    }
                    if party.is_some() && callback.effects.party_transfer.as_ref()
                        .is_some_and(|transfer| transfer.carried_admission.is_none())
                    {
                        // The source lever still flips on a missing sacrifice.
                        map.facts.apply_quest_callback(key, expected_revision, after, &[], &[], close, None);
                    }
                    return refused();
                }
            }
        }
        if let Some(plan) = party {
            return self.commit_party_transfer(
                runtime,
                states,
                map,
                plan,
                key,
                expected_revision,
                after,
                close,
                session,
                optional_pvp,
            );
        }
        if !close
            && let Some(lever) =
                crate::gameplay_transport::quest_callbacks::court_warlock::source_boss_lever(
                    callback,
                )
        {
            let Some(use_plan) = source_boss_use else {
                return refused();
            };
            *use_plan = Some((after, lever));
            return UseDisposition::Committed;
        }
        if let Some((reserved, objects)) = deployment.take() {
            #[cfg(any(test, feature = "test-support"))]
            if self
                .states
                .quest_callbacks
                .interrupt_after_commit
                .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                return refused();
            }
            let disposition = self.publish_reserved_encounter(
                reserved,
                runtime,
                states,
                actor,
                session,
                map,
                callback,
                key,
                expected_revision,
                after,
                cause,
                objects,
                personal_reservation.as_mut(),
            );
            if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                pending.remove(&session);
            }
            if disposition == UseDisposition::Committed
                && let Some(message) = success_message
            {
                self.states.chat.push_quest_feedback(session, &message);
            }
            return disposition;
        }
        if close
            && let Some(encounter) = callback.effects.encounter.as_ref()
            && encounter
                .monsters
                .iter()
                .any(|m| oteryn_gameplay_encounter_rules::boss::lever_census(&m.creature))
        {
            let disposition = self.operate_encounter_lever(
                runtime,
                states,
                actor,
                session,
                map,
                encounter,
                key,
                expected_revision,
                after,
                true,
            );
            if disposition == UseDisposition::Committed
                && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
            {
                pending.remove(&session);
            }
            return disposition;
        }
        let merchant_projected = if callback.effects.encounter.is_some() && !close {
            if let Some(kind) = coffin {
                let Some((runtime_guard, states_guard)) = guards.take() else {
                    return refused();
                };
                let disposition = self
                    .deliver_coffin(
                        runtime_guard,
                        states_guard,
                        actor,
                        session,
                        map,
                        callback,
                        key,
                        expected_revision,
                        after,
                        cause,
                        permit,
                        fence,
                        personal_reservation.as_mut(),
                        kind,
                    )
                    .await;
                if (disposition == UseDisposition::Committed || recover_ordinary_coffin)
                    && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
                {
                    pending.remove(&session);
                }
                if disposition == UseDisposition::Committed
                    && callback.has_personal_state()
                    && let Some(message) = success_message
                {
                    self.states.chat.push_quest_feedback(session, &message);
                }
                return disposition;
            }
            let disposition = {
                self.execute_quest_encounter(
                    runtime,
                    states,
                    actor,
                    session,
                    map,
                    callback,
                    key,
                    expected_revision,
                    after,
                    false,
                    cause,
                    personal_reservation.as_mut(),
                    projection.as_ref(),
                )
            };
            if disposition != UseDisposition::Committed {
                if recover_ordinary_coffin
                    && let Ok(mut pending) = self.states.quest_callbacks.records.lock()
                {
                    pending.remove(&session);
                }
                return disposition;
            }
            if callback.key == crate::gameplay_transport::quest_callbacks::pythius_portal::FIGHT {
                // Best effort under the same owner lock: the challenger is already
                // in the boss room, and the next one opens the cave again.
                let _ = self.close_pythius_portal(map);
            }
            if !callback.starts_merchant_wave() {
                if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                    pending.remove(&session);
                }
                if callback.has_personal_state()
                    && let Some(message) = success_message
                {
                    self.states.chat.push_quest_feedback(session, &message);
                }
                return disposition;
            }
            true
        } else {
            false
        };
        let flame = self
            .states
            .quest_callbacks
            .records
            .lock()
            .ok()
            .and_then(|records| records.get(&session).and_then(|p| p.flame.clone()));
        let mut committed_teleport = None;
        if let Some(input) = flame {
            if !crate::gameplay_transport::quest_callbacks::rotten_flame::publish(
                runtime, map, &input,
            ) {
                return refused();
            }
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return refused();
            };
            let Some(record) = records.get_mut(&session) else {
                return refused();
            };
            if !record.flame_effect_sent {
                let Some(at) = native(expected.position()) else {
                    return refused();
                };
                if !map.facts.emit_movement_effect(at, EFFECTS.flame_effect) {
                    return refused();
                }
                record.flame_effect_sent = true;
            }
        } else {
            // Durable admission may wait on PostgreSQL. Start source reset/regrowth
            // at publication, so commit latency cannot consume its visible lifetime.
            // Readset projections carry the same timer for the Children lever owner.
            if paid_scene.is_none()
                && !close
                && let Some(delay) = reset_delay_ms.or_else(|| {
                    callback
                        .effects
                        .target_decay
                        .as_ref()
                        .map(|decay| decay.after_ms)
                })
            {
                let Some(published_due) =
                    self.owner_now().get().checked_add(u64::from(delay) * 1_000)
                else {
                    return UseDisposition::Exhausted;
                };
                refresh_source_reset(projection.as_mut(), published_due);
            }
            if let Some(target) = &callback.effects.target_transform
                && let Some(crate::map::facts::QuestCallbackProjection::TimedTargetTransform {
                    due,
                    ..
                }) = projection.as_mut()
            {
                let Some(published_due) = self
                    .owner_now()
                    .get()
                    .checked_add(u64::from(target.reset_after_ms) * 1_000)
                else {
                    return UseDisposition::Exhausted;
                };
                *due = published_due;
            }
            // Crystal actions_lions_rock.lua:69: start the shared reset after
            // durable success. Commit latency must not shorten its visible lifetime.
            if let Some(crate::map::facts::QuestCallbackProjection::TimedPassages {
                due,
                source_timer,
                ..
            }) = &mut projection
            {
                let Some(delay) = callback.effects.passages_reset_after_ms else {
                    return refused();
                };
                let published = self.owner_now().get();
                let Some(deadline) = published.checked_add(u64::from(delay) * 1_000) else {
                    return UseDisposition::Exhausted;
                };
                *due = deadline;
                if let Some((source_due, _)) = source_timer {
                    let Some(delay) = callback.effects.reset_after_ms else {
                        return refused();
                    };
                    let Some(deadline) = published.checked_add(u64::from(delay) * 1_000) else {
                        return UseDisposition::Exhausted;
                    };
                    *source_due = deadline;
                }
            }
            if callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE
                && let Some(crate::map::facts::QuestCallbackProjection::TimedEntrance {
                    due, ..
                }) = &mut projection
            {
                let Some(delay) = callback.effects.reset_after_ms else {
                    return UseDisposition::Exhausted;
                };
                let Some(deadline) = self.owner_now().get().checked_add(u64::from(delay) * 1_000)
                else {
                    return UseDisposition::Exhausted;
                };
                *due = deadline;
            }
            // Personal rewards and observations leave the shared object intact.
            // Filling a container must also retain the original dust decay.
            // Scene changes and shared-world progress still publish their revision.
            let timira_personal_source = world_callbacks::timira_chest::room(callback).is_some()
                || oteryn_gameplay_quests::quest::world_callbacks::timira_water::is_sparkle_callback(callback);
            let personal_use_preserves_object = (shared_until_save
                || skinning.is_some()
                || callback.has_item_reward()
                || callback.effects.floor_reward_at_actor
                || callback.effects.transient_spawn.is_some()
                || timira_personal_source
                || EFFECTS.observations.contains(&callback.key.as_str())
                || callback.key
                    == crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS
                        .fill_ratha_container)
                && callback.effects.item_reward_cycle.is_none()
                && (!callback.effects.item_reward_per_use || timira_personal_source)
                && callback.world_change.is_none()
                && oteryn_gameplay_quests::quest::shared_world_progress::binding(&callback.key)
                    .is_none()
                && callback.lever.is_none()
                && callback.teleport.is_none()
                && callback.remote_teleport.is_none()
                && !callback.reversible
                && !close
                && before == after
                && passages.is_empty()
                && replacements.is_empty()
                && projection.is_none()
                && scene_moves.is_none();
            // A diver's durable visit leaves the native vortex open for reuse.
            let dive_preserves_object = world_callbacks::marapur_dive(callback);
            // These source mechanisms only move the player. Both uses of a
            // projected revision must leave the shared scenery unchanged.
            let public_yalahar_travel =
                yalahar_mechanism.is_some_and(|uid| EFFECTS.public_travel.contains(&uid));
            let apply_scene = || {
                // Keep the movement collision override and its restoration on
                // the same revision as a destructible base item.
                if world_callbacks::tool_outcomes::registered_callback(callback)
                    && let Some(QuestCallbackProjection::TimedTransform { due, .. }) =
                        projection.as_ref()
                {
                    return map.facts.transform_base_item_until(
                        key,
                        expected_revision,
                        before,
                        after,
                        *due,
                    );
                }
                if let Some(reservation) = fenced_scene {
                    let Some(scene) = reservation.lock().ok().and_then(|mut scene| scene.take())
                    else {
                        return false;
                    };
                    scene.publish();
                    return true;
                }
                map.facts.apply_quest_callback(
                    key,
                    expected_revision,
                    after,
                    &passages,
                    &replacements,
                    close,
                    projection.as_ref(),
                )
            };
            if let Some(transform) = source_transform {
                transform.publish();
            } else if let Some(staged) = direct_placement {
                staged.publish();
            } else if let Some((scene, delay)) = paid_scene {
                scene.publish(self.owner_now().get().saturating_add(delay));
            } else if let Some((placement, delay)) = timed_placement {
                placement.publish(self.owner_now().get().saturating_add(delay));
                states.owner_wake.notify_one();
            } else if let Some(scene) = ground_conversion {
                scene.publish();
            } else if let Some(publication) = scene_publication {
                // This stage validates the original census without storing
                // a runtime guard or taking a stale carrier across custody I/O.
                if let Some(proof) = scene_moves
                    && runtime.stage_source_scene_relocations(proof).is_err()
                {
                    return refused();
                }
                let Some(scene) = map.facts.stage_scene(
                    key,
                    expected_revision,
                    after,
                    &passages,
                    &replacements,
                    projection.as_ref(),
                    close,
                ) else {
                    return refused();
                };
                let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                    return refused();
                };
                // Any Character transition is already settled. The item
                // batch now owns reconciliation of the staged scene.
                records.remove(&session);
                *publication = Some(
                    crate::gameplay_transport::quest_callbacks::scene_items::ScenePublication {
                        map: scene,
                        expected,
                        revision: expected_revision,
                        after,
                        fresh_effects,
                        success_message,
                    },
                );
                return UseDisposition::Committed;
            } else if let Some(proof) = scene_moves {
                let committed = match runtime.commit_source_scene_relocations(proof, apply_scene) {
                    Ok(committed) => committed,
                    Err(error) => {
                        #[cfg(any(test, feature = "test-support"))]
                        eprintln!("QUEST_SCENE_REFUSED commit close={close} error={error:?}");
                        let _ = error;
                        return refused();
                    }
                };
                self.publish_scene_positions(
                    runtime,
                    states,
                    map,
                    optional_pvp,
                    scene_observations.into_iter().zip(committed),
                );
            } else if let Some(creature) = nest_spawn {
                use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
                let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                    return refused();
                };
                if native.install_companion_policies(runtime).is_err() {
                    return refused();
                }
                let Ok(policy) = runtime.companion_policy(creature) else {
                    return refused();
                };
                let monster = (creature, policy.maximum_health, expected.position());
                if runtime
                    .commit_quest_creature_spawn_with_projection(&[monster], apply_scene)
                    .is_err()
                {
                    return refused();
                }
            } else if !merchant_projected
                && !callback.is_read_only()
                && callback.step_any().is_none()
                && !personal_use_preserves_object
                && !skinning_already_projected
                && !public_yalahar_travel
                && callback.effects.item_reward_cooldown.is_none()
                && callback.effects.timed_obstruction.is_none()
                && !dive_preserves_object
            {
                if let Some(proof) = teleport.take() {
                    let Ok(snapshot) = runtime.commit_source_step_and_project(proof, apply_scene)
                    else {
                        return refused();
                    };
                    committed_teleport = Some(snapshot);
                } else if !(if wave.monsters.is_empty() {
                    apply_scene()
                } else {
                    runtime
                        .commit_quest_creature_spawn_with_projection(&wave.monsters, apply_scene)
                        .is_ok()
                }) {
                    return refused();
                }
            }
        }
        if let Some(spawn) = &callback.effects.weapon_destruction {
            self.attempt_weapon_destruction_spawn(runtime, map, spawn);
        }
        if matches!(
            projection,
            Some(
                crate::map::facts::QuestCallbackProjection::TimedTransform { .. }
                    | crate::map::facts::QuestCallbackProjection::TimedRemoteTransform { .. }
                    | crate::map::facts::QuestCallbackProjection::TimedEntrance { .. }
            )
        ) || callback.effects.reset_after_ms.is_some()
            || callback.effects.passages_reset_after_ms.is_some()
            || callback.effects.target_transform.is_some()
            || callback
                .effects
                .portals
                .as_ref()
                .is_some_and(|pair| pair.lifetime_us.is_some())
        {
            states.owner_wake.notify_one();
        }
        if oteryn_gameplay_quests::quest::shared_world_progress::binding(&callback.key).is_some_and(
            |binding| {
                !matches!(
                    binding.action,
                    oteryn_gameplay_quests::quest::shared_world_progress::SharedAction::HiveTask(_)
                )
            },
        ) && !map
            .facts
            .remove_world_change_callback_item(key, expected_revision + 1)
        {
            return refused();
        }
        if oteryn_gameplay_quests::quest::children_puzzle::binding(&callback.key)
            .is_some_and(|(_, solved)| solved)
        {
            let _ = map
                .facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position: native(expected.position()).unwrap_or(pos),
                    talk_type: 36,
                    text: oteryn_gameplay_quests::quest::children_puzzle::SPEECH.into(),
                    captured_name: None,
                });
        }
        if callback.effects.restore_disguise {
            let Some(current) = states.get(runtime, actor, session) else {
                return refused();
            };
            let mut next = current.clone();
            let mut conditions = current.owned_conditions().clone();
            if conditions.remove_type(crate::domain::condition::ConditionType::Outfit) {
                if next
                    .apply_batch_conditions(current.owned_conditions(), &conditions)
                    .is_err()
                    || next.advance_batch_revision().is_err()
                    || !states.commit(runtime, actor, session, next)
                {
                    return refused();
                }
                states.owner_wake.notify_one();
            }
        }
        if let Some(proof) = teleport {
            let result = if let Some(item) = callback.effects.timed_obstruction {
                let at = tile(item.position);
                let Some(due) = self
                    .owner_now()
                    .get()
                    .checked_add(u64::from(item.lifetime_ms) * 1_000)
                else {
                    return UseDisposition::Exhausted;
                };
                if map.overlay.base().tile(at.x, at.y, at.floor).is_none() {
                    return UseDisposition::NotPossible;
                }
                runtime
                    .commit_source_step_and_project(proof, || {
                        map.facts
                            .create_movement_obstruction(at, item.appearance, due)
                    })
                    .inspect(|_| states.owner_wake.notify_one())
            } else {
                runtime.commit_source_step(proof)
            };
            let Ok(snapshot) = result else {
                return refused();
            };
            if callback.effects.teleport_departure_effect
                && let Some(effect) = callback.effects.teleport_effect
                && let Some(origin) = native(expected.position())
            {
                map.facts.emit_movement_effect(origin, effect);
            }
            committed_teleport = Some(snapshot);
        }
        if let Some(snapshot) = committed_teleport {
            if let Some(queue) = shared_room_kills
                && let Ok(mut cache) = queue.1.lock()
            {
                cache.note_shared_room_arrival(runtime, &callback.key, actor, session);
            }
            let now = self.owner_now().get();
            crate::gameplay_transport::quest_callbacks::phosphorus::note_arrival(
                states,
                runtime,
                (actor, session),
                &callback.key,
                now,
            );
            if callback.trigger == Trigger::StepIn && expected.position() != snapshot.position() {
                stage_quest_step_stairhop(runtime, states, actor, session, now);
            }
            // Crystal 201189f data-global/scripts/actions/other/dryad_garden.lua:18-19:
            // publish at the committed destination, never at the source or on refusal.
            if EFFECTS.garden.contains(&callback.key.as_str()) {
                states.sounds.record_item_effect(
                    runtime,
                    actor,
                    snapshot.position(),
                    oteryn_gameplay_items::event_planting::DRYAD_GARDEN_EFFECT_ID,
                    false,
                );
            }
            states.stage_special_movement_step(
                runtime,
                map,
                actor,
                session,
                now,
                Some(expected.position()),
                snapshot.position(),
                optional_pvp,
            );
            states.stage_underwater_step(
                runtime,
                actor,
                session,
                now,
                underwater(map, expected.position()),
                underwater(map, snapshot.position()),
            );
        }
        if let Some(action) = room_action
            && !states.encounter_phases.interact(
                runtime,
                (actor, session),
                action,
                action_time,
                true,
            )
        {
            return refused();
        }
        if publish_owner_effects {
            crate::gameplay_transport::quest_callbacks::timira_bonus::complete_room(
                &self.states.quest_callbacks.timira_bonus,
                runtime,
                map,
                (actor, session),
                &callback.key,
            );
        }
        if fresh_effects && publish_owner_effects {
            if let Some(effect) = passage_effect
                && let Some(at) = native(expected.position())
            {
                map.facts.emit_movement_effect(at, effect);
            }
            if let Some(condition) = &condition {
                // Source condition admission can decline without rolling back the quest.
                let _ = crate::gameplay_transport::quest_callbacks::condition::publish(
                    runtime,
                    states,
                    actor,
                    cause,
                    condition,
                    self.owner_now(),
                );
            }
            if callback.key
                != crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS
                    .fire_catapult
                && let Some(removal) = &callback.effects.creature_removal
            {
                crate::gameplay_transport::quest_callbacks::creature_removal::publish(
                    runtime, removal,
                );
            }
            if self.states.quest_callbacks.start_endurance(
                (actor, session),
                callback,
                self.owner_now().get(),
            ) {
                states.owner_wake.notify_one();
            }
            if self.states.quest_callbacks.publish_target_range(
                map,
                (actor, session),
                callback,
                self.owner_now().get(),
            ) {
                states.owner_wake.notify_one();
            }
            if let QuestCause::Use(command) = cause {
                crate::gameplay_transport::quest_callbacks::vitals::publish(
                    map,
                    runtime,
                    states,
                    (actor, session),
                    callback,
                    (command.command_id(), self.owner_now().get()),
                );
            }
            if crate::gameplay_transport::quest_callbacks::puzzle::publish(
                map,
                runtime,
                self.movement_cells(),
                (actor, session),
                callback,
                self.owner_now().get(),
            ) {
                states.owner_wake.notify_one();
            }
        }
        if let Some(effect) = callback
            .effects
            .wave
            .as_ref()
            .and_then(|wave| wave.hit_effect)
        {
            map.facts.emit_movement_effect(pos, effect);
        }
        wave.hit(
            runtime,
            states,
            actor,
            session,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(self.owner_now().get()),
        );
        self.cry_callback_wave(
            runtime,
            (actor, session),
            callback,
            wave.cry,
            Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            },
        );
        if callback.effects.loot_merchant {
            map.facts.emit_movement_effect(pos, EFFECTS.loot_effect);
        }
        if let Some(magic) = &callback.effects.magic
            && (callback.effects.transient_spawn.is_none() || fresh_effects)
            && let Some(position) = magic
                .position
                .map(tile)
                .or_else(|| native(expected.position()))
        {
            if callback.effects.transform == Some(EFFECTS.fairy_transform)
                && callback
                    .selector
                    .native
                    .as_ref()
                    .is_some_and(|source| source.appearance == FAIRY.fairy_appearance)
                && callback.key.starts_with(FAIRY.fairy_release)
            {
                // Crystal action_fairies_release.lua:49–51 emits purple smoke before green light.
                map.facts.emit_movement_effect(position, FAIRY.fairy_effect);
            }
            if !crate::gameplay_transport::quest_callbacks::threatened_dreams::publish_gathering_cues(map, callback, magic.effect) {
                map.facts.emit_movement_effect(position, magic.effect);
            }
            // The map publication can follow a recovered durable commit.
            // A repeat belongs to that publication, just like the immediate cue.
            if let Some(delay) = callback.effects.magic_repeat_after_ms
                && let Some(due) = self.owner_now().get().checked_add(u64::from(delay) * 1_000)
                && map
                    .facts
                    .schedule_movement_effect(due, position, magic.effect)
            {
                states.owner_wake.notify_one();
            }
        }
        if let Some(effect) = callback.effects.teleport_effect.or_else(|| {
            callback
                .starts_merchant_wave()
                .then_some(EFFECTS.merchant_effect)
        }) && callback.step_any().is_none()
            && let Some(destination) = callback.teleport
        {
            map.facts.emit_movement_effect(tile(destination), effect);
        }
        if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
            pending.remove(&session);
        }
        if let Some((command, changes)) = mead_blackout {
            self.project_mead_blackout(runtime, states, actor, command, &changes, map);
        }
        if fresh_effects && callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE
        {
            for (x, y) in oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITION_POSITIONS {
                map.facts.emit_movement_effect(
                    crate::map::overlay::TilePos {
                        x,
                        y,
                        floor: oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE.floor,
                    },
                    oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITION_EFFECT,
                );
            }
        }
        for position in restored_trees {
            map.facts
                .emit_movement_effect(position, EFFECTS.tree_effect);
        }
        for effect in (&callback.effects)
            .into_iter()
            .chain(committed_effect.as_ref())
        {
            // Presentation uses the existing bounded movement occurrence stream;
            // it cannot turn a committed movement into a failed command.
            map.facts
                .emit_movement_effect(tile(effect.position), effect.effect);
        }
        if let Some(message) = success_preface {
            self.states
                .chat
                .publish_quest_speech(runtime, actor, session, message);
        }
        if fresh_effects && let Some(speech) = &callback.effects.player_speech {
            self.states
                .chat
                .publish_quest_speech(runtime, actor, session, speech);
        }
        if let Some(message) = success_message {
            if callback.key == oteryn_gameplay_quests::quest::koshei_amulet::SUNDIAL {
                let Some(coffin) = callback.passages.first() else {
                    return UseDisposition::Committed;
                };
                let origin = coffin.position;
                self.states.chat.publish_private_monster_speech(
                    runtime,
                    actor,
                    session,
                    oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: i32::from(origin.x),
                        y: i32::from(origin.y),
                        floor: -i16::from(origin.floor),
                    },
                    &message,
                );
            } else if callback.key == oteryn_gameplay_quests::quest::barbarian_mead::KEY
                || ROUTES.bear_actions.contains(&callback.key.as_str())
                || EFFECTS.speech.contains(&callback.key.as_str())
            {
                self.states
                    .chat
                    .publish_quest_speech(runtime, actor, session, &message);
            } else {
                self.states.chat.push_quest_feedback(session, &message);
            }
        }
        if let Some(position) = final_position {
            *position = runtime.read_actor_position(actor).ok();
        }
        UseDisposition::Committed
    }
}
