//! Mirror of `gameplay_transport::quest_callbacks` in `oteryn-gameplay-dispatch`.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_state::{QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::quest_world_callback::may_debit;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::admission::{
    character_fence_required, stateless_observation_required,
};
use crate::gameplay_transport::quest_callbacks::committed_copy::requires_encounter_copy;
use crate::gameplay_transport::quest_callbacks::refusal::{finish_quest_use, refused};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::CallbackGuards;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::callbacks;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::captured_merchant;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    CLEARING, Pending, ROUTES, local, matches, native, native_source_matches, shared_added_source,
    tile,
};
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::source_world_objects::source_is_ready;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::VampireCoffinKind;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, Trigger};
use oteryn_gameplay_quests::quest::{first_pull, world_callbacks};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::OnceLock;
pub mod admission;
pub mod amphoras;
pub mod annihilator;
mod annual;
pub mod callback_gates;
pub mod clear_area;
pub mod committed_copy;
pub mod condition;
pub mod conditional_cells;
pub mod cook_quest;
pub mod corpse_rewards;
pub mod court_warlock;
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
mod linked_passages;
pub mod live_targets;
pub mod maior;
pub mod make_believe;
pub mod mead;
pub mod monsters;
pub mod mummy;
pub mod nearby_credit;
pub mod paid_projection;
pub mod party_transfer;
pub mod passage_feedback;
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
pub mod rewards;
pub mod rotten_flame;
pub mod scene;
pub mod scene_actors;
pub mod scene_items;
pub mod scheduler;
pub mod script_actors;
pub mod script_debts;
pub mod script_players;
pub mod script_wave;
pub mod scripts;
pub mod serpentine_lever;
pub mod shared_gate;
pub mod shared_latch;
pub mod soul_war_reward;
pub mod source_transforms;
pub mod staged_death;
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
/// Whether a player at `from` is close enough to use the object of `callback` at `to`.
fn in_reach(
    map: &BundleMap,
    callback: &Callback,
    from: MovementLocalPosition,
    to: TilePos,
) -> bool {
    let Some(at) = native(from) else {
        return false;
    };
    let actor = Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    let target = Position {
        x: to.x,
        y: to.y,
        floor: to.floor,
    };
    let reaches = if callback.effects.direct_use_area.is_some() {
        callback.admits_direct_use(actor)
    } else {
        callback.reaches(actor, target)
    };
    reaches && (!callback.far_use() || free_line(map, from, to))
}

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
        self.use_quest_callback_with_tool(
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
        self.use_quest_callback_with_tool(actor, command, map, target, QuestToolUse::default())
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
            let (mut runtime, mut states) = self.lock_callback_guards().await;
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
            self.step_quest_trigger(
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
            .step_arena_portal(permit, actor, session, origin, entered)
            .await;
        let entered = self.step_arena_exit(permit, actor, session, entered).await;
        let entered = if native(entered.position()).is_some_and(|at| {
            oteryn_gameplay_world_change::counter::ordered_use::entry_route((at.x, at.y, at.floor))
                .is_some()
        }) {
            Box::pin(self.step_world_change_entry(permit, actor, session, entered)).await
        } else {
            entered
        };
        let entered = self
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
        let (mut runtime, mut states) = self.lock_callback_guards().await;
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
        let mut selected: Option<(&'a Callback, u64, u8, u32)> = None;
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
                let native = |ordinal: u8| {
                    callback
                        .selector
                        .native
                        .as_ref()
                        .is_some_and(|source| source.ordinal == ordinal)
                };
                match selected {
                    None => selected = Some((callback, key, ordinal, id)),
                    // As in `one_native_placement`: the ground under a native source matches the
                    // same row by its position. The native object stays the only source.
                    Some((other, _, at, _)) if std::ptr::eq(other, callback) => {
                        if native(ordinal) {
                            selected = Some((callback, key, ordinal, id));
                        } else if !native(at) {
                            return None;
                        }
                    }
                    Some(_) => return None,
                }
            }
        }
        selected
    }

    /// Two or more exclusive phases that all name the same native object of this tile.
    fn shared_native_step(&self, at: TilePos, native_source: &dyn Fn(&Callback) -> bool) -> bool {
        let Some(map) = self.map else {
            return false;
        };
        let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
            return false;
        };
        let rows = self
            .callbacks
            .iter()
            .filter(|c| native_source(c))
            .collect::<Vec<_>>();
        let Some(source) = rows.first().and_then(|c| c.selector.native.as_ref()) else {
            return false;
        };
        let Some(key) = placement_key(at, source.ordinal) else {
            return false;
        };
        let Some((&id, _)) = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(source.ordinal))
        else {
            return false;
        };
        rows.len() > 1
            && !map.facts.base_hidden(key)
            && rows.iter().enumerate().all(|(index, row)| {
                native_source_matches(map, row, key, id, source.appearance)
                    && rows[..index]
                        .iter()
                        .all(|other| world_callbacks::phase::exclusive(row, other))
            })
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
            && current_step_source(map, at, key, callback)
            && (callback.effects.elemental_gate.is_some()
                || world_callbacks::marapur_dive(callback)
                || map
                    .facts
                    .base_entry(at, ordinal, id)
                    .is_some_and(|entry| entry.bound)))
        .then_some((callback, key))
    }
}

/// A row that names its position and its native object also matches by the position alone, so the
/// ground under a portal selects the same row again. The native object is then the only source.
fn one_native_placement(selected: Vec<(&Callback, u64)>) -> Vec<(&Callback, u64)> {
    let native = |callback: &Callback, key: u64| {
        crate::map::view::placement_of(key).is_some_and(|(_, ordinal)| {
            callback
                .selector
                .native
                .as_ref()
                .is_some_and(|binding| binding.ordinal == ordinal)
        })
    };
    selected
        .iter()
        .copied()
        .filter(|&(callback, key)| {
            native(callback, key)
                || !selected
                    .iter()
                    .any(|&(other, at)| std::ptr::eq(other, callback) && native(other, at))
        })
        .collect()
}

pub fn unchanged_step_source(map: &BundleMap, at: TilePos, key: u64) -> bool {
    map.facts.object_revision(key) == 0 && visible_step_source(map, at, key)
}

fn current_step_source(map: &BundleMap, at: TilePos, key: u64, callback: &Callback) -> bool {
    if callback.effects.elemental_gate.is_some() {
        return visible_step_source(map, at, key) && matches(map,callback,key) && oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::world_requirements_match(map,callback);
    }
    unchanged_step_source(map, at, key)
}

fn visible_step_source(map: &BundleMap, at: TilePos, key: u64) -> bool {
    crate::map::view::placement_of(key).is_some_and(|(position, ordinal)| {
        position == at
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
    (callback.effects.elemental_gate.is_some()
        || world_callbacks::marapur_dive(callback)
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
        // A daily variant's passage is settled on its own tile, even when that is a hole.
        if map.overlay.base().layer_epoch().is_some()
            && map.facts.daily_variant_passage((at.x, at.y, at.floor))
        {
            return true;
        }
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
        // Phases of one quest step share their native object. The player's quest state picks the
        // phase after the step, so the shared object owns the tile before that choice.
        if self.shared_native_step(at, &native_source) {
            return true;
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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn reconcile_reserved_uses_before_control_loss(
        &self,
        session: GameSessionId,
    ) -> bool {
        let tomb_reserved = self
            .states
            .quest_callbacks
            .records
            .lock()
            .map_or(true, |records| {
                records
                    .get(&session)
                    .is_some_and(|record| record.ground_actors.is_some())
            });
        if tomb_reserved {
            self.reconcile_quest_callback_receipts(session).await
        } else {
            self.reconcile_ground_use_receipt(session).await
        }
    }

    /// Resolve a closed transport's reserved USE before the session stream can reopen.
    /// Historical receipt recovery can settle a reserved actor effect in its original owner.
    pub async fn reconcile_quest_callback_receipts(&self, session: GameSessionId) -> bool {
        if !self.reconcile_scene_receipts_for_session(session).await
            || !self.reconcile_ground_use_receipt(session).await
            || !self.reconcile_soul_war_reward_receipts(session).await
            || !self.reconcile_mummy_use(session).await
        {
            return false;
        }
        let pending = match self.states.quest_callbacks.records.lock() {
            Ok(records) => records
                .get(&session)
                .into_iter()
                .filter(|p| matches!(p.cause, QuestCause::Use(_)) && !p.ingress_settled)
                .cloned()
                .collect::<Vec<_>>(),
            Err(_) => return false,
        };
        if pending.is_empty() {
            return true;
        }
        if pending.iter().any(|pending| {
            callbacks().iter().any(|callback| {
                callback.key == pending.callback
                    && callback.writer_reads_premium(self.quest_catalogue.as_deref())
            })
        }) {
            // Settle delivery before channel locks. A historical receipt still
            // replays when the current account gate is closed.
            let _ = self.host.session_premium_gate(session).await;
        }
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        for pending in pending {
            let QuestCause::Use(command) = pending.cause else {
                return false;
            };
            let (Some(context), Some(catalogue)) = (pending.context, self.quest_catalogue.as_ref())
            else {
                return false;
            };
            // Replay the exact durable binding, including a bound carried tool.
            let context = match pending.selected_tool {
                Some((source, intent)) => match context.with_selected_tool(source, intent) {
                    Some(context) => context,
                    None => return false,
                },
                None => context.into(),
            }
            .with_paid_arrivals(pending.paid_arrivals);
            let Ok(Some(fence)) = self.current_quest_fence(pending.session).await else {
                return false;
            };
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let native = self.active_generation.and_then(|g| g.native_gameplay());
            let weights = native.map(|n| {
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(n)
                    .for_admission(&self.0)
            });
            let shared_offering = self.host.callback_content().iter().any(|callback| {
                callback.key == pending.callback && callback.shared_encounter_offering().is_some()
            });
            let admission = self
                .host
                .callback_content()
                .iter()
                .find(|c| c.key == pending.callback)
                .filter(|c| c.has_item_reward())
                .and_then(|_| native.zip(weights.as_ref()))
                .map(|(native, weights)| {
                    crate::durability::reward_claim_mint::QuestRewardAdmission {
                        selected_fish: None,
                        actor_conditions: None,
                        carried_use: None,
                        creature_use: None,
                        peer_use: None,

                        native,
                        weights,
                        fee_payment: None,
                    }
                });
            let flame = pending.flame.clone();
            let launches_fryclops =
                pending.callback == crate::gameplay_transport::quest_callbacks::cook_quest::COOK_ENCOUNTERS.fire_catapult;
            let outcome =
                if pending.callback == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY {
                    let Some(callback) = self
                        .host
                        .callback_content()
                        .iter()
                        .find(|c| c.key == pending.callback)
                    else {
                        return false;
                    };
                    let Ok(receipt) = self
                        .root
                        .reconcile_tomb_entry(
                            self.character,
                            fence.character_id,
                            command,
                            callback,
                            &context,
                        )
                        .await
                    else {
                        return false;
                    };
                    let Some(ground_actors) = &pending.ground_actors else {
                        return false;
                    };
                    {
                        let mut runtime = self.runtime.lock().await;
                        ground_actors.release(&mut runtime);
                        if receipt.is_none() {
                            // The admission never committed, so nobody owns the defender.
                            crate::gameplay_transport::quest_callbacks::encounter::visit::release_refused(
                                &self.states.quest_callbacks,
                                &mut runtime,
                                callback,
                            );
                        }
                    }
                    match receipt {
                        Some(receipt) => Ok(QuestTransitionOutcome::AlreadyCommitted(receipt)),
                        None => Ok(QuestTransitionOutcome::Refused(
                            oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch,
                        )),
                    }
                } else if let Some(input) = pending.flame {
                    slot.commit_rotten_flame_use(
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        input,
                        std::sync::Arc::clone(catalogue),
                        &permit,
                    )
                    .await
                } else {
                    slot.commit_world_callback_with_items_selected(
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        QuestTransitionRequest {
                            transition_key: pending.callback.clone(),
                            cause: pending.cause,
                        },
                        std::sync::Arc::clone(catalogue),
                        &permit,
                        context,
                        self.active_generation
                            .and_then(|generation| generation.native_gameplay()),
                        admission,
                        &self.premium_coordinator,
                    )
                    .await
                };
            let disposition = match outcome {

                Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => UseDisposition::Committed,
                Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(_)) => return false,
                Ok(QuestTransitionOutcome::Refused(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch))
                    if flame.as_ref().and_then(|input|input.no_change()).is_some()=>UseDisposition::Committed,
                Ok(_) | Err(_) => UseDisposition::Rejected,
            };
            drop(slot);
            Box::pin(self.settle_recovered_scripts(&pending.callback, pending.cause, disposition))
                .await;
            if launches_fryclops {
                let Some(reservation) = &pending.ground_actors else {
                    return false;
                };
                if !crate::gameplay_transport::quest_callbacks::cook_quest::settle(
                    &mut *self.runtime.lock().await,
                    reservation,
                    disposition == UseDisposition::Committed,
                ) {
                    return false;
                }
            }
            let offering_publication =
                if disposition == UseDisposition::Committed && shared_offering {
                    let Some(map) = self.bundle_map() else {
                        return false;
                    };
                    Some((
                        map,
                        self.runtime.lock().await,
                        self.states.spell_states.lock().await,
                    ))
                } else {
                    None
                };
            if self
                .states
                .command_ingress
                .complete_quest_callback(command, disposition)
                .is_none()
            {
                return false;
            }
            if let Some((map, runtime, states)) = offering_publication {
                self.publish_encounter_offering(
                    &runtime,
                    map,
                    pending.key,
                    pending.revision,
                    &states.owner_wake,
                );
            }
            let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                return false;
            };
            if shared_offering {
                records.remove(&pending.session);
            } else if disposition == UseDisposition::Committed {
                if let Some(record) = records.get_mut(&pending.session) {
                    record.ingress_settled = true;
                }
            } else {
                records.remove(&pending.session);
            }
        }
        true
    }

    /// A paid occurrence or reserved ground effect needs its original actors for settlement.
    pub fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool {
        if self.source_boss_publishing(session) {
            return true;
        }
        self.states
            .quest_callbacks
            .records
            .lock()
            .map_or(true, |records| {
                records.values().any(|pending| {
                    (pending.session == session || pending.participants.contains(&session))
                        && self.callback_needs_end_path_settlement(pending)
                })
            })
    }

    /// Before further player input, reconcile an interrupted commit with its original cause.
    /// The Channel's existing input gate closes a connection if a result is still unknown.
    pub async fn reconcile_quest_callbacks(&self, session: GameSessionId) -> bool {
        match self.reconcile_quest_callback_steps(session).await {
            Ok(()) => true,
            Err(step) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::record_callback_resume_refusal(
                    step,
                );
                false
            }
        }
    }

    /// The steps of [`Self::reconcile_quest_callbacks`]; an error names the one that refused.
    pub async fn reconcile_quest_callback_steps(
        &self,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        if !self.reconcile_source_boss(Some(session)).await {
            return Err("source_boss");
        }
        if !self.reconcile_grizzly_boss(session).await {
            return Err("grizzly_boss");
        }
        let session = match self.states.quest_callbacks.records.lock() {
            Ok(records) => records
                .iter()
                .find_map(|(owner, pending)| {
                    pending.participants.contains(&session).then_some(*owner)
                })
                .unwrap_or(session),
            Err(_) => return Err("records_lock"),
        };
        if !self.reconcile_quest_callback_receipts(session).await {
            return Err("receipts");
        }
        let pending = match self.states.quest_callbacks.records.lock() {
            Ok(p) => p.get(&session).cloned().into_iter().collect::<Vec<_>>(),
            Err(_) => return Err("records_lock"),
        };
        if pending.is_empty() {
            return Ok(());
        }
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Err("spell_lane");
        };
        for pending in pending {
            let Some(map) = self.bundle_map() else {
                return Err("map");
            };
            let Some(callback) = self
                .host
                .callback_content()
                .iter()
                .find(|c| c.key == pending.callback)
            else {
                return Err("callback_content");
            };
            let Ok(Some(fence)) = self.current_quest_fence(pending.session).await else {
                return Err("session_fence");
            };
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            if requires_encounter_copy(callback) && !self.prepare_encounter_quest_copy(fence).await
            {
                return Err("encounter_copy");
            }
            let observation = self
                .observe_stateless_world_callback(
                    &permit,
                    Some(fence),
                    pending.actor,
                    pending.session,
                    map,
                    callback,
                    pending.key,
                    pending.revision,
                    Some(pending.expected),
                )
                .await;
            let optional_pvp = match self
                .host
                .special_movement_policy(&permit, pending.actor, pending.session)
                .await
            {
                Ok(policy) => policy,
                Err(busy) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                    return Err("movement_policy");
                }
            };
            if stateless_observation_required(callback) {
                // A timed-out read has no unknown personal value/receipt to reconcile.
                // Its now-known result follows the normal native return-on-failure path.
                let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                    return Err("records_lock");
                };
                records.remove(&pending.session);
            }
            let mut runtime = self.runtime.lock().await;
            // A cancelled replay of an already settled receipt may have parked a
            // new turn. Release it under this owner before revalidating the roster.
            if pending.ingress_settled
                && let Some(ground_actors) = &pending.ground_actors
            {
                ground_actors.release(&mut runtime);
            }
            let at_origin = runtime.read_actor_position(pending.actor) == Ok(pending.expected);
            if pending.ingress_settled
                && let Some(ground_actors) = &pending.ground_actors
                && (!at_origin
                    || map.facts.object_revision(pending.key) != pending.revision
                    || ground_actors
                        .actors
                        .iter()
                        .any(|actor| runtime.read_actor_position(*actor).is_err()))
            {
                // The receipt is settled. A new life, target or object revision
                // cannot inherit the interrupted effect.
                drop(runtime);
                let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                    return Err("records_lock");
                };
                records.remove(&pending.session);
                drop(records);
                self.schedule_quest_refresh(pending.session);
                continue;
            }
            if !at_origin {
                if matches!(pending.cause, QuestCause::Step(_))
                    && !self.callback_needs_end_path_settlement(&pending)
                {
                    // The player left the tile, for example by death or a staff move. What the
                    // step saved stands; the rest of it cannot follow the player, and keeping
                    // it would refuse every later login.
                    drop(runtime);
                    let Ok(mut records) = self.states.quest_callbacks.records.lock() else {
                        return Err("records_lock");
                    };
                    records.remove(&pending.session);
                    drop(records);
                    self.schedule_quest_refresh(pending.session);
                    continue;
                }
                return Err("actor_moved");
            }
            drop(runtime);
            let mut guards = Some(self.lock_callback_guards().await);
            let result = match observation {
                Ok(observation) => {
                    let execution = Box::pin(self.execute_quest_callback(
                        &permit,
                        &mut guards,
                        Some(pending.expected),
                        pending.actor,
                        pending.session,
                        map,
                        callback,
                        pending.key,
                        pending.revision,
                        pending.cause,
                        Some(fence),
                        Some(&mut slot),
                        observation.as_ref(),
                        optional_pvp,
                        None,
                        pending.selected_tool.as_ref(),
                        None,
                        None,
                        pending.ingress_settled,
                        None,
                        None,
                        None,
                        None,
                    ));
                    crate::gameplay_transport::quest_callbacks::encounter::STEP_ORIGIN
                        .scope(pending.origin.map(|origin| origin.position()), execution)
                        .await
                }
                Err(disposition) => disposition,
            };
            drop(guards);
            drop(slot);
            let released = matches!(
                result,
                UseDisposition::Rejected | UseDisposition::StaleState
            ) && self.release_unadmitted_gate(
                session,
                pending.actor,
                pending.expected,
                callback,
                pending.cause,
                (pending.key, pending.revision),
            );
            self.apply_spike_transform(callback, result, pending.session)
                .await;
            Box::pin(self.settle_recovered_step(&pending.callback, pending.cause, result)).await;
            if result != UseDisposition::Committed {
                if self.has_pending_quest_callback(pending.session) {
                    return Err("callback_unsettled");
                }
                if let Some(origin) = pending.origin {
                    let (mut runtime, mut states) = self.lock_callback_guards().await;
                    if runtime.read_actor_position(pending.actor) != Ok(pending.expected) {
                        if released && result == UseDisposition::StaleState {
                            continue;
                        }
                        return Err("actor_moved");
                    }
                    self.refuse_quest_step(
                        optional_pvp,
                        &mut runtime,
                        &mut states,
                        pending.actor,
                        pending.session,
                        map,
                        callback,
                        pending.expected,
                        origin,
                        false,
                        None,
                    );
                }
            }
        }
        Ok(())
    }

    pub async fn step_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let position = self
            .run_step_quest_callbacks(permit, actor, session, origin, entered, None)
            .await;
        if crate::gameplay_transport::quest_callbacks::cook_quest::left_ratha_apartment(
            origin.position(),
            position.position(),
        ) {
            self.retire_departed_visit(actor, session, origin, position)
                .await;
        }
        position
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> Option<UseOutcome> {
        let QuestToolUse {
            direct,
            explicit_target,
            tool_definition,
            selected_tool,
            weapon_attack,
            unmatched,
        } = tool_use;
        if let Some(outcome) = self.use_rafzane_elevator(actor, command, map, target).await {
            return Some(outcome);
        }
        if let Some(outcome) = self.use_soul_war_reward(actor, command, map, target).await {
            return Some(outcome);
        }
        let source = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: self.active_generation?.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let added_key = target
            .placement
            .get(32..40)
            .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
            .map(u64::from_be_bytes)
            .filter(|key| {
                oteryn_gameplay_items::event_planting::world_change_item_source(*key).is_some()
                    || captured_merchant(map, *key).is_some()
            });
        let resolved = if let Some(key) = added_key {
            use crate::map::view::MapFacts;
            if target.placement.len() != 40
                || target.placement[..32] != map.overlay.base().digest()
                || target.expected_revision != map.facts.object_revision(key)
            {
                return Some(refusal::unstarted_use(command.command_id));
            }
            let (pos, _) = map.facts.movement_item(key)?;
            oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapObjectTarget {
                pos,
                ordinal: 0,
                placement_key: key,
                canonical: None::<()>,
            }
        } else {
            oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
                &source,
                target,
                |_| None::<()>,
            )
            .ok()?
        };
        // A relic of a running boss fight, used by one of its players.
        if selected_tool.is_none()
            && crate::gameplay_transport::encounter_phases::grave_danger::use_relic(
                self,
                actor,
                command.game_session_id,
                map,
                resolved.pos,
                resolved.placement_key,
            )
            .await
            .is_some()
        {
            return Some(UseOutcome {
                disposition: UseDisposition::Committed,
                ..UseOutcome::rejected()
            });
        }
        if let Some(step) = map
            .facts
            .mummy_jar_step(map.overlay.base(), resolved.placement_key)
        {
            let disposition = self
                .use_mummy_jar(actor, command, map, target, &resolved, step)
                .await;
            return Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            });
        }
        if let Some(disposition) = self
            .retry_direct_source_boss(
                actor,
                command,
                map,
                resolved.placement_key,
                target.expected_revision,
            )
            .await
        {
            return Some(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            });
        }
        if let Some(outcome) = self
            .use_vintage_mould(
                actor,
                command,
                map,
                &resolved,
                selected_tool.as_ref().map(|(item, _)| *item).zip(tool_definition),
            )
            .await
        {
            return Some(outcome);
        }
        if selected_tool.is_none()
            && let Some(outcome) = self
                .use_encounter_curse_pole(
                    actor,
                    command,
                    map,
                    resolved.placement_key,
                    target.expected_revision,
                )
                .await
        {
            return Some(outcome);
        }
        if !self
            .reconcile_pending_scene_items(map, resolved.placement_key)
            .await
        {
            return Some(refusal::unstarted_use(command.command_id));
        }
        if selected_tool.is_none()
            && (resolved.pos.x, resolved.pos.y, resolved.pos.floor) == ROUTES.desk
            && map
                .overlay
                .base()
                .tile(resolved.pos.x, resolved.pos.y, resolved.pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(resolved.ordinal))
                })
                .and_then(|(id, _)| {
                    map.facts
                        .quest_callback_base_appearance(resolved.pos, resolved.ordinal, *id)
                })
                == Some(ROUTES.desk_appearance)
        {
            let mut outcome = refusal::unstarted_use(command.command_id);
            let permit = self.host.spell_lane_permit().await.ok()?;
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                return Some(outcome);
            };
            let session = command.game_session_id;
            let desk = local(Position {
                x: resolved.pos.x,
                y: resolved.pos.y,
                floor: resolved.pos.floor,
            });
            use crate::map::view::MapFacts;
            if permit
                .check_scope(runtime.binding().runtime_scope())
                .is_ok()
                && map.facts.object_revision(resolved.placement_key) == target.expected_revision
                && !states.is_dead(actor)
                && states.spell_idle(&runtime, actor, session)
                && self.states.player_trades.physical(session, None)
                && runtime.read_actor_position(actor).is_ok_and(|at| {
                    let at = at.position();
                    at.floor == desk.floor
                        && at.x.abs_diff(desk.x) <= 1
                        && at.y.abs_diff(desk.y) <= 1
                })
                && states
                    .encounter_phases
                    .use_library_desk(false, &runtime, actor, session, desk)
            {
                outcome.disposition = UseDisposition::Committed;
            }
            return Some(outcome);
        }

        let callbacks = self.host.callback_content();
        use oteryn_gameplay_quests::quest::world_callbacks::timira_group;
        use oteryn_gameplay_quests::quest::world_callbacks::timira_group::Route;
        let timira_group_member =
            self.states
                .quest_callbacks
                .timira_bonus
                .lock()
                .is_ok_and(|slot| {
                    slot.as_ref()
                        .is_some_and(|run| run.group_member((actor, command.game_session_id)))
                });
        let shared_timira = |callback: &Callback| {
            timira_group_member && matches!(timira_group::route(callback), Some(Route::Shared(_)))
        };
        let session_tracks = || {
            self.states
                .quest_sessions
                .lock()
                .ok()?
                .get(&command.game_session_id)?
                .copy
                .as_ref()?
                .read_tracks(self.quest_catalogue.as_deref()?)
        };
        let mut candidates = callbacks
            .iter()
            .filter(|c| {
                c.actor_kind == world_callbacks::ActorKind::Player
                    && c.trigger == Trigger::Use
                    && !(timira_group_member && timira_group::route(c) == Some(Route::SoloOpens))
                    && tool_definition.is_none_or(|key| {
                        c.item_on_target.as_ref().is_some_and(|tool| {
                            crate::gameplay_transport::mount_taming::quest_objects::is_required_tool(tool, key)
                        })
                    })
                    && (!direct
                        || c.effects.direct_use_area.is_some()
                        || c.direct_native_tool_anchor().is_some())
                    && (c.effects.pour_fluid.is_none() || selected_tool.is_some())
                    && (c.effects.reward_draw.is_none() || selected_tool.is_some())
                    && (selected_tool.is_some()
                        || !oteryn_gameplay_quests::quest::world_callbacks::timira_water::is_shore_callback(c))
                    && !superseded_chest(c, callbacks)
                    && c.key != oteryn_gameplay_quests::quest::bewitched::LEGACY_DAILY
                    && (!oteryn_gameplay_quests::quest::bewitched::contribution(&c.key)
                        || (selected_tool.is_some()
                            && tool_definition.is_some_and(|definition| {
                                c.item_on_target
                                    .as_ref()
                                    .is_some_and(|item| item.item == definition)
                            })))
                    && !oteryn_gameplay_quests::quest::ice_seal_paint::historical_only(&c.key)
                    && (tool_definition.is_some()
                        || !c.key.starts_with(ROUTES.hidden_threats)
                        || c.item_on_target.is_none())
                    && matches(map, c, resolved.placement_key)
                    && (shared_timira(c)
                        || c.activation.as_ref().is_none_or(|activation| {
                            session_tracks()
                                .and_then(|tracks| tracks.get(&activation.track).copied())
                                .is_some_and(|value| {
                                    (activation.minimum..=activation.maximum).contains(&value)
                                })
                        }))
                    // Outside its one quest step the coffin is the Beregar chest of any player.
                    && (c.key != world_callbacks::BRAINDEATH_COFFIN
                        || session_tracks().is_some_and(|tracks| {
                            c.storage.iter().all(|guard| {
                                tracks.get(&guard.track).is_some_and(|value| {
                                    (guard.minimum..=guard.maximum).contains(value)
                                })
                            })
                        }))
                    && crate::gameplay_transport::quest_callbacks::conditional_cells::matches(map, c)
                    && crate::gameplay_transport::world_respawns::timira_water::shore_available(map, c)
                    && !quest_scripts::credits(&c.key)
            })
            .collect::<Vec<_>>();
        if let Some(row) = unmatched {
            candidates = vec![row];
        }
        if let [left, right] = candidates.as_slice()
            && world_callbacks::phase::hoard_reentry_pair(left, right)
        {
            // A bare hoard USE only resumes a paid entry. The selected tool route
            // can charge only while the fenced state still awaits payment.
            candidates.retain(|callback| callback.is_read_only() == selected_tool.is_none());
        }
        let (mut selected, other_input): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|c| {
            c.item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance)
                == selected_tool.is_some()
        });
        // A ready tool-only source owns the bare action and refuses the missing tool.
        // A transformed source can still match its original placement after use.
        if selected_tool.is_none() && selected.is_empty() && !other_input.is_empty() {
            if other_input.iter().all(|callback| {
                callback_source_entry(map, callback, resolved.placement_key)
                    .is_some_and(|(_, entry)| !source_is_ready(callback, entry.appearance_id))
            }) {
                return Some(UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    ..UseOutcome::rejected()
                });
            }
            return Some(refusal::unstarted_use(command.command_id));
        }
        if selected
            .iter()
            .any(|c| world_callbacks::spike_mound::chances(c).is_some())
        {
            use std::hash::BuildHasher;
            use std::hash::RandomState;
            // A server-secret keyed hash keeps a command's draw stable through retries.
            static DRAW: OnceLock<RandomState> = OnceLock::new();
            let sample = 1
                + (DRAW.get_or_init(RandomState::new).hash_one((
                    command.game_session_id,
                    command.command_id,
                    resolved.placement_key,
                )) % 100) as u8;
            #[cfg(any(test, feature = "test-support"))]
            let sample = match self
                .states
                .quest_callbacks
                .mound_draw
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                0 => sample,
                forced => forced,
            };
            selected.retain(|c| {
                world_callbacks::spike_mound::chances(c)
                    .is_some_and(|range| range.contains(&sample))
            });
            if selected.len() != 1 {
                return Some(refusal::unstarted_use(command.command_id));
            }
        }
        if selected
            .iter()
            .any(|callback| callback.effects.target_hit.is_some())
        {
            self.states
                .quest_callbacks
                .keep_raised_targets(command.game_session_id, &mut selected);
            if selected.is_empty() {
                return Some(refusal::unstarted_use(command.command_id));
            }
        }
        if selected
            .iter()
            .any(|callback| callback.effects.chance_band.is_some())
        {
            let runtime = self.runtime.lock().await;
            crate::gameplay_transport::quest_callbacks::vitals::choose_band(
                &runtime,
                &mut selected,
                (command.game_session_id, command.command_id),
                resolved.placement_key,
                #[cfg(any(test, feature = "test-support"))]
                self.states
                    .quest_callbacks
                    .fixture_outcome_roll
                    .swap(0, std::sync::atomic::Ordering::Relaxed),
            );
            if selected.is_empty() {
                return Some(refusal::unstarted_use(command.command_id));
            }
        }
        if selected
            .iter()
            .any(|callback| callback.effects.base_vocation.is_some())
        {
            let vocation = {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                states
                    .get(&runtime, actor, command.game_session_id)
                    .and_then(|state| oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::party_transfer::base_vocation(state.source_party_vocation()))
            };
            selected.retain(|callback| {
                callback.item_on_target.is_some() == selected_tool.is_some()
                    && callback
                        .effects
                        .base_vocation
                        .as_deref()
                        .is_none_or(|base| Some(base) == vocation)
            });
            if selected.is_empty() {
                return Some(refusal::unstarted_use(command.command_id));
            }
        }
        if selected.len() > 1
            && selected
                .iter()
                .all(|callback| callback.effects.paired_transform.is_some())
        {
            self.refresh_quest_session(command.game_session_id, true)
                .await;
        }
        if selected
            .iter()
            .any(|callback| callback.effects.random_outcome.is_some())
        {
            let [first, second] = selected.as_slice() else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            let Some(outcome) = &first.effects.random_outcome else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            if selected_tool.is_none() || outcome.peer != second.key {
                return Some(refusal::unstarted_use(command.command_id));
            }
            let cause = QuestCause::Use(CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).ok()?,
            ));
            let pending = self
                .states
                .quest_callbacks
                .records
                .lock()
                .ok()?
                .get(&command.game_session_id)
                .filter(|pending| pending.cause == cause)
                .map(|pending| pending.callback.clone());
            let chosen = if let Some(pending) = pending {
                selected
                    .iter()
                    .copied()
                    .find(|callback| callback.key == pending)?
            } else {
                let draw = u64::from_be_bytes(
                    oteryn_gameplay_dispatch_core::gameplay_transport::SecureIdentifiers::random()?,
                );
                let roll = oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(draw, 1, 100);
                let roll = u8::try_from(roll).ok()?;
                #[cfg(any(test, feature = "test-support"))]
                let roll = match self
                    .states
                    .quest_callbacks
                    .fixture_outcome_roll
                    .swap(0, std::sync::atomic::Ordering::Relaxed)
                {
                    0 => roll,
                    chosen => chosen,
                };
                if outcome.wins(roll) { *first } else { *second }
            };
            selected = vec![chosen];
        }
        if selected
            .iter()
            .any(|callback| callback.effects.actor_relative_spawn.is_some())
        {
            if let (Some(definition), Some(_)) = (tool_definition, &selected_tool) {
                selected.retain(|callback| {
                    callback.item_on_target.as_ref().is_some_and(|tool| {
                        crate::gameplay_transport::mount_taming::quest_objects::is_required_tool(
                            tool, definition,
                        )
                    })
                });
            } else if selected_tool.is_none() {
                selected.retain(|callback| {
                    callback.effects.actor_relative_spawn.is_none()
                        || callback.item_on_target.is_none()
                });
            }
        }
        let source_trial = selected
            .iter()
            .any(|c| c.effects.target_transform.is_some());
        self.select_source_phase(&mut selected, actor, &command)
            .await;
        if source_trial && selected.is_empty() {
            return Some(refusal::unstarted_use(command.command_id));
        }
        let tool_feedback = selected_tool.is_some()
            && selected
                .iter()
                .any(|callback| callback.effects.tool_refusal.is_some());
        if (selected.len() > 1 || tool_feedback)
            && selected.iter().all(|callback| {
                callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|item| item.selected_instance)
            })
        {
            let (Some(fence), Some(catalogue)) =
                (command.item_fence, self.quest_catalogue.as_deref())
            else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            // The inventory read of this USE has just given the holder back. Nothing is
            // written yet, so wait for a busy holder instead of refusing the USE.
            let snapshot = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                .retry_command_guard(async || {
                    use crate::durability::character_progression::CharacterProgressionError;
                    match self
                        .root
                        .read_character_quest_state(self.character, fence.character_id)
                        .await
                    {
                        Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                        result => Ok(result),
                    }
                })
                .await;
            let Ok(Ok(snapshot)) = snapshot else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            let mut refusal = None;
            selected.retain(|callback| {
                // Choosing the fifth vessel use uses the fenced charge count.
                // The Character transaction still rechecks its bounded decrement.
                if oteryn_gameplay_quests::quest::threatened_dreams::is_light_use(callback)
                    && !callback
                        .operations()
                        .all(|charge| charge.advisory_holds(catalogue, snapshot.tracks()))
                {
                    return false;
                }
                let mut failed = callback.storage.iter().filter(|guard| {
                    if shared_timira(callback) && timira_group::shared_track(&guard.track) {
                        return false;
                    }
                    !snapshot
                        .tracks()
                        .get(&guard.track)
                        .copied()
                        .or_else(|| catalogue.track(&guard.track).map(|track| track.initial))
                        .map(|value| {
                            oteryn_gameplay_quests::quest::spike_visits::observed(
                                &guard.track,
                                value,
                            )
                        })
                        .is_some_and(|value| (guard.minimum..=guard.maximum).contains(&value))
                });
                let Some(guard) = failed.next() else {
                    return true;
                };
                if tool_feedback
                    && failed.next().is_none()
                    && let Some(feedback) = &callback.effects.tool_refusal
                    && feedback.track == guard.track
                {
                    refusal = Some((*callback, feedback.message.as_str()));
                }
                false
            });
            if selected.is_empty()
                && let Some((callback, message)) = refusal
            {
                let runtime = self.runtime.lock().await;
                if let Some(at) = runtime
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|p| native(p.position()))
                    && callback.reaches(
                        Position {
                            x: at.x,
                            y: at.y,
                            floor: at.floor,
                        },
                        Position {
                            x: resolved.pos.x,
                            y: resolved.pos.y,
                            floor: resolved.pos.floor,
                        },
                    )
                {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, message);
                }
                return Some(refusal::unstarted_use(command.command_id));
            }
        }
        if let [left, right] = selected.as_slice()
            && let Some((discovery, ordinary)) =
                world_callbacks::route_achievement::pair(left, right)
        {
            // Execution rechecks the chosen route under the map lock.
            selected = vec![if discovery
                .world_requirements
                .iter()
                .all(|r| visible_base_appearance(map, tile(r.position), r.appearance, true))
            {
                discovery
            } else {
                ordinary
            }];
        }
        let mut selection_permit = None;
        let mut selection_deadline = None;
        if let [first, second] = selected.as_slice()
            && let Some((ordinary, weakened)) =
                if first.vampire_coffin_fallback() == Some(second.key.as_str()) {
                    Some((*second, *first))
                } else if second.vampire_coffin_fallback() == Some(first.key.as_str()) {
                    Some((*first, *second))
                } else {
                    None
                }
        {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
            let selection = tokio::time::timeout_at(deadline, async {
                let permit = self.host.optional_spell_lane_permit().await?;
                let (index, generation, content, placement) = {
                    let runtime = self.runtime.lock().await;
                    permit.check_scope(runtime.binding().runtime_scope()).ok()?;
                    (
                        oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)?,
                        runtime.binding().scope_generation().get(),
                        format!("sha256:{}", hex(&runtime.content_pin().server_artifact_digest())),
                        runtime.content_pin().frame_binding_digest(),
                    )
                };
                let pending = self.root.read_pending_vampire_coffin(
                    self.character, command.item_fence?.character_id,
                ).await.ok()?;
                if let Some(kind) = pending {
                    return Some((permit, match kind {
                        VampireCoffinKind::Ordinary => ordinary,
                        VampireCoffinKind::Weakened => weakened,
                    }));
                }
                let ground = self.host.loop_ground(map.overlay.base(), Some(index)).await?;
                let has_garlic = weakened.offerings.iter().all(|input| {
                    ground.overlay().tile(tile(input.position)).is_some_and(|tile| {
                        tile.added().iter().any(|item| {
                            matches!(item.item(), crate::map::overlay::AddedItem::Ground(item)
                                if item.runtime_scope_ownership_generation == generation
                                    && item.ground.content_revision == content
                                    && item.ground.native_room_placement_context == placement
                                    && item.definition.production_key == input.item
                                    && item.quantity >= u32::from(input.count)
                                    && item.ground.corpse_ref.starts_with(
                                        crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX))
                        })
                    })
                });
                // The durable participant rechecks the selected variant and its inputs.
                Some((permit, if has_garlic { weakened } else { ordinary }))
            }).await;
            let Ok(Some((permit, callback))) = selection else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            selected = vec![callback];
            selection_permit = Some(permit);
            selection_deadline = Some(deadline);
        }
        if selected.len() > 1
            && selected.iter().all(|callback| {
                !callback.requires_live_premium()
                    && callback
                        .item_reward()
                        .as_ref()
                        .is_none_or(|reward| !reward.premium)
                    && callback.world_requirements.iter().any(|requirement| {
                        requirement.ground.is_some() || requirement.ground_stack.is_some()
                    })
            })
        {
            // Completed wire commands replay before this fresh route; pending
            // reconciliation uses its retained callback identity. Ground is only
            // selection advice here: both final participants still recheck it.
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
            let permit = tokio::time::timeout_at(deadline, async {
                let permit = self.host.optional_spell_lane_permit().await?;
                if !self
                    .retain_ground_candidates(&permit, map, &mut selected)
                    .await
                    || selected.is_empty()
                {
                    return None;
                }
                Some(permit)
            })
            .await;
            let Ok(Some(permit)) = permit else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            selection_permit = Some(permit);
            selection_deadline = Some(deadline);
        }
        let callback = if let [callback] = selected.as_slice() {
            self.serpentine_journey_opening(
                callback,
                map,
                &resolved,
                actor,
                command.game_session_id,
            )
            .await
            .unwrap_or(callback)
        } else {
            let at = Position {
                x: resolved.pos.x,
                y: resolved.pos.y,
                floor: resolved.pos.floor,
            };
            if selected.is_empty() {
                if selected_tool.is_some() {
                    return None;
                }
                let object = (at, resolved.placement_key);
                return self.start_unowned_use(actor, &command, map, object).await;
            }
            let database_now = if selected
                .iter()
                .any(|callback| callback.key == ROUTES.orchid)
            {
                let Ok(now) = self.root.quest_clock_seconds().await else {
                    return Some(refusal::unstarted_use(command.command_id));
                };
                Some(now)
            } else {
                None
            };
            let Ok(actor_at) = self.runtime.lock().await.read_actor_position(actor) else {
                return Some(refusal::unstarted_use(command.command_id));
            };
            let eligible = {
                let Ok(sessions) = self.states.quest_sessions.lock() else {
                    return Some(refusal::unstarted_use(command.command_id));
                };
                let Some(copy) = sessions
                    .get(&command.game_session_id)
                    .and_then(|state| state.copy.as_ref())
                else {
                    return Some(refusal::unstarted_use(command.command_id));
                };
                let Some(tracks) = self
                    .quest_catalogue
                    .as_deref()
                    .and_then(|catalogue| copy.read_tracks(catalogue))
                else {
                    return Some(refusal::unstarted_use(command.command_id));
                };
                unique_eligible_at(
                    selected.iter().copied(),
                    &tracks,
                    Some(actor_at.position()),
                    database_now,
                )
            };
            let Some(callback) = eligible else {
                if selected_tool.is_some() {
                    return Some(refusal::unstarted_use(command.command_id));
                }
                return Some(self.start_missed_use(actor, &command, at, &selected).await);
            };
            callback
        };
        let today = self.boss_of_the_day(callback);
        let callback = today.as_ref().unwrap_or(callback);
        let freed = first_pull::frees_lever(callback, selected.iter().copied()).then(|| {
            let mut step = callback.clone();
            step.reversible = true;
            step
        });
        let callback = freed.as_ref().unwrap_or(callback);
        if !self.calendar_admits(callback) {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, annual::refusal(&callback.quest));
            return Some(refusal::unstarted_use(command.command_id));
        }
        if callback.writer_reads_premium(self.quest_catalogue.as_deref()) {
            // The writer and the synchronous live view used by MINT need delivery settled;
            // await that read before taking the spell lane and Channel guards.
            // Do not refuse here: exact historical receipts remain replayable.
            let _ = self
                .host
                .session_premium_gate(command.game_session_id)
                .await;
        }
        let player = (actor, command.game_session_id);
        let at = Position {
            x: resolved.pos.x,
            y: resolved.pos.y,
            floor: resolved.pos.floor,
        };
        if !self.gate_admits(callback, player, at).await {
            return Some(refusal::unstarted_use(command.command_id));
        }
        let script_turn = CommandId::new(command.command_id).ok().map(|id| {
            let command = CommandRef::new(command.game_session_id, id);
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn::of_player(actor, command, at)
        });
        // A script takes its locks when it admits the turn: a use from too far takes none.
        if !quest_scripts::of_callback(&callback.key).is_empty() {
            let from = self.runtime.lock().await.read_actor_position(actor);
            if from.is_ok_and(|from| !in_reach(map, callback, from.position(), resolved.pos)) {
                return Some(UseOutcome {
                    disposition: UseDisposition::TooFar,
                    ..UseOutcome::rejected()
                });
            }
        }
        let admitted = match &script_turn {
            Some(turn) => Box::pin(self.scripts_admit(&callback.key, turn)).await,
            None => quest_scripts::of_callback(&callback.key).is_empty(),
        };
        if !admitted {
            return Some(refusal::unstarted_use(command.command_id));
        }
        let deadline = selection_deadline
            .unwrap_or_else(|| tokio::time::Instant::now() + std::time::Duration::from_secs(10));
        let publication = std::sync::atomic::AtomicBool::new(false);
        let source_lever =
            crate::gameplay_transport::quest_callbacks::court_warlock::source_boss_lever(callback)
                .is_some();
        let result = finish_quest_use(deadline, &publication, &callback.key, async {
            let source_fence = if source_lever && character_fence_required(callback) {
                match self.source_boss_fence(command.game_session_id).await {
                    Ok(fence) => Some(fence),
                    Err(disposition) => return disposition,
                }
            } else {
                None
            };
            let rookie_pile = callback.key.starts_with(ROUTES.rookie_pile);
            let mut fence_retry = None;
            let selected_lane = selection_permit.is_some();
            let (permit, optional_pvp, fence, mut slot) = loop {
                let (permit, optional_pvp) = match selection_permit.take() {
                    Some(permit) if source_lever => (permit, None),
                    Some(permit) => match self
                        .host.special_movement_policy(&permit, actor, command.game_session_id)
                        .await
                    {
                        Ok(policy) => (permit, policy),
                        Err(busy) => {
                            drop(permit);
                            oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                            return UseDisposition::StaleState;
                        }
                    },
                    None if source_lever => match self.host.optional_spell_lane_permit().await {
                        Some(permit) => (permit, None),
                        None => return refused(),
                    },
                    None => match self
                        .host.command_special_movement_policy(actor, command.game_session_id, false)
                        .await
                    {
                        Some(value) => value,
                        None => return refused(),
                    },
                };
                let fence = if source_lever {
                    source_fence
                } else if character_fence_required(callback) {
                    // A busy holder can leave a valid fence unread. The lane permit forbids
                    // waiting for the holder, so release it before the retry.
                    #[cfg(any(test, feature = "test-support"))]
                    let injected = self
                        .states
                        .quest_callbacks
                        .use_fence_read_busy
                        .swap(false, std::sync::atomic::Ordering::Relaxed);
                    #[cfg(not(any(test, feature = "test-support")))]
                    let injected = false;
                    let read = if injected {
                        Err(crate::durability::DurabilityError::RootNotReady)
                    } else {
                        self.current_quest_fence_durable(command.game_session_id)
                            .await
                    };
                    match read {
                        Ok(fence) => fence,
                        Err(error) if error.is_holder_unavailable() => {
                            drop(permit);
                            // A lane the item selection took cannot be taken again here.
                            if !selected_lane
                                && fence_retry
                                    .get_or_insert_with(|| {
                                        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                                    })
                                    .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                                    .await
                            {
                                continue;
                            }
                            oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout(error);
                            return UseDisposition::StaleState;
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                };
                if fence.is_some_and(|f| command.item_fence != Some(f.item_fence())) {
                    return refused();
                }
                let slot = match fence {
                    Some(f) if rookie_pile => {
                        let Some(slot) = self.revision_sequencer.try_acquire(f.character_id) else {
                            // Preserve lane-before-slot ordering without holding the lane across a wait.
                            drop(permit);
                            #[cfg(any(test, feature = "test-support"))]
                            let _ = ROOKIE_REVISION_WAIT.try_with(|ready| ready.notify_one());
                            drop(self.revision_sequencer.acquire(f.character_id).await);
                            continue;
                        };
                        Some(slot)
                    }
                    Some(f) => Some(self.revision_sequencer.acquire(f.character_id).await),
                    None => None,
                };
                break (permit, optional_pvp, fence, slot);
            };
            drop(fence_retry);
            if callback.item_reward().is_some()
                && let Ok(Some(claim)) = world_callbacks::legacy_world_claim(callback)
            {
                let Some(fence) = fence else { return refused() };
                match self
                    .root
                    .reward_claimed_before_use(
                        self.character,
                        self.holder,
                        fence.item_fence(),
                        claim.key.clone(),
                        Some(command.command_id),
                    )
                    .await
                {
                    Ok(false) => {}
                    Ok(true) if callback.key == world_callbacks::OUTFOX_CACHE => {
                        return UseDisposition::NothingToUse;
                    }
                    Ok(true) | Err(_) => return refused(),
                }
            }
            if requires_encounter_copy(callback) {
                let Some(fence) = fence else {
                    return refused();
                };
                if !self.prepare_encounter_quest_copy(fence).await {
                    return refused();
                }
            }
            let observation = match self
                .observe_stateless_world_callback(
                    &permit,
                    fence,
                    actor,
                    command.game_session_id,
                    map,
                    callback,
                    resolved.placement_key,
                    target.expected_revision,
                    None,
                )
                .await
            {
                Ok(observation) => observation,
                Err(disposition) => return disposition,
            };
            let read_only_gate = if callback.is_read_only() {
                let (Some(fence), Some(catalogue)) = (fence, self.quest_catalogue.as_ref()) else {
                    return refused();
                };
                let (expected, context) = {
                    let runtime = self.runtime.lock().await;
                    let Ok(expected) = runtime.read_actor_position(actor) else {
                        return refused();
                    };
                    let Some(at) = native(expected.position()) else {
                        return refused();
                    };
                    if !callback.reaches(
                        Position {
                            x: at.x,
                            y: at.y,
                            floor: at.floor,
                        },
                        Position {
                            x: resolved.pos.x,
                            y: resolved.pos.y,
                            floor: resolved.pos.floor,
                        },
                    ) {
                        return UseDisposition::TooFar;
                    }
                    if !self
                        .states
                        .world_gate
                        .lock()
                        .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
                    {
                        return UseDisposition::Exhausted;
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
                        movement_revision: expected.revision(),
                    };
                    (expected, context)
                };
                let allowed = self
                    .root
                    .check_character_world_callback(
                        self.character,
                        self.holder,
                        fence,
                        &callback.key,
                        std::sync::Arc::clone(catalogue),
                        &permit,
                        context,
                        self.active_generation
                            .and_then(|generation| generation.native_gameplay()),
                    )
                    .await;
                if !matches!(allowed, Ok(true)) {
                    if let Some(message) = &callback.failure_message {
                        self.states
                            .chat
                            .push_quest_feedback(command.game_session_id, message);
                    }
                    return refused();
                }
                Some(ReadOnlyGate {
                    actor,
                    session: command.game_session_id,
                    expected,
                    callback: callback.key.clone(),
                })
            } else {
                None
            };
            let runtime = self.runtime.lock().await;
            let Ok(expected) = runtime.read_actor_position(actor) else {
                return refused();
            };
            let Some(at) = native(expected.position()) else {
                return refused();
            };
            let actor_position = Position {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            if !in_reach(map, callback, expected.position(), resolved.pos) {
                return UseDisposition::TooFar;
            }
            if !crate::gameplay_transport::quest_callbacks::threatened_dreams::admits_light(self, callback) {
                if let Some(message) = &callback.failure_message {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, message);
                }
                return refused();
            }
            if changes_carried_items(callback)
                && !self
                    .states
                    .player_trades
                    .physical_service(command.game_session_id)
            {
                return refused();
            }
            if !callback.is_read_only()
                && !self.states.world_gate.lock().is_ok_and(|mut g| {
                    if explicit_target && selected_tool.is_some() {
                        g.admit_use_with(actor, self.clock_origin.elapsed())
                    } else {
                        g.admit(actor, self.clock_origin.elapsed())
                    }
                })
            {
                return UseDisposition::Exhausted;
            }
            let Ok(id) = CommandId::new(command.command_id) else {
                return refused();
            };
            let mut directional;
            let callback =
                if oteryn_gameplay_quests::quest::hive_access::gate(&callback.key).is_some() {
                    directional = (*callback).clone();
                    let Some(destination) = oteryn_gameplay_quests::quest::hive_access::destination(
                        &callback.key,
                        Position {
                            x: at.x,
                            y: at.y,
                            floor: at.floor,
                        },
                    ) else {
                        return refused();
                    };
                    directional.teleport = Some(destination);
                    &directional
                } else if let Some(passage) =
                    oteryn_gameplay_quests::quest::side_passages::passage(&callback.key)
                {
                    let object = Position {
                        x: resolved.pos.x,
                        y: resolved.pos.y,
                        floor: resolved.pos.floor,
                    };
                    let Some(destination) = passage.destination(object, actor_position) else {
                        return refused();
                    };
                    directional = (*callback).clone();
                    directional.teleport = Some(destination);
                    &directional
                } else {
                    callback
                };
            drop(runtime);
            let stations = if crate::gameplay_transport::quest_callbacks::annihilator::owns(callback) {
                if map.facts.object_revision(resolved.placement_key) != target.expected_revision {
                    return UseDisposition::StaleState;
                }
                if crate::gameplay_transport::quest_callbacks::annihilator::lever_spent(map, callback, &resolved) {
                    return UseDisposition::NothingToUse;
                }
                match self
                    .observe_annihilator_stations(callback, (actor, command.game_session_id))
                    .await
                {
                    Ok(stations) => Some(stations),
                    Err(disposition) => return disposition,
                }
            } else {
                None
            };
            if let Some(turned) = self
                .turn_idle_lever(
                    (actor, command.game_session_id, expected),
                    map,
                    callback,
                    (resolved.placement_key, target.expected_revision),
                )
                .await
            {
                return turned;
            }
            let scene_items = match self
                .prepare_scene_items(
                    &permit,
                    actor,
                    command,
                    map,
                    callback,
                    resolved.placement_key,
                    target.expected_revision,
                    fence,
                )
                .await
            {
                Ok(items) => items,
                Err(disposition) => return disposition,
            };
            if scene_items.is_some()
                || callback
                    .effects
                    .scene
                    .as_ref()
                    .is_some_and(|scene| scene.ground_conversion)
                || callback.shared_encounter_offering().is_some()
                || callback.effects.source_appearance.is_some()
                || callback.effects.weapon_destruction.is_some()
                || (callback.effects.direct_use_area.is_some()
                    && callback.effects.place_item.is_some())
                || VampireCoffinKind::for_callback(&callback.key).is_some()
            {
                publication.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let mut scene_publication = None;
            let mut source_boss_use = None;
            let original_use = CommandRef::new(command.game_session_id, id);
            let mut guards = Some(self.lock_callback_guards().await);
            if callback.effects.weapon_destruction.is_some()
                || callback.item_on_target.as_ref().is_some_and(|tool| {
                    tool.has_weapon_alternatives() && tool_definition != Some(tool.item.as_str())
                })
            {
                let Some(attack) = weapon_attack else {
                    return refused();
                };
                let Some((runtime, states)) = guards.as_mut() else {
                    return refused();
                };
                if fence.is_none()
                    || runtime.read_actor_position(actor) != Ok(expected)
                    || map.facts.object_revision(resolved.placement_key) != target.expected_revision
                    || !runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                    || states.is_dead(actor)
                    || !states.spell_idle(runtime, actor, command.game_session_id)
                    || !self.states.player_trades.physical(
                        command.game_session_id,
                        selected_tool.as_ref().map(|(source, _)| *source),
                    )
                {
                    return refused();
                }
                let Some(before) = map
                    .overlay
                    .base()
                    .tile(resolved.pos.x, resolved.pos.y, resolved.pos.floor)
                    .and_then(|tile| {
                        tile.ids()
                            .iter()
                            .zip(tile.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .nth(usize::from(resolved.ordinal))
                    })
                    .and_then(|(id, _)| map.facts.base_entry(resolved.pos, resolved.ordinal, *id))
                else {
                    return UseDisposition::NothingToUse;
                };
                if !source_is_ready(callback, before.appearance_id) {
                    return UseDisposition::NothingToUse;
                }
                if !self.host.weapon_roll(
                    self.active_generation
                        .and_then(|g| g.native_gameplay())
                        .map(|native| native.source_digest()),
                    original_use,
                    resolved.placement_key,
                    attack,
                ) {
                    map.facts.emit_movement_effect(resolved.pos, 3);
                    return UseDisposition::Committed;
                }
            }
            let execution = Box::pin(self.execute_quest_callback(
                &permit,
                &mut guards,
                Some(expected),
                actor,
                command.game_session_id,
                map,
                callback,
                resolved.placement_key,
                target.expected_revision,
                QuestCause::Use(original_use),
                fence,
                slot.as_mut(),
                observation.as_ref(),
                optional_pvp,
                read_only_gate.as_ref(),
                selected_tool.as_ref(),
                scene_items.as_ref().map(|_| &mut scene_publication),
                Some(&publication),
                false,
                None,
                Some(&mut source_boss_use),
                stations.as_ref(),
                None,
            ));
            let result = execution.await;
            if result != UseDisposition::Committed
                && let Some((runtime, _)) = guards.as_mut()
            {
                crate::gameplay_transport::quest_callbacks::encounter::visit::release_refused(
                    &self.states.quest_callbacks,
                    runtime,
                    callback,
                );
            }
            drop(guards);
            drop(slot);
            if result == UseDisposition::Rejected {
                crate::gameplay_transport::quest_callbacks::threatened_dreams::report_swan_cooldown(self, command.game_session_id, callback)
                    .await;
            }
            if let Some((after, lever)) = source_boss_use {
                return self
                    .execute_source_boss_lever(
                        actor,
                        expected,
                        permit,
                        &publication,
                        crate::gameplay_transport::quest_callbacks::court_warlock::SourceBossUse {
                            map,
                            callback,
                            key: resolved.placement_key,
                            revision: target.expected_revision,
                            after,
                            cause: QuestCause::Use(original_use),
                            lever,
                        },
                    )
                    .await;
            }
            if let (Some(items), Some(scene)) = (scene_items, scene_publication) {
                return self
                    .commit_scene_items(
                        permit,
                        map,
                        callback,
                        resolved.placement_key,
                        actor,
                        original_use,
                        optional_pvp,
                        items,
                        scene,
                    )
                    .await;
            }
            if matches!(result, UseDisposition::Committed | UseDisposition::Rejected)
                && let Some(fence) = fence
                && let Some(delivery) = self
                    .deliver_monk_reward(actor, command, callback, fence)
                    .await
            {
                if delivery == UseDisposition::Committed {
                    return delivery;
                }
                if result == UseDisposition::Committed {
                    self.states
                        .chat
                        .push_quest_feedback(command.game_session_id, ROUTES.shrine_reply);
                    return result;
                }
                return delivery;
            }
            result
        })
        .await;
        if result == UseDisposition::Committed {
            self.credit_players_nearby(callback, resolved.pos, actor, command)
                .await;
            self.light_fuse(callback, actor, command);
            crate::gameplay_transport::quest_callbacks::live_targets::show_effect(
                map,
                callback,
                resolved.pos,
            );
            self.settle_gate(callback, player, at).await;
        }
        if let Some(turn) = &script_turn {
            Box::pin(self.settle_active_scripts(&callback.key, turn, result)).await;
        }
        Some(UseOutcome {
            disposition: result,
            ..UseOutcome::rejected()
        })
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the exact actor, session, movement snapshots and source trigger"
    )]
    pub async fn step_quest_trigger(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        trigger: Trigger,
        binding: Option<(&Callback, u64)>,
        daily_passage_arrival: bool,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let selected_position = if trigger == Trigger::StepOut {
            origin.position()
        } else if let Some((callback,_)) = binding
            && entered == origin
            && let Some(at) = self.timed_exit_source(callback,(actor,session),entered)
        {
            local(at)
        } else {
            entered.position()
        };
        let Some(at) = native(selected_position) else {
            return entered;
        };
        let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
            return entered;
        };
        let Some(command) = step_command(actor, session, entered.revision(), self.reset_epoch)
        else {
            return entered;
        };
        let cause = QuestCause::Step(command);
        let selected = (0..base.depths().iter().filter(|d| **d == 0).count())
            .filter_map(|o| {
                let key = placement_key(at, u8::try_from(o).ok()?)?;
                if map.facts.base_hidden(key) {
                    return None;
                }
                Some(
                    self.host
                        .callback_content()
                        .iter()
                        .filter(move |c| {
                            c.actor_kind == world_callbacks::ActorKind::Player
                                && c.trigger == trigger
                                && c.effects.gathering.is_none()
                                && c.effects.blast_room.is_none()
                                && !quest_scripts::credits(&c.key)
                                && self.calendar_admits(c)
                                && c.sources
                                    .iter()
                                    .any(|s| s == "oteryn-native:daily-passage-arrival:v1")
                                    == daily_passage_arrival
                                && matches(map, c, key)
                        })
                        .map(move |c| (c, key)),
                )
            })
            .flatten()
            .collect::<Vec<_>>();
        let selected = one_native_placement(selected);
        if let Some((expected, key)) = binding
            && !matches!(selected.as_slice(), [(callback, placement)]
                if std::ptr::eq(*callback, expected) && *placement == key
                    && current_step_source(map, at, key, expected))
        {
            return entered;
        }
        // A callback that takes, gives or looks for carried items works on the stored rows. The
        // step stays at this phase until what the player was shown is saved. Nobody waits here,
        // because the lane is held.
        let _writing = if selected
            .iter()
            .any(|(callback, _)| takes_stored_items(callback))
        {
            let writing = self.states.server_item_write(
                session,
                oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part::Worn,
                oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved::RefuseAny,
            );
            if writing.is_none() {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(
                    crate::durability::HolderBusy::deadline(),
                );
                return entered;
            }
            writing
        } else {
            None
        };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut selected = selected;
        // A Rathleton civic result chooses between the alternative arrivals of
        // one placement before the ordinary phase preview runs.
        let civic = oteryn_gameplay_world_change::owner::civic::rathleton();
        if selected.len() > 1
            && selected.iter().enumerate().all(|(index, (left, key))| {
                selected[..index].iter().all(|(right, other)| {
                    key == other && world_callbacks::civic_alternatives(left, right)
                })
            })
        {
            let Ok(Some(fence)) = self.current_quest_fence(session).await else {
                return entered;
            };
            let Ok(results) = self
                .root
                .observe_civic_results(self.character, self.holder, fence)
                .await
            else {
                return entered;
            };
            selected.retain(|(callback, _)| {
                civic
                    .and_then(|election| election.route(&callback.key))
                    .is_some_and(|route| {
                        results
                            .iter()
                            .any(|(topic, choice)| *topic == route.topic && *choice == route.choice)
                    })
            });
        }
        let had_callbacks = !selected.is_empty();
        if selected.len() > 1 {
            self.retain_pending_step(&mut selected, actor, session, entered, &cause);
        }
        if selected.len() > 1
            && selected.iter().enumerate().all(|(i, (left, _))| {
                selected[..i]
                    .iter()
                    .all(|(right, _)| world_callbacks::phase::exclusive(left, right))
            })
        {
            use crate::durability::CheckoutOutcome;
            use crate::durability::CheckoutResult;
            use crate::durability::character_progression::CharacterProgressionError;
            // The gated action rechecks the selected phase under the Character fence.
            let mut busy_holder = None;
            let preview = async {
                let key = selected[0].1;
                if selected.iter().any(|(_, candidate)| *candidate != key) {
                    return None;
                }
                let catalogue = self.quest_catalogue.as_deref()?;
                let fence = match CheckoutResult::classify(
                    self.current_quest_fence_durable(session).await,
                )
                .checkout_outcome()
                {
                    CheckoutOutcome::Acquired(fence) => fence?,
                    CheckoutOutcome::Busy(busy) => {
                        busy_holder = Some(busy);
                        return None;
                    }
                    CheckoutOutcome::Failed(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
                        return None;
                    }
                };
                #[cfg(any(test, feature = "test-support"))]
                if self
                    .states
                    .quest_callbacks
                    .phase_read_unavailable
                    .swap(false, std::sync::atomic::Ordering::AcqRel)
                {
                    return None;
                }
                let state = match self
                    .root
                    .read_character_quest_state(self.character, fence.character_id)
                    .await
                {
                    Ok(state) => state,
                    Err(CharacterProgressionError::Unavailable(error)) => {
                        busy_holder =
                            oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(
                                &error,
                            );
                        return None;
                    }
                    Err(_) => return None,
                };
                let candidates = selected
                    .iter()
                    .map(|(callback, _)| *callback)
                    .collect::<Vec<_>>();
                let mut tracks = std::sync::Arc::unwrap_or_clone(state.read_tracks(catalogue)?);
                if let Some(pin) = state.states().get(&candidates[0].quest)
                    && let Some(defaults) =
                        oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                            catalogue,
                            &candidates[0].quest,
                            &pin.definition_hash,
                        )
                {
                    for (track, value) in defaults {
                        tracks.entry(track.clone()).or_insert(*value);
                    }
                }
                use oteryn_gameplay_quests::quest::world_callbacks::phase;
                if candidates.iter().any(|candidate| {
                    phase::sea_ear_route(candidate).is_some()
                        && candidate
                            .storage
                            .iter()
                            .filter(|gate| gate.track != phase::SEA_EAR_TRACK)
                            .all(|gate| {
                                tracks.get(&gate.track).is_some_and(|value| {
                                    (gate.minimum..=gate.maximum).contains(value)
                                })
                            })
                }) {
                    let inventory = match self
                        .root
                        .checkout_item_use_inventory(
                            self.character,
                            self.holder,
                            fence.item_fence(),
                        )
                        .await
                        .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(inventory) => inventory,
                        CheckoutOutcome::Busy(busy) => {
                            busy_holder = Some(busy);
                            return None;
                        }
                        CheckoutOutcome::Failed(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                &format!("event=holder_checkout_failed error={error:?}"),
                            );
                            return None;
                        }
                    };
                    let carried = inventory
                        .equipment
                        .iter()
                        .chain(
                            inventory
                                .backpack
                                .iter()
                                .flat_map(|bag| bag.entries.iter())
                                .map(|entry| &entry.item),
                        )
                        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                        .any(|item| item.definition.production_key == phase::SEA_EAR_ITEM);
                    tracks.insert(phase::SEA_EAR_TRACK.into(), if carried { 1 } else { -1 });
                }
                let chosen = world_callbacks::select_storage_phase(&candidates, &tracks, catalogue)
                    .ok()??;
                Some((chosen, key))
            };
            let preview = tokio::time::timeout_at(deadline, preview).await;
            if let Some(busy) = busy_holder {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return entered;
            }
            match preview {
                Ok(Some(pair)) => {
                    selected.clear();
                    selected.push(pair);
                }
                _ => {
                    if selected
                        .iter()
                        .all(|(callback, _)| callback.return_on_failure)
                    {
                        return self
                            .rollback_quest_step(
                                actor,
                                session,
                                map,
                                selected[0].0,
                                entered,
                                origin,
                                false,
                            )
                            .await;
                    }
                    return entered;
                }
            }
        }
        self.select_step_phase(&mut selected, actor, session, entered, &cause);
        // Ambiguous content never chooses one action by incidental registration order.
        if selected.is_empty() {
            if !had_callbacks && trigger == Trigger::StepIn && !daily_passage_arrival {
                return self
                    .step_daily_world_gate(permit, actor, session, origin, entered)
                    .await;
            }
            return entered;
        }
        let selected_pair = if let [pair] = selected.as_slice() {
            *pair
        } else {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return entered;
            };
            let Some(copy) = sessions.get(&session).and_then(|state| state.copy.as_ref()) else {
                return entered;
            };
            let Some(tracks) = self
                .quest_catalogue
                .as_deref()
                .and_then(|catalogue| copy.read_tracks(catalogue))
            else {
                return entered;
            };
            let Some(callback) = unique_eligible(
                selected.iter().map(|(callback, _)| *callback),
                &tracks,
                Some(entered.position()),
            ) else {
                return entered;
            };
            let Some(pair) = selected
                .iter()
                .find(|(candidate, _)| std::ptr::eq(*candidate, callback))
            else {
                return entered;
            };
            *pair
        };
        let (callback, key) = &selected_pair;
        if !threatened_dreams::admits_step(self, session, callback).await {
            return entered;
        }
        if callback.effects.ground_scene.is_some() {
            if origin.position() == entered.position() {
                return entered;
            }
            if let Some(snapshot) = self
                .step_ground_scene(permit, actor, command, entered, map, callback, *key)
                .await
            {
                return snapshot;
            }
            if callback.return_on_failure {
                let optional_pvp = match self
                    .host
                    .special_movement_policy(permit, actor, session)
                    .await
                {
                    Ok(policy) => policy,
                    Err(busy) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                        return entered;
                    }
                };
                let mut runtime = self.runtime.lock().await;
                let mut states = self.states.spell_states.lock().await;
                self.refuse_quest_step(
                    optional_pvp,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    map,
                    callback,
                    entered,
                    origin,
                    false,
                    None,
                );
                return runtime.read_actor_position(actor).unwrap_or(entered);
            }
            return entered;
        }
        if callback.writer_reads_premium(self.quest_catalogue.as_deref()) {
            let _ = self.host.session_premium_gate(session).await;
        }
        let mut guarded_write_started = false;
        let entered_at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let script_turn = oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn::of_player(actor, command, entered_at);
        let operation = async {
            let step_allowed = self
                .step_requirements_met(callback, origin, actor, session)
                .await
                && Box::pin(self.scripts_admit(&callback.key, &script_turn)).await;
            #[cfg(any(test, feature = "test-support"))]
            let simulate_fence_failure = callback.key
                == oteryn_gameplay_quests::quest::dreamer_death_ring::JOURNEY_RESET
                && self
                    .states
                    .quest_callbacks
                    .step_fence_read_unavailable
                    .swap(false, std::sync::atomic::Ordering::Relaxed);
            #[cfg(not(any(test, feature = "test-support")))]
            let simulate_fence_failure = false;
            let fence = if !simulate_fence_failure
                && (character_fence_required(callback) || callback.step_any().is_some())
            {
                self.current_quest_fence(session).await.ok().flatten()
            } else {
                None
            };
            let mut slot = match fence {
                Some(f) => Some(self.revision_sequencer.acquire(f.character_id).await),
                None => None,
            };
            let step_gate = callback.step_any();
            let carries_item = if let (Some(gate), Some(fence)) = (step_gate, fence) {
                self.root
                    .read_item_use_inventory(self.character, self.holder, fence.item_fence())
                    .await
                    .is_ok_and(|inventory| {
                        inventory
                            .equipment
                            .iter()
                            .chain(inventory.backpack.iter().map(|bag| &bag.backpack))
                            .chain(
                                inventory
                                    .backpack
                                    .iter()
                                    .flat_map(|bag| &bag.entries)
                                    .map(|entry| &entry.item),
                            )
                            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
                            .any(|item| {
                                item.definition.family == "Item"
                                    && gate.carried_items.contains(&item.definition.production_key)
                            })
                    })
            } else {
                false
            };
            use crate::durability::quest_world_callback::WorldCallbackGate;
            let mut gate_failure_message = None;
            if requires_encounter_copy(callback) {
                let Some(fence) = fence else {
                    return (UseDisposition::Rejected, None, None, None);
                };
                if !self.prepare_encounter_quest_copy(fence).await {
                    return (UseDisposition::Rejected, None, None, None);
                }
            }
            let read_only_gate = if callback.is_read_only() {
                if let (Some(fence), Some(catalogue)) = (fence, self.quest_catalogue.as_ref()) {
                    let context = {
                        let runtime = self.runtime.lock().await;
                        (runtime.read_actor_position(actor) == Ok(entered)).then(|| {
                            QuestWorldContext {
                                map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                                content_revision: format!(
                                    "sha256:{}",
                                    hex(&runtime.content_pin().server_artifact_digest())
                                ),
                                placement_context: runtime
                                    .content_pin()
                                    .frame_binding_digest()
                                    .to_vec(),
                                reset_epoch: self.reset_epoch,
                                actor_placement: actor.placement_identity(),
                                movement_revision: entered.revision(),
                                party: Vec::new(),
                            }
                        })
                    };
                    if let Some(context) = context {
                        match self
                            .root
                            .check_character_world_callback_gate(
                                self.character,
                                self.holder,
                                fence,
                                &callback.key,
                                std::sync::Arc::clone(catalogue),
                                permit,
                                context,
                                self.active_generation
                                    .and_then(|generation| generation.native_gameplay()),
                            )
                            .await
                        {
                            Ok(WorldCallbackGate::Allowed) => Some(ReadOnlyGate {
                                actor,
                                session,
                                expected: entered,
                                callback: callback.key.clone(),
                            }),
                            Ok(WorldCallbackGate::HeadEquipmentRefused) => {
                                gate_failure_message = callback
                                    .head_equipment()
                                    .map(|head| head.failure_message.as_str());
                                None
                            }
                            _ => None,
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let revision = map.facts.object_revision(*key);
            let observation = self
                .observe_stateless_world_callback(
                    permit,
                    fence,
                    actor,
                    session,
                    map,
                    callback,
                    *key,
                    revision,
                    Some(entered),
                )
                .await;
            let home_landing = if callback.effects.return_home {
                self.host.home_temple(session).await.and_then(native)
            } else {
                None
            };
            let optional_pvp = match self
                .host
                .special_movement_policy(permit, actor, session)
                .await
            {
                Ok(policy) => policy,
                Err(busy) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                    return (UseDisposition::StaleState, None, None, None);
                }
            };
            let mut guards = Some(self.lock_callback_guards().await);
            let Some((runtime, states)) = guards.as_mut() else {
                return (UseDisposition::StaleState, optional_pvp, None, None);
            };
            if binding.is_some() && !current_step_source(map, at, *key, callback) {
                return (UseDisposition::StaleState, optional_pvp, None, None);
            }
            let mut final_position = None;
            if let Some(minimum) = callback
                .minimum_level
                .filter(|_| !callback.requires_durable_commit())
                && states
                    .get(runtime, actor, session)
                    .is_none_or(|state| state.character_facts().level < minimum)
            {
                return (UseDisposition::Rejected, optional_pvp, None, None);
            }
            let home;
            let callback = if let Some(landing) = home_landing {
                home = {
                    let mut route = (**callback).clone();
                    route.teleport = Some(Position {
                        x: landing.x,
                        y: landing.y,
                        floor: landing.floor,
                    });
                    route
                };
                &home
            } else {
                *callback
            };
            if !step_allowed {
                // The outer refusal returns the walker to its STEP origin.
                return (UseDisposition::Rejected, optional_pvp, None, None);
            }
            let gate_passed = if let Some(gate) = step_gate {
                if runtime.player_control_facts(actor, session).is_err() {
                    return (UseDisposition::StaleState, optional_pvp, None, None);
                }
                let now = self.owner_now().get();
                let condition_active = match gate.active_condition {
                    world_callbacks::ActiveCondition::Invisible => {
                        states
                            .get(runtime, actor, session)
                            .is_some_and(|state| state.owned_conditions().invisible_at(now))
                            || runtime
                                .actor_conditions_at(actor, Some(session), now)
                                .is_ok_and(|conditions| conditions.invisible_at(now))
                    }
                };
                fence.is_some() && gate.allows(carries_item, condition_active)
            } else {
                true
            };
            let mut stage_refused = false;
            let result = match observation {
                Ok(_) if callback.effects.return_home && callback.teleport.is_none() => {
                    UseDisposition::NotPossible
                }
                Ok(_) if !gate_passed => UseDisposition::Rejected,
                Ok(observation) => {
                    guarded_write_started =
                        callback.step_requirements.is_some() && callback.requires_durable_commit();
                    Box::pin(self.execute_quest_callback(
                        permit,
                        &mut guards,
                        Some(entered),
                        actor,
                        session,
                        map,
                        callback,
                        *key,
                        revision,
                        cause,
                        fence,
                        slot.as_mut(),
                        observation.as_ref(),
                        optional_pvp,
                        read_only_gate.as_ref(),
                        None,
                        None,
                        None,
                        false,
                        Some(&mut final_position),
                        None,
                        None,
                        Some(&mut stage_refused),
                    ))
                    .await
                }
                Err(disposition) => disposition,
            };
            let result = if stage_refused
                && callback.key == oteryn_gameplay_quests::quest::dreamer_death_ring::JOURNEY_RESET
                && self
                    .states
                    .quest_callbacks
                    .records
                    .lock()
                    .is_ok_and(|records| !records.contains_key(&session))
            {
                let reset = oteryn_gameplay_quests::quest::dreamer_death_ring::reset_callback();
                Box::pin(self.execute_quest_callback(
                    permit,
                    &mut guards,
                    Some(entered),
                    actor,
                    session,
                    map,
                    &reset,
                    *key,
                    revision,
                    cause,
                    None,
                    None,
                    None,
                    optional_pvp,
                    None,
                    None,
                    None,
                    None,
                    false,
                    Some(&mut final_position),
                    None,
                    None,
                    None,
                ))
                .await
            } else {
                result
            };
            drop(guards);
            if matches!(
                result,
                UseDisposition::Rejected | UseDisposition::StaleState
            ) {
                self.release_unadmitted_gate(
                    session,
                    actor,
                    entered,
                    callback,
                    cause,
                    (*key, revision),
                );
            }
            self.apply_spike_transform(callback, result, session).await;
            if result == UseDisposition::Committed
                && let Some(home) = self.staged_death(map, callback, actor, session).await
            {
                final_position = Some(home);
            }
            (result, optional_pvp, final_position, gate_failure_message)
        };
        let operation = crate::gameplay_transport::quest_callbacks::encounter::STEP_ORIGIN
            .scope(Some(origin.position()), operation);
        let operation = Box::pin(refusal::name_quest_step(
            &callback.key,
            callback.requires_durable_commit(),
            async move {
                let (result, pvp, position, message) = operation.await;
                (result, (pvp, position, message))
            },
        ));
        let outcome = tokio::time::timeout_at(deadline, operation)
            .await
            .map(|(result, (pvp, position, message))| (result, pvp, position, message));
        if let Ok((result, ..)) = &outcome {
            Box::pin(self.settle_active_scripts(&callback.key, &script_turn, *result)).await;
        }
        match outcome {
            // A script of the row may have taken the player on.
            Ok((UseDisposition::Committed, _, Some(_), _))
                if !quest_scripts::of_callback(&callback.key).is_empty() =>
            {
                let runtime = self.runtime.lock().await;
                runtime.read_actor_position(actor).unwrap_or(entered)
            }
            Ok((UseDisposition::Committed, _, Some(position), _)) => position,
            Ok((result, optional_pvp, _, gate_failure_message)) => {
                let unresolved =
                    self.states
                        .quest_callbacks
                        .records
                        .lock()
                        .map_or(true, |mut records| {
                            if let Some(pending) = records.get_mut(&session) {
                                pending.origin = Some(origin);
                                true
                            } else {
                                false
                            }
                        });
                let (mut runtime, mut states) = self.lock_callback_guards().await;
                if result != UseDisposition::Committed
                    && !unresolved
                    && runtime.player_control_facts(actor, session).is_ok()
                    && runtime.read_actor_position(actor) == Ok(entered)
                {
                    self.refuse_quest_step(
                        optional_pvp,
                        &mut runtime,
                        &mut states,
                        actor,
                        session,
                        map,
                        callback,
                        entered,
                        origin,
                        false,
                        gate_failure_message,
                    );
                }
                runtime.read_actor_position(actor).unwrap_or(entered)
            }
            Err(_) if binding.is_some() => entered,
            Err(_)
                if callback.is_read_only()
                    || (callback.step_requirements.is_some() && !guarded_write_started)
                    || callback.step_any().is_some()
                    || (callback.minimum_level.is_some()
                        && !callback.requires_durable_commit()) =>
            {
                // A cancelled predicate read has no receipt to reconcile. In
                // particular, replay must never start a write before STEP admitted it.
                self.rollback_quest_step(actor, session, map, callback, entered, origin, false)
                    .await
            }
            Err(_) => {
                if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                    let pending = records.entry(session).or_insert(Pending {
                        actor,
                        session,
                        expected: entered,
                        callback: callback.key.clone(),
                        key: *key,
                        revision: map.facts.object_revision(*key),
                        cause,
                        origin: Some(origin),
                        context: None,
                        paid_arrivals: Vec::new(),
                        flame: None,
                        gate_admitted: false,
                        ingress_settled: false,
                        nest_spawn: None,
                        participants: Vec::new(),
                        projection_target: None,
                        ground_actors: None,
                        flame_effect_sent: false,
                        selected_tool: None,
                        fenced_scene: None,
                    });
                    pending.origin = Some(origin);
                }
                entered
            }
        }
    }
}
