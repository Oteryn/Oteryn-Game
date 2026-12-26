//! Mirror of `gameplay_transport::quest_callbacks` in `oteryn-gameplay-dispatch`.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::quest_world_callback::may_debit;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::admission::{
    character_fence_required, stateless_observation_required,
};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    CLEARING, Pending, ROUTES, local, matches, native, native_source_matches, shared_added_source,
    tile,
};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, Trigger};
use oteryn_gameplay_quests::quest::{first_pull, world_callbacks};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
pub mod admission;
pub mod amphoras;
pub mod annihilator;
pub mod callback_gates;
pub mod clear_area;
pub mod committed_copy;
pub mod condition;
pub mod conditional_cells;
pub mod cook_quest;
pub mod corpse_rewards;
pub mod creature_effects;
pub mod creature_removal;
pub mod daily_world_gates;
pub mod definition_target;
pub mod demon_helmet_plates;
pub mod dreamer_carrot;
pub mod dreamer_puzzles;
pub mod effects;
pub mod encounter;
pub mod endurance;
pub mod entry_cooldowns;
pub mod erayo;
pub mod execute;
pub mod fireworks;
pub mod fuses;
pub mod gathering;
pub mod goblin_elevator;
pub mod ground_stack;
pub mod harm_wards;
pub mod live_targets;
pub mod maior;
pub mod make_believe;
pub mod mead;
pub mod monsters;
pub mod mummy;
pub mod nearby_credit;
pub mod paid_projection;
pub mod party_transfer;
pub mod personal_trial;
pub mod phase;
pub mod phosphorus;
pub mod phosphorus_selection;
pub mod plain_uses;
pub mod puzzle;
pub mod pythius_portal;
pub mod rafzane_elevator;
pub mod refusal;
pub mod reward_door;
pub mod rotten_flame;
pub mod scene;
pub mod scene_actors;
pub mod scene_items;
pub mod scheduler;
pub mod script_actors;
pub mod script_players;
pub mod scripts;
pub mod serpentine_lever;
pub mod shared_gate;
pub mod shared_latch;
pub mod soul_war_reward;
pub mod source_transforms;
pub mod startup_transforms;
pub mod survey;
pub mod target_range;
pub mod temporary_portal;
pub mod threatened_dreams;
pub mod timed_encounter;
pub mod timed_passages;
pub mod timira;
pub mod timira_bonus;
pub mod vintage;
pub mod vitals;
pub mod wave;
pub mod worn_exchange;

#[derive(Default)]
pub struct QuestToolUse<'a> {
    pub direct: bool,
    pub explicit_target: bool,
    pub tool_definition: Option<&'a str>,
    pub selected_tool: Option<([u8; 16], Vec<u8>)>,
    /// The selected weapon's attack for a rolled weapon-destruction source.
    pub weapon_attack: Option<i32>,
    /// The row for a tool that no other row takes, put on the used object.
    pub unmatched: Option<&'a Callback>,
}

pub fn changes_carried_items(callback: &Callback) -> bool {
    may_debit(callback)
        || callback.item_reward().is_some()
        || callback
            .monk_reward
            .as_ref()
            .is_some_and(|reward| reward.item_source_id.is_some())
}

pub fn step_command(
    actor: ExactActorRef,
    session: GameSessionId,
    revision: u64,
    epoch: u64,
) -> Option<CommandRef> {
    use sha2::Digest;
    use sha2::Sha256;
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-world-step:v1")
        .chain_update(actor.placement_identity())
        .chain_update(epoch.to_be_bytes())
        .chain_update(revision.to_be_bytes())
        .finalize();
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    // The full actor, movement revision and epoch also enter the durable binding:
    // a compact-id collision refuses, rather than replaying another step's reward.
    CommandId::new(u64::from_be_bytes(id).max(1))
        .ok()
        .map(|id| CommandRef::new(session, id))
}

pub fn stage_quest_step_stairhop(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) {
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;
    // Crystal player.cpp:11698 applies pacification on teleport or a floor change.
    if let Some(state) = states.get_mut(runtime, actor, session) {
        let until = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            now.saturating_add(STAIRHOP_MICROS),
        );
        state
            .cooldowns
            .groups
            .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub type CallbackGuards<'a> = (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
);

pub struct ReadOnlyGate {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub expected: MovementPositionSnapshot,
    pub callback: String,
}

/// A World observation is retained only until the native actor/object CAS. It is
/// neither a persisted permission nor a movement grant.
pub struct ObservedWorldCallback {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub expected: MovementPositionSnapshot,
    pub key: u64,
    pub revision: u64,
    pub callback: String,
    pub context: QuestWorldContext,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn owns_lured_damselfly(
        &self,
        runtime: &ChannelRuntimeV1,
        entrant: (ExactActorRef, GameSessionId),
        creature: ExactActorRef,
    ) -> bool {
        self.states
            .quest_callbacks
            .timed
            .lock()
            .is_ok_and(|pending| {
                pending.iter().any(|occurrence| {
                    occurrence.owns_lured_damselfly(
                        runtime,
                        entrant,
                        creature,
                        self.owner_now().get(),
                    )
                })
            })
    }
}

/// Whether a step on this callback works on stored items.
pub fn takes_stored_items(callback: &Callback) -> bool {
    changes_carried_items(callback) || world_callbacks::phase::sea_ear_route(callback).is_some()
}

/// Parses the static tables that the first STEP of a Channel reads. Boot calls
/// this, so no player pays the parse while a STEP holds the durability holder,
/// and broken callback content refuses the boot instead of leaving no callbacks.
pub fn load_step_content() -> Result<(), String> {
    world_callbacks::embedded_callbacks()?;
    if ROUTES.first_unique > ROUTES.last_unique
        || CLEARING.min.floor != CLEARING.max.floor
        || CLEARING.min.x > CLEARING.max.x
        || CLEARING.min.y > CLEARING.max.y
    {
        return Err("invalid quest placement range".to_owned());
    }
    crate::movement::speed::StepSpeedTable::embedded()
        .map(|_| ())
        .ok_or_else(|| "step speed table".to_owned())
}

#[cfg(any(test, feature = "test-support"))]
pub fn held_counterspell_step_ins() -> Result<Vec<Callback>, serde_json::Error> {
    #[derive(serde::Deserialize)]
    struct Fixture {
        callbacks: Vec<Callback>,
    }
    serde_json::from_str::<Fixture>(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/world-callbacks-held/counterspell-step-ins.json"
    )))
    .map(|fixture| fixture.callbacks)
}

pub fn unique_eligible<'a>(
    candidates: impl IntoIterator<Item = &'a Callback>,
    tracks: &std::collections::BTreeMap<String, i64>,
    actor_at: Option<MovementLocalPosition>,
) -> Option<&'a Callback> {
    unique_eligible_at(candidates, tracks, actor_at, None)
}

pub fn unique_eligible_at<'a>(
    candidates: impl IntoIterator<Item = &'a Callback>,
    tracks: &std::collections::BTreeMap<String, i64>,
    actor_at: Option<MovementLocalPosition>,
    database_now: Option<i64>,
) -> Option<&'a Callback> {
    let mut candidates = candidates.into_iter().peekable();
    let first = candidates.next()?;
    let second = candidates.next();
    let passes_storage = |callback: &&Callback| {
        callback.storage.iter().all(|storage| {
            (storage.minimum..=storage.maximum)
                .contains(&tracks.get(&storage.track).copied().unwrap_or(-1))
        })
    };
    if let Some(second) = second
        && candidates.peek().is_none()
        && let Some((authored, supplemental)) = ape_city_route_pair(first, second)
    {
        // The saved route owns the placement even when its use gate is closed.
        // Falling through then could grant the other route's reward or bypass its switches.
        let stage = tracks.get(ROUTES.ape_stage).copied().unwrap_or_default();
        let selected = if stage > 0 { authored } else { supplemental };
        return passes_storage(&selected).then_some(selected);
    }
    let mut eligible = std::iter::once(first)
        .chain(second)
        .chain(candidates)
        .filter(passes_storage);
    let selected = eligible.next()?;
    let Some(alternative) = eligible.next() else {
        return Some(selected);
    };
    if eligible.next().is_some() {
        return None;
    }
    // The native inscription supplies the milestone when both scroll routes qualify.
    for (native, tales) in [(selected, alternative), (alternative, selected)] {
        if let Some(animal) = native.key.strip_prefix(ROUTES.inscription)
            && ROUTES.animals.contains(&animal)
            && tales.key.strip_prefix(ROUTES.sign) == Some(animal)
        {
            return Some(native);
        }
    }
    if let Some(step) = first_pull::step(selected, alternative) {
        return Some(step);
    }
    // The original east door also serves the earlier palace route. An admitted
    // Tides hunter on the Aster staging side may enter the current fight.

    for (aster, palace) in [(selected, alternative), (alternative, selected)] {
        if aster.key == ROUTES.aster && palace.key == ROUTES.palace_door {
            return Some(
                if actor_at.is_some_and(|at| {
                    aster.effects.encounter.as_ref().is_some_and(|encounter| {
                        encounter
                            .players
                            .iter()
                            .any(|player| local(player.from) == at)
                    })
                }) {
                    aster
                } else {
                    palace
                },
            );
        }
    }
    // The fire door and Orchid share a placement. Only the Orchid staging
    // tile can start that encounter; the chamber side still opens the door.

    let (door, orchid) = if selected.key == ROUTES.fire_door && alternative.key == ROUTES.orchid {
        (selected, alternative)
    } else if alternative.key == ROUTES.fire_door && selected.key == ROUTES.orchid {
        (alternative, selected)
    } else {
        return [(selected, alternative), (alternative, selected)]
            .into_iter()
            .find_map(|(legacy, preferred)| {
                (ROUTES.preferred.get(legacy.key.as_str()).copied() == Some(preferred.key.as_str()))
                    .then_some(preferred)
            });
    };
    let at_staging = orchid.effects.encounter.as_ref().is_some_and(|encounter| {
        encounter
            .players
            .iter()
            .any(|member| actor_at == Some(local(member.from)))
    });
    if at_staging
        && let Some(now) = database_now
        && orchid.operations().all(|operation| {
            use oteryn_gameplay_quests::quest::reward_callbacks::StateCondition;
            match operation.from {
                StateCondition::ElapsedAtLeast { seconds } => tracks
                    .get(&operation.track)
                    .is_some_and(|last| now.saturating_sub(*last) >= i64::from(seconds)),
                _ => true,
            }
        })
    {
        Some(orchid)
    } else {
        Some(door)
    }
}

pub fn ape_city_route_pair<'a>(
    first: &'a Callback,
    second: &'a Callback,
) -> Option<(&'a Callback, &'a Callback)> {
    let (authored, supplemental) = if first.key.starts_with(ROUTES.authored) {
        (first, second)
    } else {
        (second, first)
    };
    let authored_source = authored.key.strip_prefix(ROUTES.authored)?;
    let supplemental_source = supplemental.key.strip_prefix(ROUTES.supplemental)?;
    let counterpart = *ROUTES.ape_pairs.get(authored_source)?;
    (supplemental_source == counterpart).then_some((authored, supplemental))
}

// Retain published keys for receipt reconciliation. Fresh USE has one owner
// for each of these chests when both source programmes are loaded.
pub fn superseded_chest(callback: &Callback, callbacks: &[Callback]) -> bool {
    let Some(&owner) = ROUTES.chest_owners.get(callback.key.as_str()) else {
        return false;
    };
    callbacks.iter().any(|candidate| candidate.key == owner)
}

/// Whether something can fly from here to there: every tile between the two lets it pass.
pub fn free_line(map: &BundleMap, from: MovementLocalPosition, to: TilePos) -> bool {
    use crate::map::view;
    let to = MovementLocalPosition {
        x: i32::from(to.x),
        y: i32::from(to.y),
        floor: -i16::from(to.floor),
    };
    crate::spell::world_execution::source_sight_steps(from, to).is_ok_and(|steps| {
        steps.into_iter().all(|(between, exempt)| {
            exempt
                || native(between).is_some_and(|at| {
                    view::compose_tile(&map.overlay, &map.facts, at)
                        .is_ok_and(|tile| view::RoofFacts::of(tile.as_ref()).look_through)
                })
        })
    })
}

pub fn callback_source_entry(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<(TilePos, EntryFacts)> {
    if callback.effects.loot_merchant
        || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
    {
        return shared_added_source(map, callback, key);
    }
    let (pos, ordinal) = crate::map::view::placement_of(key)?;
    let base = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (id, _) = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))?;
    Some((pos, map.facts.base_entry(pos, ordinal, *id)?))
}

/// Whether a USE of this base object may belong to a quest or to a passage of its own. Known
/// from Content and memory. Wide on purpose: stage, activation and tool are not asked here.
pub fn claims_use(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    map: &BundleMap,
    position: TilePos,
    key: u64,
) -> bool {
    use oteryn_gameplay_domain::domain::soulpit::PassageTrigger;
    use oteryn_gameplay_domain::domain::soulpit::soulpit_passage;
    crate::gameplay_transport::quest_callbacks::rafzane_elevator::is_winch(position)
        || soulpit_passage(PassageTrigger::Use, position).is_some()
        || (ROUTES.first_unique..=ROUTES.last_unique).any(|unique| {
            map.facts
                .quest_callback_matches(key, Some(unique), None, None)
        })
        || map.facts.mummy_jar_step(map.overlay.base(), key).is_some()
        || owner.scene_receipt_pending(map, key)
        || owner
            .host
            .callback_content()
            .iter()
            .any(|callback| callback.trigger == Trigger::Use && matches(map, callback, key))
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static ROOKIE_REVISION_WAIT: std::sync::Arc<tokio::sync::Notify>;
    pub static ROOKIE_SNAPSHOT_WAIT: std::sync::Arc<tokio::sync::Notify>;
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn calendar_admits(&self, callback: &Callback) -> bool {
        callback.effects.annual_window.is_none_or(|window| {
            let millis =
                oteryn_gameplay_dispatch_core::gameplay_transport::character_info::unix_now_ms();
            #[cfg(any(test, feature = "test-support"))]
            let millis = self
                .root
                .advance_test_quest_clock(0)
                .ok()
                .and_then(|seconds| seconds.checked_mul(1000))
                .unwrap_or(millis);
            let (month, day) = crate::durability::world_event::changes::utc_month_day(millis);
            window.admits([month, day])
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_coffin_cohort_for_test(&self) -> Result<(), &'static str> {
        self.states.quest_callbacks.personal.clear_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_coffin_projection_for_test(
        &self,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        let mut pending = self
            .states
            .quest_callbacks
            .records
            .lock()
            .map_err(|_| "pending")?;
        pending
            .remove(&session)
            .ok_or("no interrupted projection")?;
        Ok(())
    }

    pub fn has_pending_quest_callback(&self, session: GameSessionId) -> bool {
        if self.states.grizzly_boss.has_pending(session)
            || self
                .states
                .quest_callbacks
                .mummy
                .lock()
                .map_or(true, |records| records.contains_key(&session))
            || self
                .states
                .quest_callbacks
                .scene_item_receipts
                .has_session(session)
            || self
                .states
                .quest_callbacks
                .ground_uses
                .lock()
                .map_or(true, |uses| uses.contains_key(&session))
        {
            return true;
        }
        self.states
            .quest_callbacks
            .soul_rewards
            .lock()
            .map_or(true, |p| p.contains_key(&session))
            || self
                .states
                .quest_callbacks
                .records
                .lock()
                .map_or(true, |p| {
                    p.contains_key(&session)
                        || p.values()
                            .any(|pending| pending.participants.contains(&session))
                })
    }

    pub fn callback_needs_end_path_settlement(&self, pending: &Pending) -> bool {
        pending.ground_actors.is_some()
            || self.host.callback_content().iter().any(|callback| {
                callback.key == pending.callback
                    && (may_debit(callback) || callback.effects.source_appearance.is_some())
            })
    }

    pub fn paid_callback_can_start(
        &self,
        session: GameSessionId,
        initiator: GameSessionId,
        source: impl FnOnce(&Pending) -> bool,
    ) -> bool {
        let callbacks = &self.states.quest_callbacks;
        !callbacks.closing(session)
            || callbacks
                .records
                .lock()
                .is_ok_and(|records| records.get(&initiator).is_some_and(source))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "native source identity and current source position remain explicit"
    )]
    pub async fn observe_stateless_world_callback(
        &self,
        permit: &SpellLanePermit,
        fence: Option<CurrentCharacterGameplayFence>,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        expected: Option<MovementPositionSnapshot>,
    ) -> Result<Option<ObservedWorldCallback>, UseDisposition> {
        if callback
            .world_requirements
            .iter()
            .any(|r| r.ground_stack.is_some())
        {
            let index = {
                let runtime = self.runtime.lock().await;
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
            };
            if self
                .host
                .loop_ground(map.overlay.base(), index)
                .await
                .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
        }
        if !stateless_observation_required(callback) {
            return Ok(None);
        }
        let Some(fence) = fence else {
            return Err(UseDisposition::Rejected);
        };
        let (snapshot, context) = {
            let runtime = self.runtime.lock().await;
            let snapshot = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            if runtime.owner_fence().is_err()
                || expected.is_some_and(|expected| expected != snapshot)
                || map.facts.object_revision(key) != revision
                || !matches(map, callback, key)
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return Err(UseDisposition::StaleState);
            }
            let context = QuestWorldContext {
                party: Vec::new(),
                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                content_revision: format!(
                    "sha256:{}",
                    hex(&runtime.content_pin().server_artifact_digest())
                ),
                placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: snapshot.revision(),
            };
            (snapshot, context)
        };
        let backend_callback = native(snapshot.position()).map_or_else(
            || callback.key.clone(),
            |at| {
                oteryn_gameplay_quests::quest::hive_access::observation_key(
                    &callback.key,
                    Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    },
                )
            },
        );
        // No runtime or spell-state guard is retained over this independent current query.
        // Only the derived observation key bypasses stage/scent for egress. The actual
        // callback key, selector, movement snapshot and source revision stay unchanged.
        if !matches!(
            self.root
                .observe_world_callback_gate(
                    self.character,
                    self.holder,
                    permit,
                    fence,
                    context.clone(),
                    backend_callback,
                )
                .await,
            Ok(true)
        ) {
            return Err(UseDisposition::Rejected);
        }
        Ok(Some(ObservedWorldCallback {
            actor,
            session,
            expected: snapshot,
            key,
            revision,
            callback: callback.key.clone(),
            context,
        }))
    }

    pub fn release_unadmitted_gate(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        expected: MovementPositionSnapshot,
        callback: &Callback,
        cause: QuestCause,
        object: (u64, u64),
    ) -> bool {
        if oteryn_gameplay_quests::quest::shared_switches::gate(&callback.key).is_some()
            && let Ok(mut records) = self.states.quest_callbacks.records.lock()
            && records.get(&session).is_some_and(|pending| {
                !pending.gate_admitted
                    && pending.actor == actor
                    && pending.expected == expected
                    && pending.cause == cause
                    && (pending.key, pending.revision) == object
                    && pending.callback == callback.key
            })
        {
            records.remove(&session);
            return true;
        }
        false
    }

    /// Both bare source USE and a carried tool on a source use the existing
    /// callback receipt owner, after the wire handle owner resolved the real ID.
    pub async fn use_shared_callback_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        target: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        intent: Option<&oteryn_protocol_oteryn::world_object::UseIntent>,
    ) -> Option<UseOutcome> {
        use crate::map::view::MapFacts;
        use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
        let key = match (source, target) {
            (_, Some(ItemKey::MapAdded(key))) => key,
            (Some(ItemKey::MapAdded(key)), None) => key,
            _ => return None,
        };
        let map = self.bundle_map()?;
        let (pos, _) = map.facts.movement_item(key)?;
        let callback = self
            .host
            .callback_content()
            .iter()
            .find(|callback| shared_added_source(map, callback, key).is_some())?;
        if callback.item_on_target.is_some() != target.is_some() {
            return Some(UseOutcome::rejected());
        }
        let selected_tool = if callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.selected_instance)
        {
            let (Some(ItemKey::Instance(instance)), Some(intent)) = (source, intent) else {
                return Some(UseOutcome::rejected());
            };
            let Ok(encoded) = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
            else {
                return Some(UseOutcome::rejected());
            };
            Some((instance, encoded))
        } else {
            None
        };
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let _ = pos;
        self.host
            .use_quest_callback_with_tool(
                actor,
                command,
                map,
                &WorldObjectTarget {
                    placement,
                    expected_revision: map.facts.object_revision(key),
                },
                QuestToolUse {
                    direct: false,
                    explicit_target: false,
                    tool_definition: None,
                    selected_tool,
                    weapon_attack: None,
                    unmatched: None,
                },
            )
            .await
    }

    pub async fn use_quest_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.host
            .use_quest_callback_with_tool(actor, command, map, target, QuestToolUse::default())
            .await
    }

    pub async fn apply_spike_transform(
        &self,
        callback: &Callback,
        result: UseDisposition,
        session: GameSessionId,
    ) {
        if result == UseDisposition::Committed && callback.key.starts_with(ROUTES.spike_transform) {
            self.refresh_quest_disguise(session).await;
        }
    }

    /// The ordinary step already holds the spell lane. Release its runtime guard before
    /// acquiring the quest revision slot, then compare the movement snapshot on re-entry.
    pub fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    ) {
        let Some(key) = placement_key(at, 0) else {
            return;
        };
        if map.facts.base_hidden(key) {
            return;
        }
        for callback in self.host.callback_content() {
            if callback.trigger == Trigger::AddItem
                && let Some(add) = &callback.effects.add_item
                && item.map_or(add.accepts_splash, |item| add.item == item)
                && add.fluid_subtype == subtype
                && matches(map, callback, key)
            {
                for cue in &add.magic {
                    map.facts
                        .emit_movement_effect(tile(cue.position), cue.effect);
                }
            }
        }
    }

    /// Before a climb at the ladder on `spot`. Unlike a step, a climb is not taken up again after
    /// its callbacks were put off, so what they need is saved first. `false`: it is not saved yet.
    pub async fn items_saved_for_steps_near(&self, session: GameSessionId, spot: TilePos) -> bool {
        let Some(journal) = self
            .states
            .journal
            .get()
            .filter(|journal| journal.owes_items(session))
        else {
            return true;
        };
        let Some(map) = self.bundle_map() else {
            return true;
        };
        // The player stands beside the ladder and comes out beside it, one floor up.
        let mut near = [spot.floor, spot.floor.saturating_add(1)]
            .into_iter()
            .flat_map(|floor| {
                (-1..=1).flat_map(move |dx| {
                    (-1..=1).filter_map(move |dy| {
                        Some(TilePos {
                            x: spot.x.checked_add_signed(dx)?,
                            y: spot.y.checked_add_signed(dy)?,
                            floor,
                        })
                    })
                })
            });
        let takes = near.any(|at| {
            let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
                return false;
            };
            (0..base.depths().iter().filter(|depth| **depth == 0).count())
                .filter_map(|ordinal| placement_key(at, u8::try_from(ordinal).ok()?))
                .any(|key| {
                    self.host.callback_content().iter().any(|callback| {
                        matches!(callback.trigger, Trigger::StepIn | Trigger::StepOut)
                            && takes_stored_items(callback)
                            && matches(map, callback, key)
                    })
                })
        });
        if takes {
            self.save_items_of(session).await;
        }
        !takes || !journal.owes_items(session)
    }

    pub fn is_mimar_floor_step(
        &self,
        origin: MovementLocalPosition,
        direction: crate::movement::CardinalStep,
    ) -> bool {
        let (dx, dy) = direction.delta();
        let target = || {
            native(MovementLocalPosition {
                x: origin.x.checked_add(dx)?,
                y: origin.y.checked_add(dy)?,
                floor: origin.floor,
            })
        };
        let (Some(at), Some(map)) = (target(), self.bundle_map()) else {
            return false;
        };
        let Some(key) = placement_key(at, 1) else {
            return false;
        };
        unchanged_step_source(map, at, key)
            && self.host.callback_content().iter().any(|callback| {
                oteryn_gameplay_quests::quest::make_believe::mimar_floor_portal(&callback.key)
                    && callback.trigger == Trigger::StepIn
                    && callback.return_on_failure
                    && matches(map, callback, key)
            })
    }

    pub async fn step_blocked_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        binding: (&Callback, u64),
    ) -> MovementPositionSnapshot {
        let position = self
            .run_step_quest_callbacks(permit, actor, session, origin, entered, Some(binding))
            .await;
        if position == entered
            && !oteryn_gameplay_dispatch_core::gameplay_transport::pending_holder_busy()
            && let Some(map) = self.bundle_map()
        {
            self.rollback_quest_step(actor, session, map, binding.0, entered, origin, true)
                .await
        } else {
            position
        }
    }

    pub async fn rollback_blocked_quest_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        callback: &Callback,
    ) -> MovementPositionSnapshot {
        if let Some(map) = self.bundle_map() {
            let (mut runtime, mut states) = self.host.lock_callback_guards().await;
            if states.current_cooldown_transport(actor, session, generation)
                && runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                && runtime.read_actor_position(actor) == Ok(entered)
            {
                self.refuse_quest_step(
                    None,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    map,
                    callback,
                    entered,
                    origin,
                    true,
                    None,
                );
            }
            runtime.read_actor_position(actor).unwrap_or(entered)
        } else {
            entered
        }
    }

    pub async fn run_step_quest_callbacks(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        binding: Option<(&Callback, u64)>,
    ) -> MovementPositionSnapshot {
        let entered = if origin.position() != entered.position() {
            self.host
                .step_quest_trigger(
                    permit,
                    actor,
                    session,
                    origin,
                    entered,
                    Trigger::StepOut,
                    None,
                    false,
                )
                .await
        } else {
            entered
        };
        if oteryn_gameplay_dispatch_core::gameplay_transport::pending_holder_busy() {
            return entered;
        }
        if binding.is_some() {
            return self
                .host
                .step_quest_trigger(
                    permit,
                    actor,
                    session,
                    origin,
                    entered,
                    Trigger::StepIn,
                    binding,
                    false,
                )
                .await;
        }
        let entered = self
            .host
            .step_arena_portal(permit, actor, session, origin, entered)
            .await;
        let entered = self
            .host
            .step_arena_exit(permit, actor, session, entered)
            .await;
        let entered = self
            .host
            .step_dynamic_quest_portal(permit, actor, session, origin, entered)
            .await;
        if let Some(arrived) = self
            .step_rotating_daily_passage(permit, actor, session, origin, entered)
            .await
        {
            if arrived.position() == entered.position() || arrived.position() == origin.position() {
                return arrived;
            }
            return self
                .host
                .step_quest_trigger(
                    permit,
                    actor,
                    session,
                    entered,
                    arrived,
                    Trigger::StepIn,
                    None,
                    true,
                )
                .await;
        }
        let entered = if origin.position() != entered.position() {
            self.step_vintage_gate(permit, actor, session, entered)
                .await
        } else {
            entered
        };
        if origin.position() != entered.position() {
            self.tread_vintage_vat(permit, actor, session, entered)
                .await;
        }
        let entered = self
            .host
            .step_quest_trigger(
                permit,
                actor,
                session,
                origin,
                entered,
                Trigger::StepIn,
                None,
                false,
            )
            .await;
        self.step_demon_helmet_plates(actor, session, origin, entered)
            .await;
        let entered = self.step_gathering(actor, session, origin, entered).await;
        let entered = self.step_scripts(actor, session, origin, entered).await;
        self.step_staggers(actor, session, origin, entered).await
    }

    pub async fn step_requirements_met(
        &self,
        callback: &Callback,
        origin: MovementPositionSnapshot,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::canonical_slot;
        use oteryn_gameplay_domain::domain::death::EquipmentSlot;
        use oteryn_gameplay_quests::quest::world_callbacks::StepEquipmentSlot;

        let Some(guard) = &callback.step_requirements else {
            return true;
        };
        let previous = native(origin.position()).map(|at| Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        });
        if !guard.matches_previous(previous) {
            return false;
        }
        let Some(required) = &guard.equipped else {
            return true;
        };
        // The caller holds the same lane permit as equipment moves. Read the
        // fenced equipment owner before locking the Channel for the callback.
        self.host
            .worn_equipment(actor, session)
            .await
            .is_some_and(|equipment| {
                equipment.items.iter().any(|item| {
                    let Some((slot, _)) = canonical_slot(item.slot) else {
                        return false;
                    };
                    let slot = match slot {
                        EquipmentSlot::Head => StepEquipmentSlot::Head,
                        EquipmentSlot::Necklace => StepEquipmentSlot::Necklace,
                        EquipmentSlot::Container => StepEquipmentSlot::Container,
                        EquipmentSlot::Armor => StepEquipmentSlot::Armor,
                        EquipmentSlot::RightHand => StepEquipmentSlot::RightHand,
                        EquipmentSlot::LeftHand => StepEquipmentSlot::LeftHand,
                        EquipmentSlot::Legs => StepEquipmentSlot::Legs,
                        EquipmentSlot::Feet => StepEquipmentSlot::Feet,
                        EquipmentSlot::Ring => StepEquipmentSlot::Ring,
                        EquipmentSlot::Ammo => StepEquipmentSlot::Ammo,
                    };
                    required.matches(slot, &item.definition.production_key)
                })
            })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the exact actor, session, movement snapshots and failed callback"
    )]
    pub async fn rollback_quest_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        entered: MovementPositionSnapshot,
        origin: MovementPositionSnapshot,
        force_return: bool,
    ) -> MovementPositionSnapshot {
        let (mut runtime, mut states) = self.host.lock_callback_guards().await;
        if runtime.player_control_facts(actor, session).is_ok()
            && runtime.read_actor_position(actor) == Ok(entered)
        {
            self.refuse_quest_step(
                None,
                &mut runtime,
                &mut states,
                actor,
                session,
                map,
                callback,
                entered,
                origin,
                force_return,
                None,
            );
        }
        runtime.read_actor_position(actor).unwrap_or(entered)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the exact actor, session, movement snapshots and source trigger"
    )]
    pub fn refuse_quest_step(
        &self,
        optional_pvp: Option<bool>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        entered: MovementPositionSnapshot,
        origin: MovementPositionSnapshot,
        force_return: bool,
        failure_message: Option<&str>,
    ) {
        if !force_return && !callback.return_on_failure {
            return;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                states,
                actor,
                session,
                self.owner_now(),
            );
        if let Some(effect) = callback.effects.failure_magic
            && let Some(at) = native(entered.position())
        {
            let _ = map.facts.emit_movement_effect(at, effect);
        }
        if let Some(snapshot) = commit_quest_step_refusal(
            runtime,
            self.movement_cells(),
            actor,
            session,
            callback,
            entered,
            origin,
            blocked,
            &closed,
            force_return,
        ) {
            let now = self.owner_now().get();
            // A committed return to the previous square is still a teleport.
            if entered.position() != snapshot.position() {
                stage_quest_step_stairhop(runtime, states, actor, session, now);
            }
            states.stage_special_movement_step(
                runtime,
                map,
                actor,
                session,
                now,
                Some(entered.position()),
                snapshot.position(),
                optional_pvp,
            );
            states.stage_underwater_step(
                runtime,
                actor,
                session,
                now,
                underwater(map, entered.position()),
                underwater(map, snapshot.position()),
            );
            self.punish_carrot_refusal(runtime, states, actor, session, entered, snapshot);
            if let Some(effect) = callback
                .effects
                .failure_teleport_effect
                .or(callback.effects.teleport_effect)
                .or_else(|| {
                    oteryn_gameplay_quests::quest::shared_switches::gate(&callback.key)
                        .map(|gate| gate.effect)
                })
                && let Some(at) = native(snapshot.position())
            {
                let _ = map.facts.emit_movement_effect(at, effect);
            }
        }
        if let Some(message) = failure_message.or(callback.failure_message.as_deref()) {
            self.states.chat.push_quest_feedback(session, message);
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the relocation keeps the exact movement snapshot, actor and landing policy"
)]
pub fn commit_quest_step_refusal(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    callback: &Callback,
    entered: MovementPositionSnapshot,
    origin: MovementPositionSnapshot,
    pz_blocked: bool,
    closed: &dyn crate::map::floor::CellBlocker,
    force_return: bool,
) -> Option<MovementPositionSnapshot> {
    use crate::map::floor::prepare_quest_callback_teleport;
    use crate::map::floor::prepare_quest_step_refusal;
    use crate::map::floor::prepare_quest_step_return;
    // Crystal moviments_pythius_boss_teleport.lua:19 returns a refused challenger with
    // `teleportTo(fromPosition, true)` (FLAG_NOLIMIT): an occupied origin cannot strand
    // it on the portal.
    if force_return
        || callback.key == crate::gameplay_transport::quest_callbacks::pythius_portal::FIGHT
    {
        let proof = prepare_quest_step_return(
            runtime,
            cells,
            actor,
            session,
            entered,
            origin.position(),
            closed,
            origin.facing(),
        )
        .ok()?;
        return runtime.commit_source_step(proof).ok();
    }
    let destination = callback.failure_teleport.map_or(origin.position(), local);
    if callback.effects.force_failure_teleport {
        let mut relocate = |destination| {
            let proof = prepare_quest_step_refusal(
                runtime,
                cells,
                actor,
                session,
                entered,
                destination,
                pz_blocked,
                closed,
            )
            .ok()?;
            runtime.commit_source_step(proof).ok()
        };
        return relocate(destination).or_else(|| relocate(origin.position()));
    }
    let proof = prepare_quest_callback_teleport(
        runtime,
        cells,
        actor,
        session,
        entered,
        destination,
        pz_blocked,
        closed,
    )
    .ok()?;
    runtime.commit_source_step(proof).ok()
}

/// A source callback owns the native route only when its binding is unambiguous.
/// A blocked source also needs the paced owner's landing proof.
pub struct CallbackPortals<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub map: Option<&'a BundleMap>,
    pub callbacks: &'a [Callback],
    pub blocked_callback: Option<(MovementLocalPosition, &'a Callback, u64)>,
}

impl<'a> CallbackPortals<'a> {
    pub fn unique_step(&self, at: TilePos) -> Option<(&'a Callback, u64, u8, u32)> {
        let map = self.map?;
        let base = map.overlay.base().tile(at.x, at.y, at.floor)?;
        let mut selected = None;
        for (ordinal, (&id, _)) in base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .enumerate()
        {
            let ordinal = u8::try_from(ordinal).ok()?;
            let key = placement_key(at, ordinal)?;
            if map.facts.base_hidden(key) {
                continue;
            }
            for callback in self.callbacks.iter().filter(|c| {
                c.actor_kind == world_callbacks::ActorKind::Player
                    && c.trigger == Trigger::StepIn
                    && matches(map, c, key)
            }) {
                if selected.replace((callback, key, ordinal, id)).is_some() {
                    return None;
                }
            }
        }
        selected
    }

    pub fn blocked_step(&self, position: MovementLocalPosition) -> Option<(&'a Callback, u64)> {
        let map = self.map?;
        let at = native(position)?;
        if !self.callbacks.iter().any(|callback| {
            blocked_step_destination(callback).is_some()
                && callback
                    .selector
                    .position
                    .is_some_and(|source| tile(source) == at)
        }) {
            return None;
        }
        let (callback, key, ordinal, id) = self.unique_step(at)?;
        blocked_step_destination(callback)?;
        (callback
            .selector
            .position
            .is_some_and(|source| tile(source) == at)
            && unchanged_step_source(map, at, key)
            && (world_callbacks::marapur_dive(callback)
                || map
                    .facts
                    .base_entry(at, ordinal, id)
                    .is_some_and(|entry| entry.bound)))
        .then_some((callback, key))
    }
}

pub fn unchanged_step_source(map: &BundleMap, at: TilePos, key: u64) -> bool {
    crate::map::view::placement_of(key).is_some_and(|(position, ordinal)| {
        position == at
            && map.facts.object_revision(key) == 0
            && !map.facts.base_hidden(key)
            && map
                .overlay
                .tile(at)
                .is_none_or(|overlay| !overlay.is_hidden(ordinal))
            && map.facts.phase_tile(at).is_ok_and(|phase| phase.is_none())
    })
}

// Crystal's Waterfall step-ins bind action 50022 to a fixed source and local landing.
pub fn blocked_step_destination(callback: &Callback) -> Option<MovementLocalPosition> {
    (world_callbacks::marapur_dive(callback)
        || (ROUTES.waterfalls.contains(&callback.key.as_str())
            && callback.selector.action == Some(ROUTES.waterfall_action)
            && !character_fence_required(callback)
            && callback.world_requirements.is_empty()
            && !callback.effects.scripted_teleport))
        .then_some(callback.teleport)
        .flatten()
        .map(local)
}

impl crate::map::floor::CellBlocker for CallbackPortals<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.blocks(cell)
    }
    fn admits_blocked_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        self.blocked_callback
            .is_some_and(|(source, callback, key)| {
                (source.x, source.y, i32::from(source.floor)) == (cell.x, cell.y, cell.z)
                    && self
                        .blocked_step(source)
                        .is_some_and(|(selected, placement)| {
                            std::ptr::eq(selected, callback) && placement == key
                        })
            })
    }
    fn owns_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        let Some(map) = self.map else {
            return false;
        };
        let Some(at) = native(MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor: match i16::try_from(cell.z) {
                Ok(z) => z,
                Err(_) => return false,
            },
        }) else {
            return false;
        };
        let guarded = |c: &Callback| {
            c.return_on_failure
                && (c.has_state() || !c.world_requirements.is_empty() || c.step_any().is_some())
        };
        let player_step = |c: &Callback| {
            c.trigger == Trigger::StepIn && c.actor_kind == world_callbacks::ActorKind::Player
        };
        let native_source = |c: &Callback| {
            player_step(c)
                && c.teleport.is_some()
                && (guarded(c)
                    || c.effects.step_in_transition.is_some()
                    || (c.return_on_failure && c.effects.timed_obstruction.is_some()))
                && c.selector
                    .native
                    .as_ref()
                    .is_some_and(|source| tile(source.position) == at)
        };
        // A guard selected by position proves no native binding. The authored
        // teleport on its tile would carry the player past it, so the guard owns
        // the tile whenever it moves the admitted player itself.
        let raw_teleport = map.floors.teleport(at).is_some();
        let position_source = |c: &Callback| {
            raw_teleport
                && player_step(c)
                && guarded(c)
                && (c.teleport.is_some()
                    || c.effects
                        .encounter
                        .as_ref()
                        .is_some_and(|encounter| !encounter.players.is_empty()))
                && c.selector.position.is_some_and(|source| tile(source) == at)
        };
        if !self.callbacks.iter().any(|c| {
            native_source(c)
                || position_source(c)
                || oteryn_gameplay_quests::quest::carried_step::native_binding(&c.key)
                    .is_some_and(|b| tile(b.position) == at)
        }) {
            return false;
        }
        self.unique_step(at).is_some_and(|(c, key, ordinal, id)| {
            position_source(c)
                || (native_source(c)
                    && (c.effects.step_in_transition.is_some()
                        || c.selector.native.as_ref().is_some_and(|source| {
                            source.ordinal == ordinal
                                && native_source_matches(map, c, key, id, source.appearance)
                        })))
                || oteryn_gameplay_quests::quest::carried_step::native_binding(&c.key).is_some_and(
                    |b| {
                        map.facts.quest_callback_native_teleport(
                            key,
                            b.appearance,
                            tile(b.raw_destination),
                        )
                    },
                )
        })
    }
}

pub fn visible_base_appearance(
    map: &BundleMap,
    position: crate::map::overlay::TilePos,
    appearance: u16,
    require_immovable: bool,
) -> bool {
    (!require_immovable || !map.facts.house_tile(position))
        && map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .is_some_and(|base| {
                base.ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .enumerate()
                    .any(|(ordinal, (id, _))| {
                        let Ok(ordinal) = u8::try_from(ordinal) else {
                            return false;
                        };
                        let Some(key) = placement_key(position, ordinal) else {
                            return false;
                        };
                        !map.facts.base_hidden(key)
                            && map
                                .facts
                                .base_entry(position, ordinal, *id)
                                .is_some_and(|entry| {
                                    (!require_immovable || !entry.pickupable)
                                        && entry.appearance_id == appearance
                                })
                    })
            })
}

/// Literal fixed external reset under the retained origin scope owner. This is
/// source-event composition, not an invented USE command or a Character grant.
pub fn prepare_bak_public_reset(
    runtime: &crate::foundation::ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    prepared: crate::durability::quest_state::rotten_flame::PreparedBakEssences,
) -> Option<crate::durability::quest_state::rotten_flame::phase::BakPhasePublication> {
    crate::gameplay_transport::quest_callbacks::rotten_flame::prepare_public_reset(
        runtime, map, prepared,
    )
}
