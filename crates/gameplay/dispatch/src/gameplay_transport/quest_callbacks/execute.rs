//! Durable callback commit followed by its prepared map effects.
use super::*;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::gameplay_transport::paced_movement::special_movement::ghost_swimming_blocked;
use crate::map::facts::QuestCallbackProjection;

fn nest_creature(draw: u8) -> Option<&'static str> {
    match draw {
        61..=70 => Some("oteryn:creature.spider"),
        71..=80 => Some("oteryn:creature.larva"),
        81..=90 => Some("oteryn:creature.scarab"),
        91..=100 => Some("oteryn:creature.tarantula"),
        _ => None,
    }
}

fn shared_projection_target(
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

fn refresh_source_reset(projection: Option<&mut QuestCallbackProjection>, published_due: u64) {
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

/// The command identity fixes the outcome across retries of the same ingress.
fn roll_world_tool(runtime: &ChannelRuntimeV1, cause: &QuestCause, key: &str, percent: u8) -> bool {
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};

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

struct CallbackPlacement {
    binding: oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding,
    lease: crate::foundation::CharacterLease,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    source: (u64, u64),
}

impl CallbackPlacement {
    fn capture(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
        source: (u64, u64),
    ) -> Option<Self> {
        Some(Self {
            binding: runtime.binding(),
            lease: runtime.bound_attacker_lease(actor, session).ok()?,
            actor,
            session,
            expected,
            source,
        })
    }

    fn matches(&self, runtime: &ChannelRuntimeV1, map: &BundleMap) -> bool {
        let (key, revision) = self.source;
        runtime.owner_fence().is_ok()
            && runtime.binding() == self.binding
            && runtime.bound_attacker_lease(self.actor, self.session) == Ok(self.lease)
            && runtime.read_actor_position(self.actor) == Ok(self.expected)
            && map.facts.object_revision(key) == revision
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn quest_turn_with<'a, T>(
        &'a self,
        other: &'a tokio::sync::Mutex<T>,
    ) -> (
        tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'a, T>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            if let Ok(state) = other.try_lock() {
                return (runtime, state);
            }
            drop(runtime);
            let state = other.lock().await;
            if let Ok(runtime) = self.runtime.try_lock() {
                return (runtime, state);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_quest_callback<'a>(
        &'a self,
        permit: &SpellLanePermit,
        mut runtime_guard: tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
        mut states_guard: tokio::sync::MutexGuard<'a, ChannelSpellStates>,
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
        scene_publication: Option<&mut Option<super::scene_items::ScenePublication>>,
    ) -> UseDisposition {
        let runtime = &mut *runtime_guard;
        let states = &mut *states_guard;
        // Another user may have obtained the lane after this caller's first
        // receipt check. Only the original batch or its exact receipt can
        // release this placement for a new close.
        if callback.level_only_step().is_some_and(|minimum| {
            states
                .get(runtime, actor, session)
                .is_none_or(|state| state.character_facts().level < minimum)
        }) {
            return UseDisposition::Rejected;
        }
        if self.scene_receipt_pending(map, key) {
            return UseDisposition::Rejected;
        }
        if (may_debit(callback) || callback.effects.source_appearance.is_some())
            && !self.paid_callback_can_start(session, session, |pending| {
                pending.cause == cause && pending.callback == callback.key
            })
        {
            return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                };
                let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                    return UseDisposition::Rejected;
                };
                let Ok(attack) = self.states.attack.try_lock() else {
                    return UseDisposition::Rejected;
                };
                let Ok(capture) = attack.kills().1.lock() else {
                    return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                }
            }
        }
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|f| f.control_loss.is_none())
            || (callback.requires_live_drunk()
                && !states.get(runtime, actor, session).is_some_and(|state| {
                    state.owned_conditions().has_status(
                        oteryn_gameplay_domain::domain::condition::StatusKind::Drunk,
                        self.owner_now().get(),
                    )
                }))
            || states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
            || super::super::item_ref_admission::pinned_index(runtime, self.active_generation)
                .is_none()
            || !self.states.player_trades.physical(session, None)
        {
            return UseDisposition::Rejected;
        }
        if callback.effects.direct_use_area.is_some()
            && (selected_tool.is_none()
                || !self
                    .states
                    .player_trades
                    .physical(session, selected_tool.map(|(id, _)| *id)))
        {
            return UseDisposition::Rejected;
        }
        let room_action = super::super::encounter_phases::room_action(&callback.key);
        let action_time = self.owner_now().get();
        if let Some(action) = room_action.as_ref()
            && !states.encounter_phases.interact(
                runtime,
                (actor, session),
                action,
                action_time,
                false,
            )
        {
            return UseDisposition::Rejected;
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
            return UseDisposition::Rejected;
        }
        let (pos, mut after) = if callback.effects.loot_merchant
            || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
        {
            let Some(source) = shared_added_source(map, callback, key) else {
                return UseDisposition::Rejected;
            };
            source
        } else {
            let Some((pos, ordinal)) = crate::map::view::placement_of(key) else {
                return UseDisposition::Rejected;
            };
            let Some(base) = map.overlay.base().tile(pos.x, pos.y, pos.floor) else {
                return UseDisposition::Rejected;
            };
            let Some(id) = base
                .ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, d)| **d == 0)
                .nth(usize::from(ordinal))
                .map(|(id, _)| *id)
            else {
                return UseDisposition::Rejected;
            };
            let Some(after) = map.facts.base_entry(pos, ordinal, id) else {
                return UseDisposition::Rejected;
            };
            (pos, after)
        };
        let Ok(shared_objectives) = oteryn_gameplay_quests::quest::death_objectives::shared()
        else {
            return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                };
                let open = after.appearance_id == off;
                if !open && after.appearance_id != on {
                    return UseDisposition::Rejected;
                }
                let Some(replacement) = map
                    .facts
                    .quest_callback_replacement(key, if open { on } else { off })
                else {
                    return UseDisposition::Rejected;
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
            if definition.entry == callback.key && !ledger.admits(index, definition, now) {
                return UseDisposition::Rejected;
            }
        }
        if map.facts.object_revision(key) != expected_revision {
            // A known-commit source visual batch may have published its first
            // fixed object before a retry. Only that retained exact post-CAS
            // revision is replayable; a later party's revision never aliases it.
            let retained_flame = self
                .states
                .quest_callbacks
                .records
                .lock()
                .ok()
                .and_then(|records| records.get(&session).and_then(|p| p.flame.clone()));
            let replayed_visual = retained_flame.as_ref().is_some_and(|input| {
                input.current_scope(runtime)
                    && input.visual_changes().iter().flatten().any(|visual| {
                        visual.key == key
                            && map.facts.object_revision(key) == visual.revision + 1
                            && after.appearance_id == visual.after
                    })
            });
            if !replayed_visual {
                return UseDisposition::StaleState;
            }
        }
        let opening;
        let callback = if callback.key == super::serpentine_lever::JOURNEY
            && map.facts.quest_callback_source_bound(key)
        {
            let Some(source) =
                self.serpentine_opening_source(callback, map, key, after.appearance_id)
            else {
                return UseDisposition::Rejected;
            };
            // Retain the authored transition key for durable admission and receipt replay.
            // Project the same forcefield removal as the native AID route.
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
        if goblin_elevator::owns(&callback.key) {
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
        if callback
            .effects
            .source_appearance
            .is_some_and(|id| id != after.appearance_id)
            || !oteryn_gameplay_quests::quest::source_world_objects::source_is_ready(
                callback,
                after.appearance_id,
            )
        {
            return UseDisposition::NothingToUse;
        }
        if let Some(percent) = callback.effects.success_percent
            && (selected_tool.is_none()
                || !roll_world_tool(runtime, &cause, &callback.key, percent))
        {
            if let Some(message) = &callback.failure_message {
                self.states.chat.push_quest_feedback(session, message);
            }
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
        if callback.effects.reward_door.is_some() {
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
        let tree_reset = oteryn_gameplay_quests::quest::dreamer_death_ring::shared_reset(callback);
        let group_lease = callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|encounter| encounter.group_lease.is_some());
        let close = match super::scene::closes_scene(map, callback, after.appearance_id) {
            Ok(close) => {
                tree_reset || callback.trigger == Trigger::StepOut || (!group_lease && close)
            }
            Err(disposition) => return disposition,
        };
        if callback.key == super::amphoras::GATE {
            map.facts.expire_movement_items(self.owner_now().get());
        }
        if !close
            && (!world_requirements_match(map, callback)
                || !self.ground_requirements_match(runtime, map, callback)
                || !super::clear_area::area_is_clear(runtime, callback))
        {
            if !world_requirements_match(map, callback)
                && self.ground_requirements_match(runtime, map, callback)
                && super::clear_area::area_is_clear(runtime, callback)
                && super::timed_passages::lion_is_busy(map, callback)
            {
                return UseDisposition::NothingToUse;
            }
            return UseDisposition::Rejected;
        }
        if callback.opens_quest_door() {
            let Ok(expected) = runtime.read_actor_position(actor) else {
                return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            }
            let Some(origin) = native(expected.position()) else {
                return UseDisposition::Rejected;
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let used = super::super::map_door::use_owned_door(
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
        if oteryn_gameplay_quests::quest::world_callbacks::personal_trial::admitted(callback)
            && !self.personal_trial_ready(runtime, callback, key)
        {
            return UseDisposition::Occupied;
        }
        if callback.effects.random_outcome.is_some()
            && (selected_tool.is_none()
                || callback.selector.appearance != Some(after.appearance_id))
        {
            return UseDisposition::StaleState;
        }
        if !super::scene::player_pads_occupied(runtime, states, callback) {
            return UseDisposition::NothingToUse;
        }
        let before = after;
        if let Some(pair) = callback.lever {
            let lever_on = before.appearance_id == pair[1];
            let appearance = pair[usize::from(!close && !lever_on)];
            if callback.effects.paired_transform.is_some() {
                if !pair.contains(&before.appearance_id) || before.pickupable {
                    return UseDisposition::NothingToUse;
                }
                let Some(replacement) = map
                    .facts
                    .quest_callback_replacement(key, appearance)
                    .filter(|replacement| !replacement.pickupable)
                else {
                    return UseDisposition::Rejected;
                };
                after = replacement;
            } else {
                after.appearance_id = appearance;
            }
        }
        if let Some(appearance) = callback.effects.transform {
            let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
                return UseDisposition::Rejected;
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
                #[cfg(test)]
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
        if !close && let Some(delay) = callback.effects.reset_after_ms {
            let Some(due) = lifecycle_now.checked_add(u64::from(delay) * 1_000) else {
                return UseDisposition::Exhausted;
            };
            let restore =
                if let Some(outcome) = &callback.effects.random_outcome {
                    let Some(restore) = map
                        .facts
                        .quest_callback_replacement(key, outcome.base_appearance)
                    else {
                        return UseDisposition::Rejected;
                    };
                    restore
                } else if callback.monk_reward.is_some() && before == after {
                    // A second pilgrim can honour the same lit shrine. Refresh the
                    // timer without turning the lit form into its own decay target.
                    let Some(mut unlit) = callback.selector.appearance.and_then(|appearance| {
                        map.facts.quest_callback_replacement(key, appearance)
                    }) else {
                        return UseDisposition::Rejected;
                    };
                    unlit.bound = before.bound;
                    unlit.count = before.count;
                    unlit.sub_type = before.sub_type;
                    unlit
                } else {
                    before
                };
            if let Some(crate::map::facts::QuestCallbackProjection::Scene {
                source_reset, ..
            }) = projection.as_mut()
            {
                *source_reset = Some((due, restore));
            } else {
                projection = Some(
                    if callback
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
                match super::source_transforms::prepare_decay(map, key, pos, after, decay.to) {
                    Ok(projection) => Some(projection),
                    Err(disposition) => return disposition,
                };
        }
        if super::amphoras::is_strike(callback) {
            projection = match super::amphoras::prepare(
                self.callback_content(),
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
                return UseDisposition::Rejected;
            };
            projection = Some(crate::map::facts::QuestCallbackProjection::TimedEntrance {
                due,
                restore,
                position: tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE),
                destination: tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION),
            });
        }
        projection = match super::conditional_cells::prepare(map, callback, projection) {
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
            return UseDisposition::Rejected;
        }
        if callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.target_remove)
            && callback.effects.reset_after_ms.is_none()
        {
            match projection {
                Some(crate::map::facts::QuestCallbackProjection::TimedRemoval { .. }) => {}
                None => {
                    projection = Some(crate::map::facts::QuestCallbackProjection::ItemCycle {
                        position: pos,
                        remove: Some(key),
                        create: None,
                    });
                }
                Some(_) => return UseDisposition::Rejected,
            }
        }
        if callback.effects.loot_merchant {
            if projection.is_some() {
                return UseDisposition::Rejected;
            }
            projection =
                Some(crate::map::facts::QuestCallbackProjection::ReleaseMerchant { position: pos });
        }
        if let Some(appearance) = callback.effects.place_item {
            let Some(facts) = map.facts.movement_item_facts(appearance) else {
                return UseDisposition::Rejected;
            };
            let pos = if callback.effects.direct_use_area.is_some() {
                let Some(at) = runtime
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|p| native(p.position()))
                else {
                    return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            }
            let barricade = if let Some(entrance) = callback.effects.merchant_entrance {
                let at = tile(entrance);
                let Some(tree) = map.facts.movement_item_facts(3682) else {
                    return UseDisposition::Rejected;
                };
                if tree.pickupable
                    || at == pos
                    || map.facts.house_tile(at)
                    || map
                        .facts
                        .quest_callback_blocked(map.overlay.base(), at, false)
                {
                    return UseDisposition::Rejected;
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
        if let Some(appearance) = callback
            .item_on_target
            .as_ref()
            .and_then(|item| item.target_replacement)
        {
            let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
                return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            };
            if super::super::map_door::doorway_occupied(runtime, actor, at, position) {
                return UseDisposition::Occupied;
            }
        }
        let mut restored_trees = Vec::new();
        let mut passages = Vec::new();
        let mut replacements = Vec::new();
        if callback.effects.startup_transform.is_some() {
            let Some(passable) = map.facts.timed_tile_replacement(after) else {
                return UseDisposition::Rejected;
            };
            replacements.push((key, after, passable));
        }
        for passage_definition in &callback.passages {
            let passage = passage_definition;
            let p = tile(passage.position);
            if (close || passage_definition.replacement_passable == Some(false))
                && !tree_reset
                && super::super::map_door::doorway_occupied(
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
                return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            };
            if let Some(appearance) = passage_definition.create_on_close {
                let Some(created) = map.facts.quest_callback_replacement(*passage, appearance)
                else {
                    return UseDisposition::Rejected;
                };
                let Some((_, wall_ordinal)) = crate::map::view::placement_of(*passage) else {
                    return UseDisposition::Rejected;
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
            if callback.key == "oteryn:quest-callback/giant-smithhammer"
                && map.facts.base_hidden(*passage) != close
            {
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
                    return UseDisposition::Rejected;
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
        projection = match super::timed_passages::prepare(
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
        let projection_target =
            if matches!(
                callback.key.as_str(),
                super::serpentine_lever::JOURNEY | super::serpentine_lever::SOURCE
            ) || (matches!(&projection, Some(QuestCallbackProjection::Scene { .. }))
                && callback.lever.is_some())
                || super::amphoras::is_strike(callback)
                || callback.effects.random_outcome.is_some()
                || callback.effects.source_appearance.is_some()
                || callback.effects.weapon_destruction.is_some()
                || callback.effects.direct_use_area.is_some()
                || callback.effects.timed_item_placement.is_some()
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
        let Ok(expected) = runtime.read_actor_position(actor) else {
            return UseDisposition::Rejected;
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        if callback.key == oteryn_gameplay_quests::quest::barbarian_mead::AWAKE_BEAR {
            let QuestCause::Use(command) = cause else {
                return UseDisposition::Rejected;
            };
            return self.bite_awake_bear(runtime, states, map, actor, command);
        }
        let blocked = super::super::pvp_live::pz_blocked(states, actor, session, self.owner_now());
        if blocked && callback.effects.requires_no_pz_lock {
            return UseDisposition::NotPossible;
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
            return UseDisposition::Rejected;
        }
        if !states
            .quest_combat_gates
            .allows(runtime, callback, self.owner_now().get() / 1_000)
        {
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            }
        }
        let mut destination = if close && callback.opening_only {
            None
        } else {
            callback.teleport
        };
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
        let scene_moves =
            match self.prepare_quest_scene_moves(runtime, states, map, callback, close) {
                Ok(proof) => proof,
                Err(disposition) => {
                    #[cfg(test)]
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
            Some(_) => return UseDisposition::Rejected,
        };
        let teleport = if let Some(recipe) =
            oteryn_gameplay_quests::quest::carried_step::recipe(&callback.key)
        {
            let (Some(fence), QuestCause::Step(command), Some(native)) = (
                fence,
                cause,
                self.active_generation.and_then(|g| g.native_gameplay()),
            ) else {
                return UseDisposition::Rejected;
            };
            let prepare = |to| {
                if ghost_swimming_blocked(runtime, map, actor, local(to)) {
                    return None;
                }
                crate::map::floor::prepare_scripted_quest_teleport_facing(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(to),
                    blocked,
                    &closed,
                    facing.or(callback.effects.facing.map(super::effects::facing)),
                    callback.effects.scripted_teleport,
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
                    ingress_settled: false,
                    participants: Vec::new(),
                    flame_effect_sent: false,
                    projection_target: None,
                    selected_tool: None,
                    fenced_scene: None,
                    gate_admitted: false,
                    nest_spawn: None,
                    tomb: None,
                });
                pending.context.get_or_insert(context).clone()
            } else {
                return UseDisposition::Rejected;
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
            let request = crate::durability::quest_world_callback::carried_step::Request {
                recipe: recipe.key.into(),
                placement,
                object_revision: expected_revision,
                context,
                success: success
                    .as_ref()
                    .and_then(|proof| self.paid_arrival(runtime, states, session, proof)),
                missing_prepared: missing.is_some(),
            };
            let Some(current) = CallbackPlacement::capture(
                runtime,
                actor,
                session,
                expected,
                (key, expected_revision),
            ) else {
                return UseDisposition::StaleState;
            };
            drop(states_guard);
            drop(runtime_guard);
            let result = self
                .root
                .commit_carried_step(
                    permit,
                    self.character,
                    self.holder,
                    fence,
                    command,
                    native,
                    request,
                )
                .await;
            runtime_guard = self.runtime.lock().await;
            states_guard = self.states.spell_states.lock().await;
            if !current.matches(&runtime_guard, map) {
                return UseDisposition::StaleState;
            }
            match result {
                Ok(Some(receipt)) => {
                    #[cfg(test)]
                    if self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                }
                Err(error) => {
                    #[cfg(test)]
                    eprintln!("CARRIED_STEP commit error: {error:?}");
                    #[cfg(not(test))]
                    let _ = error;
                    return UseDisposition::Rejected;
                }
            }
        } else {
            match destination {
                Some(to) if ghost_swimming_blocked(runtime, map, actor, local(to)) => {
                    return UseDisposition::NotPossible;
                }
                Some(to) => match crate::map::floor::prepare_scripted_quest_teleport_facing(
                    runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(to),
                    blocked,
                    &closed,
                    facing.or(callback.effects.facing.map(super::effects::facing)),
                    callback.effects.scripted_teleport,
                ) {
                    Ok(proof) => Some(proof),
                    Err(_) => return UseDisposition::NotPossible,
                },
                None => None,
            }
        };
        let runtime = &mut *runtime_guard;
        let source_flame =
            oteryn_gameplay_quests::quest::rotten_blood::flames::by_key(&callback.key).is_some();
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
                    callback.passages.len()
                },
            )
        {
            return UseDisposition::Exhausted;
        }
        let direct_placement = if callback.effects.direct_use_area.is_some()
            && callback.effects.place_item.is_some()
        {
            let Some(staged) = map.facts.stage_scene(
                key,
                expected_revision,
                after,
                &[],
                &[],
                projection.as_ref(),
                true,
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
                return UseDisposition::Rejected;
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
                    ingress_settled: false,
                    participants: Vec::new(),
                    flame_effect_sent: false,
                    projection_target: None,
                    selected_tool: None,
                    fenced_scene: None,
                    gate_admitted: false,
                    nest_spawn: None,
                    tomb: None,
                });
                pending.context.get_or_insert(context).clone()
            } else {
                return UseDisposition::Rejected;
            };
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let Some(current) = CallbackPlacement::capture(
                runtime,
                actor,
                session,
                expected,
                (key, expected_revision),
            ) else {
                return UseDisposition::StaleState;
            };
            drop(states_guard);
            drop(runtime_guard);
            let result = self
                .root
                .activate_shared_switch(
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
                        #[cfg(test)]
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
                )
                .await;
            runtime_guard = self.runtime.lock().await;
            states_guard = self.states.spell_states.lock().await;
            if !current.matches(&runtime_guard, map) {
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
                        return UseDisposition::Rejected;
                    };
                    projection = Some(crate::map::facts::QuestCallbackProjection::TimedTransform {
                        due,
                        restore: before,
                    });
                    #[cfg(test)]
                    if self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        return UseDisposition::Rejected;
                    }
                }
                Ok(None) => {
                    if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                        records.remove(&session);
                    }
                    return UseDisposition::Rejected;
                }
                Err(error) => {
                    #[cfg(test)]
                    eprintln!("SHARED_SWITCH commit error: {error:?}");
                    #[cfg(not(test))]
                    let _ = error;
                    return UseDisposition::Rejected;
                }
            }
        }
        if let Some(gate) = oteryn_gameplay_quests::quest::shared_switches::gate(&callback.key) {
            let (Some(fence), QuestCause::Step(_), Some(native)) = (
                fence,
                cause,
                self.active_generation.and_then(|g| g.native_gameplay()),
            ) else {
                return UseDisposition::Rejected;
            };
            let Some(current) = CallbackPlacement::capture(
                &runtime_guard,
                actor,
                session,
                expected,
                (key, expected_revision),
            ) else {
                return UseDisposition::StaleState;
            };
            let Some(context) = self.prepare_shared_switch_gate(
                &runtime_guard,
                actor,
                session,
                map,
                gate,
                key,
                expected_revision,
                cause,
                expected,
            ) else {
                return UseDisposition::Rejected;
            };
            drop(states_guard);
            drop(runtime_guard);
            let started = self.owner_now().get();
            let observed = self
                .read_shared_switch_gate(permit, gate, fence, native, context)
                .await;
            runtime_guard = self.runtime.lock().await;
            states_guard = self.states.spell_states.lock().await;
            if !current.matches(&runtime_guard, map) {
                return UseDisposition::StaleState;
            }
            if !self.admit_shared_switch_gate(session, gate, started, observed) {
                return UseDisposition::Rejected;
            }
        }
        let runtime = &mut *runtime_guard;
        let states = &mut *states_guard;
        if stateless_observation_required(callback) {
            let Some(observed) = observed_world else {
                return UseDisposition::Rejected;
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
            return UseDisposition::Rejected;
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
            let Some(current) = CallbackPlacement::capture(
                runtime,
                actor,
                session,
                expected,
                (key, expected_revision),
            ) else {
                return UseDisposition::StaleState;
            };
            drop(states_guard);
            drop(runtime_guard);
            let Some(fences) = self.party_fences(plan).await else {
                return UseDisposition::Rejected;
            };
            runtime_guard = self.runtime.lock().await;
            states_guard = self.states.spell_states.lock().await;
            if !current.matches(&runtime_guard, map) {
                return UseDisposition::StaleState;
            }
            let Some(context) = plan.context(
                self,
                session,
                callback,
                &runtime_guard,
                &states_guard,
                fences,
            ) else {
                return UseDisposition::Rejected;
            };
            context
        } else {
            Vec::new()
        };
        if !close && let Some(lever) = court_warlock::source_boss_lever(callback) {
            // The paid source owner stages the room and validates its party before
            // writing any cooldowns. The original First Dragon tracks stay in the
            // catalogue so older saves retain their questline and cooldown.
            let mut source_callback;
            let callback = if matches!(
                lever,
                crate::durability::boss_encounter::SourceBossLever::FirstDragon
            ) {
                source_callback = callback.clone();
                source_callback.storage.clear();
                source_callback.state_ops.clear();
                &source_callback
            } else {
                callback
            };
            drop(states_guard);
            drop(runtime_guard);
            return self
                .execute_source_boss_lever(
                    actor,
                    session,
                    court_warlock::SourceBossUse {
                        map,
                        callback,
                        key,
                        revision: expected_revision,
                        after,
                        cause,
                        lever,
                    },
                )
                .await;
        }
        let runtime = &mut *runtime_guard;
        let states = &mut *states_guard;
        let durable = callback.requires_durable_commit()
            && !callback.is_read_only()
            && !(close && callback.opening_only);
        let recovering_ritual = (callback.effects.shared_ritual.is_some()
            || callback.starts_resonance_chamber())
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
        let resonance = if callback.starts_resonance_chamber() {
            match self.prepare_resonance_chamber(
                runtime,
                actor,
                map,
                callback,
                key,
                expected_revision,
                cause,
            ) {
                Ok(plan) => Some(plan),
                Err(disposition) => return disposition,
            }
        } else {
            None
        };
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
        let deploy = callback.effects.encounter_deployment.is_some();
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
        if durable && callback.effects.encounter.is_some() && !deploy && !shared_offering {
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
        if callback.effects.encounter.is_some() && callback.has_personal_state() && !durable {
            return UseDisposition::Rejected;
        }
        let mut personal_reservation =
            if callback.effects.encounter.is_some() && callback.has_personal_state() {
                let (Some(fence), Some(definition)) = (
                    fence,
                    self.quest_catalogue
                        .as_ref()
                        .and_then(|catalogue| catalogue.definition_hash(&callback.quest)),
                ) else {
                    return UseDisposition::Rejected;
                };
                match self.states.quest_callbacks.personal.reserve(
                    runtime,
                    callback.encounter_reservation_key(),
                    personal_encounter::Origin::new(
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
        let fenced_scene = if callback.has_fenced_scene() {
            if !durable
                || close
                || !passages.is_empty()
                || !replacements.is_empty()
                || (teleport.is_some()
                    && scene_observations
                        .iter()
                        .any(|(moving, _, _)| *moving == actor))
            {
                return UseDisposition::Rejected;
            }
            if let Some(proof) = scene_moves.as_ref()
                && runtime
                    .stage_source_scene_relocations(proof.clone())
                    .is_err()
            {
                return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            };
            Some(scene)
        } else {
            None
        };
        let paid_scene = if callback.key == super::paid_projection::DREAD_LORD_SCROLL {
            let (QuestCause::Use(payment), Some(projection), Some(delay)) =
                (cause, projection.as_mut(), callback.effects.reset_after_ms)
            else {
                return UseDisposition::Rejected;
            };
            if !durable
                || close
                || scene_moves.is_some()
                || !passages.is_empty()
                || !replacements.is_empty()
            {
                return UseDisposition::Rejected;
            }
            let QuestCallbackProjection::Scene { mutations, .. } = projection else {
                return UseDisposition::Rejected;
            };
            let [
                crate::map::facts::QuestSceneMutation::Create {
                    payment: identity,
                    passable: true,
                    ..
                },
            ] = mutations.as_mut_slice()
            else {
                return UseDisposition::Rejected;
            };
            *identity = Some(payment);
            let Some(scene) =
                map.facts
                    .stage_timed_scene_creation(key, expected_revision, after, projection)
            else {
                return UseDisposition::Rejected;
            };
            Some((scene, u64::from(delay) * 1_000))
        } else {
            None
        };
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
                return UseDisposition::Rejected;
            }
            let Some(reserved) = map
                .facts
                .reserve_source_boss_lever(key, expected_revision, after)
            else {
                return UseDisposition::Rejected;
            };
            Some(reserved)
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
                return UseDisposition::Rejected;
            }
            let Some(staged) = map.facts.stage_timed_item_placement(
                key,
                expected_revision,
                after,
                placement.appearance,
            ) else {
                return UseDisposition::Rejected;
            };
            Some((staged, u64::from(placement.lifetime_ms) * 1_000))
        } else {
            None
        };
        let mut nest_spawn = None;
        if durable {
            let (Some(fence), Some(slot), Some(catalogue)) =
                (fence, slot, self.quest_catalogue.as_ref())
            else {
                return UseDisposition::Rejected;
            };
            let paid_arrivals = if !may_debit(callback) {
                Vec::new()
            } else if let Some(plan) = &party {
                let Some(arrivals) = plan.paid_arrivals(self, runtime, states) else {
                    return UseDisposition::Rejected;
                };
                arrivals
            } else if let Some(proof) = &teleport {
                let Some(arrival) = self.paid_arrival(runtime, states, session, proof) else {
                    return UseDisposition::Rejected;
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
            let mut tomb_turn = if callback.key
                == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY
            {
                let QuestCause::Use(command) = cause else {
                    return UseDisposition::Rejected;
                };
                let Some(turn) = self.reserve_tomb_entry(runtime, actor, command, fence, callback)
                else {
                    return UseDisposition::Rejected;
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
                    ingress_settled: false,
                    participants: party.as_ref().map_or_else(Vec::new, |plan| plan.sessions()),
                    flame_effect_sent: false,
                    projection_target: None,
                    selected_tool: None,
                    fenced_scene: None,
                    gate_admitted: false,
                    nest_spawn: None,
                    tomb: None,
                });
                if let Some(actors) = tomb_turn.as_ref().and_then(|turn| turn.affected()) {
                    if record
                        .tomb
                        .as_ref()
                        .is_some_and(|original| original.actors != actors)
                    {
                        pending.remove(&session);
                        drop(pending);
                        self.schedule_quest_refresh(session);
                        return UseDisposition::StaleState;
                    }
                    record
                        .tomb
                        .get_or_insert_with(|| definition_target::PendingTomb::new(actors));
                }
                record.projection_target = projection_target;
                record.fenced_scene.clone_from(&fenced_scene);
                // The tool is bound with the first durable context. A replay keeps
                // that exact binding instead of the replaying caller's tool.
                if record.context.is_none() {
                    if callback
                        .key
                        .starts_with("oteryn:quest-callback/spike/nest-")
                        && let QuestCause::Use(command) = cause
                    {
                        use std::hash::{BuildHasher, RandomState};
                        static DRAW: OnceLock<RandomState> = OnceLock::new();
                        let draw = 1
                            + (DRAW.get_or_init(RandomState::new).hash_one((command, key)) % 100)
                                as u8;
                        #[cfg(test)]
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
                    record.context.get_or_insert(context).clone(),
                    record.selected_tool.clone(),
                    record.paid_arrivals.clone(),
                    recovering_offering,
                    record.tomb.clone(),
                )
            } else {
                return UseDisposition::Rejected;
            };
            let (context, selected_tool, paid_arrivals, recovering_offering, tomb) = context;
            let context = if let Some((source, intent)) = selected_tool {
                let Some(context) = context.with_selected_tool_for(
                    source,
                    intent,
                    callback.effects.direct_use_area.is_some(),
                ) else {
                    return UseDisposition::Rejected;
                };
                context
            } else {
                context.into()
            };
            let context = context.with_paid_arrivals(paid_arrivals);
            let reward_weights = self
                .active_generation
                .and_then(|g| g.native_gameplay())
                .map(|native| {
                    crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                        .with_wheel(self.premium_coordinator)
                });
            let condition_proof = if callback.effects.requires_item_disguise.is_some() {
                let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                    return UseDisposition::Rejected;
                };
                let Some(current) = states.get(runtime, actor, session) else {
                    return UseDisposition::Rejected;
                };
                let Some(proof) = crate::durability::reward_claim_mint::QuestActorConditionProof::read_world_current(
                    runtime, actor, fence, cause, &callback.key, native, current.owned_conditions(), self.owner_now().get(),
                ) else { return UseDisposition::Rejected; };
                Some(proof)
            } else {
                None
            };
            let reward_admission = if callback.has_item_reward()
                || callback.effects.requires_item_disguise.is_some()
            {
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
                        return UseDisposition::Rejected;
                    };
                    let Some(record) = records.get_mut(&session) else {
                        return UseDisposition::Rejected;
                    };
                    if record.flame.is_none() {
                        record.flame = super::rotten_flame::qualify(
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
                        return UseDisposition::Rejected;
                    };
                    Some(input)
                } else {
                    None
                };
            let deployment = if deploy {
                let target = match projection.as_ref() {
                    Some(QuestCallbackProjection::TimedTargetTransform {
                        key,
                        expected,
                        after,
                        ..
                    }) => Some((*key, *expected, *after)),
                    None => None,
                    _ => return UseDisposition::Rejected,
                };
                let Some(objects) = map
                    .facts
                    .reserve_encounter_objects((key, expected_revision, after), target)
                else {
                    self.states
                        .quest_callbacks
                        .release_unstaged_encounter(session);
                    return UseDisposition::Rejected;
                };
                let Some(reservation) = personal_reservation.as_mut() else {
                    return UseDisposition::Rejected;
                };
                let native = match self.stage_encounter_deployment(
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
                    return UseDisposition::Rejected;
                };
                let Some(record) = pending.get_mut(&session) else {
                    return UseDisposition::Rejected;
                };
                let participants = native.participant_sessions().collect::<Vec<_>>();
                if !record.participants.is_empty() && record.participants != participants {
                    return UseDisposition::Rejected;
                }
                record.participants.clone_from(&participants);
                // This staging validates allocation and placement. Its carrier
                // snapshot is valid only during the current runtime turn.
                let positions = native.participant_positions().to_vec();
                drop(native);
                Some((objects, participants, positions))
            } else {
                None
            };
            let Some(current) = CallbackPlacement::capture(
                runtime,
                actor,
                session,
                expected,
                (key, expected_revision),
            ) else {
                return UseDisposition::StaleState;
            };
            if let (Some(guard), Some(tomb)) = (&mut tomb_turn, &tomb)
                && !tomb.retain(guard)
            {
                return UseDisposition::Rejected;
            }
            drop(states_guard);
            drop(runtime_guard);
            #[cfg(test)]
            if matches!(
                callback.key.as_str(),
                "oteryn:quest-callback/qc-twenty-miles-pile-1"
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
            runtime_guard = self.runtime.lock().await;
            states_guard = self.states.spell_states.lock().await;
            let runtime = &mut *runtime_guard;
            let states = &mut *states_guard;
            if let Some(tomb) = &tomb {
                #[cfg(test)]
                if matches!(&outcome, Ok(QuestTransitionOutcome::Committed(_)))
                    && self
                        .states
                        .quest_callbacks
                        .interrupt_after_commit
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return UseDisposition::Rejected;
                }
                if matches!(&outcome, Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(_))) {
                    return UseDisposition::Rejected;
                }
                tomb.release(runtime);
            }
            if !current.matches(runtime, map) {
                return UseDisposition::StaleState;
            }
            if let Some((objects, participants, positions)) = deployment
                && matches!(
                    &outcome,
                    Ok(QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_))
                )
            {
                #[cfg(test)]
                if self
                    .states
                    .quest_callbacks
                    .interrupt_after_commit
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return UseDisposition::Rejected;
                }
                let Some(reservation) = personal_reservation.as_mut() else {
                    return UseDisposition::Rejected;
                };
                let native = match self.stage_encounter_deployment(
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
                    Err(disposition) => return disposition,
                };
                if native.participant_positions() != positions
                    || !native.participant_sessions().eq(participants)
                {
                    return UseDisposition::StaleState;
                }
                self.publish_staged_encounter(
                    native,
                    states,
                    map,
                    objects,
                    personal_reservation.as_mut(),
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

            #[cfg(test)]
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
                    if let Some(plan) = resonance {
                        if fresh || recovering_ritual {
                            let speech = if let Some(plan) = plan {
                                self.publish_shared_ritual(states, plan);
                                "PRRRROOOOOAAAAAHHHH!!!"
                            } else {
                                "PRRRR...*crackle*"
                            };
                            self.states.chat.publish_quest_speech(runtime, actor, session, speech);
                        }
                        self.apply_committed_quest_copy(session, fresh, committed);
                        self.states.loop_ground.invalidate();
                        self.schedule_quest_refresh(session);
                        if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                            records.remove(&session);
                        }
                        return UseDisposition::Committed;
                    }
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
                    fresh_effects = fresh;
                    if fresh && let Some(prepared) = transient {
                        self.publish_transient_spawn(runtime, states, map, callback, prepared);
                    }
                    if fresh {
                        committed_effect = callback.committed_effect(&committed.changes);
                        success_message = committed.hoard_reward.as_deref()
                            .and_then(super::committed_copy::hoard_message)
                            .or_else(|| committed.reward_roll
                                .and_then(|ticket| callback.effects.reward_draw.as_ref()?.outcome(ticket))
                                .map(|entry| entry.message.clone()))
                            .or_else(|| callback.committed_message(&committed.changes).map(str::to_owned));
                        // Crystal action_mead.lua:8-11 says both lines on the winning sip.
                        if callback.native_rule == Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::BarbarianMead)
                            && committed.changes.iter().any(|change|
                                change.track == oteryn_gameplay_quests::quest::barbarian_mead::TRACKS[0]
                                    && change.before == 2 && change.after == 3)
                        {
                            success_preface = Some("The world seems to spin but you manage to stay on your feet.");
                        }
                    }
                    #[cfg(test)]
                    if self.states.quest_callbacks.interrupt_after_commit.swap(false, std::sync::atomic::Ordering::AcqRel) {
                        return UseDisposition::Rejected;
                    }
                    if fresh
                        && callback.native_rule == Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::BarbarianMead)
                        && let QuestCause::Use(command) = cause {
                        self.project_mead_blackout(runtime,states,actor,command,&committed.changes,map);
                    }
                    if fresh && let Some(spawn) = &callback.effects.actor_relative_spawn {
                        self.spawn_relative_quest_creature(runtime, map, actor, spawn);
                    }
                    self.apply_committed_quest_copy(session, fresh, committed);
                    if shared_offering {
                        if fresh || recovering_offering {
                            self.publish_encounter_offering(runtime, map, key, expected_revision, &states.owner_wake);
                        }
                        if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                            pending.remove(&session);
                        }
                        return UseDisposition::Committed;
                    }
                    if fresh && let Some(chance) = &callback.effects.reward_chance {
                        let (speech, effect) = chance.feedback(&committed.changes);
                        self.states.chat.publish_quest_speech(runtime, actor, session, speech);
                        if let Some(at) = native(expected.position()) {
                            map.facts.emit_movement_effect(at, effect);
                        }
                    }
                    if callback.effects.encounter.is_some()
                        && !deploy
                        && !self.refresh_grizzly_kill_snapshot_in_turn(runtime, session)
                    {
                        self.schedule_quest_refresh(session);
                        return UseDisposition::Rejected;
                    }
                    if let Ok(attack) = self.states.attack.try_lock() {
                        let queue = attack.kills();
                        if callback.effects.encounter.is_none() {
                            self.refresh_grizzly_kill_snapshot_in_runtime(runtime, session, queue);
                        }
                        self.refresh_native_objective_snapshot_in_runtime(runtime, session, queue);
                    }
                    self.states.loop_ground.invalidate();
                    self.schedule_quest_refresh(session);
                }
                Err(ref error) if matches!(error, crate::durability::character_progression::CharacterProgressionError::Unavailable(_)) => {
                    #[cfg(test)]
                    eprintln!("quest callback {} unavailable: {error:?}", callback.key);
                    // A storage error can hide a committed receipt; reconcile its original cause.
                    return UseDisposition::Rejected;
                }
                Ok(QuestTransitionOutcome::Refused(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch))
                    if flame.as_ref().and_then(|input|input.no_change()).is_some() => {
                    if flame.as_ref().and_then(|input|input.no_change())==Some(crate::durability::quest_state::rotten_flame::FlameNoChange::AlreadyActive){
                        self.states.chat.push_quest_feedback(session,"This flame has already been activated.");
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
                refusal => {
                    if oteryn_gameplay_quests::quest::death_objectives::load().is_ok_and(|objectives|
                        objectives.iter().any(|objective| objective.quest == callback.quest && objective.guardian.is_some()))
                    {
                        self.schedule_quest_refresh(session);
                    }
                    if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                        pending.remove(&session);
                    }
                    if callback.key == world_callbacks::OUTFOX_CACHE
                        && matches!(refusal, Ok(QuestTransitionOutcome::Refused(
                            oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch
                        )))
                        && let Ok(Some(claim)) = world_callbacks::legacy_world_claim(callback)
                    {
                        drop(states_guard);
                        drop(runtime_guard);
                        let claimed = self.root.reward_claim_is_claimed(
                            self.character, self.holder, fence.item_fence(), claim.key.clone()
                        ).await.is_ok_and(|claimed| claimed);
                        if claimed {
                            return UseDisposition::NothingToUse;
                        }
                        if !current.matches(&*self.runtime.lock().await, map) {
                            return UseDisposition::StaleState;
                        }
                    }
                    // Returning STEP callbacks emit their refusal after restoring
                    // the origin in refuse_quest_step. Only one owner emits it.
                    if (callback.trigger != Trigger::StepIn || !callback.return_on_failure)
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
                    return UseDisposition::Rejected;
                }
            }
        }
        let runtime = &mut *runtime_guard;
        let states = &mut *states_guard;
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
        if deploy {
            if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
                pending.remove(&session);
            }
            if let Some(message) = success_message {
                self.states.chat.push_quest_feedback(session, &message);
            }
            return UseDisposition::Committed;
        }
        let merchant_projected = if callback.effects.encounter.is_some() && !close {
            let disposition = if let Some(kind) = coffin {
                self.deliver_coffin(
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
                    permit,
                    fence,
                    personal_reservation.as_mut(),
                    kind,
                )
                .await
            } else {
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
        if let Some(input) = flame {
            if !super::rotten_flame::publish(runtime, map, &input) {
                return UseDisposition::Rejected;
            }
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return UseDisposition::Rejected;
            };
            let Some(record) = records.get_mut(&session) else {
                return UseDisposition::Rejected;
            };
            if !record.flame_effect_sent {
                let Some(at) = native(expected.position()) else {
                    return UseDisposition::Rejected;
                };
                if !map.facts.emit_movement_effect(at, 13) {
                    return UseDisposition::Rejected;
                }
                record.flame_effect_sent = true;
            }
        } else {
            // Durable admission may wait on PostgreSQL. Start source reset/regrowth
            // at publication, so commit latency cannot consume its visible lifetime.
            // Readset projections carry the same timer for the Children lever owner.
            if paid_scene.is_none()
                && !close
                && let Some(delay) = callback.effects.reset_after_ms.or_else(|| {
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
                    return UseDisposition::Rejected;
                };
                let published = self.owner_now().get();
                let Some(deadline) = published.checked_add(u64::from(delay) * 1_000) else {
                    return UseDisposition::Exhausted;
                };
                *due = deadline;
                if let Some((source_due, _)) = source_timer {
                    let Some(delay) = callback.effects.reset_after_ms else {
                        return UseDisposition::Rejected;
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
                let Some(deadline) = self.owner_now().get().checked_add(300_000_000) else {
                    return UseDisposition::Exhausted;
                };
                *due = deadline;
            }
            // Personal gifts and legacy telescope completion leave the shared object intact.
            // Scene changes and shared-world progress still publish their revision.
            let personal_claim_preserves_object = (callback.has_item_reward()
                || callback.effects.transient_spawn.is_some()
                || callback.key == "oteryn:quest-callback/m09-treasure-telescope-legacy")
                && callback.effects.item_reward_cycle.is_none()
                && !callback.effects.item_reward_per_use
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
            let apply_scene = || {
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
            if let Some(staged) = direct_placement {
                staged.publish();
            } else if let Some(transform) = source_transform {
                transform.publish();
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
                    return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                };
                let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                    return UseDisposition::Rejected;
                };
                // Any Character transition is already settled. The item
                // batch now owns reconciliation of the staged scene.
                records.remove(&session);
                *publication = Some(super::scene_items::ScenePublication {
                    map: scene,
                    expected,
                    revision: expected_revision,
                    fresh_effects,
                    success_message,
                });
                return UseDisposition::Committed;
            } else if let Some(proof) = scene_moves {
                let committed = match runtime.commit_source_scene_relocations(proof, apply_scene) {
                    Ok(committed) => committed,
                    Err(error) => {
                        #[cfg(test)]
                        eprintln!("QUEST_SCENE_REFUSED commit close={close} error={error:?}");
                        let _ = error;
                        return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
                };
                if native.install_companion_policies(runtime).is_err() {
                    return UseDisposition::Rejected;
                }
                let Ok(policy) = runtime.companion_policy(creature) else {
                    return UseDisposition::Rejected;
                };
                let monster = (creature, policy.maximum_health, expected.position());
                if runtime
                    .commit_quest_creature_spawn_with_projection(&[monster], apply_scene)
                    .is_err()
                {
                    return UseDisposition::Rejected;
                }
            } else if !merchant_projected
                && !callback.is_read_only()
                && callback.step_any().is_none()
                && !personal_claim_preserves_object
                && callback.effects.timed_obstruction.is_none()
                && callback.effects.item_reward_cooldown.is_none()
                && !(if wave.monsters.is_empty() {
                    apply_scene()
                } else {
                    runtime
                        .commit_quest_creature_spawn_with_projection(&wave.monsters, apply_scene)
                        .is_ok()
                })
            {
                return UseDisposition::Rejected;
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
            return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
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
                    return UseDisposition::Rejected;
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
                return UseDisposition::Rejected;
            };
            // Crystal 201189f data-global/scripts/actions/other/dryad_garden.lua:18-19:
            // publish at the committed destination, never at the source or on refusal.
            if matches!(
                callback.key.as_str(),
                "oteryn:quest-callback/dryad-garden-enter"
                    | "oteryn:quest-callback/dryad-garden-leave"
            ) {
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
        if let Some(action) = room_action.as_ref()
            && !states.encounter_phases.interact(
                runtime,
                (actor, session),
                action,
                action_time,
                true,
            )
        {
            return UseDisposition::Rejected;
        }
        if callback.effects.loot_merchant {
            map.facts.emit_movement_effect(pos, 46);
        }
        if let Some(magic) = &callback.effects.magic
            && (callback.effects.transient_spawn.is_none() || fresh_effects)
        {
            map.facts
                .emit_movement_effect(magic.position.map_or(pos, tile), magic.effect);
        }
        if let Some(effect) = callback
            .effects
            .teleport_effect
            .or_else(|| callback.starts_merchant_wave().then_some(45))
            && callback.step_any().is_none()
            && let Some(destination) = callback.teleport
        {
            map.facts.emit_movement_effect(tile(destination), effect);
        }
        if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
            pending.remove(&session);
        }
        if fresh_effects && callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE
        {
            for (x, y) in oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITION_POSITIONS {
                map.facts.emit_movement_effect(
                    crate::map::overlay::TilePos { x, y, floor: -9 },
                    oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITION_EFFECT,
                );
            }
        }
        for position in restored_trees {
            map.facts.emit_movement_effect(position, 13);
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
            self.states.chat.push_quest_feedback(session, message);
        }
        if fresh_effects && let Some(speech) = &callback.effects.player_speech {
            self.states
                .chat
                .publish_quest_speech(runtime, actor, session, speech);
        }
        if let Some(message) = success_message {
            self.states.chat.push_quest_feedback(session, &message);
        }
        UseDisposition::Committed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_removal_reserves_source_and_resets_at_publication() {
        let mut projection = QuestCallbackProjection::TimedRemoval {
            due: 100,
            restore: crate::map::view::EntryFacts {
                definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(
                    std::num::NonZeroU32::MIN,
                ),
                terrain_kind: None,
                appearance_id: 132,
                blocks_projectile: false,
                pickupable: false,
                bound: true,
                count: 1,
                sub_type: 0,
            },
        };
        assert_eq!(
            shared_projection_target(Some(&projection), 42),
            Ok(Some(42))
        );
        refresh_source_reset(Some(&mut projection), 200);
        assert!(matches!(
            projection,
            QuestCallbackProjection::TimedRemoval { due: 200, .. }
        ));
    }
}
