//! QUESTCB2: content callbacks on literal USE and committed step ingress.
use super::{
    ComposedFreshAdmission,
    actor_spell::ChannelSpellStates,
    connection::{UseCommand, UseOutcome},
};
mod admission;
mod amphoras;
mod annihilator;
mod callback_gates;
mod clear_area;
mod committed_copy;
use committed_copy::requires_encounter_copy;
mod condition;
mod conditional_cells;
mod cook_quest;
mod corpse_rewards;
mod court_warlock;
mod creature_effects;
mod creature_removal;
#[cfg(test)]
pub(super) use court_warlock::{
    PRE_SOURCE_BOSS_CHARGE, SOURCE_BOSS_COMMIT_ACK_LOST, SOURCE_BOSS_PAID,
};
#[path = "daily_world_gates.rs"]
mod daily_world_gates;
mod definition_target;
mod demon_helmet_plates;
mod dreamer_carrot;
mod dreamer_puzzles;
mod effects;
mod encounter;
mod endurance;
mod entry_cooldowns;
pub(super) use encounter::room_contains;
pub(super) mod erayo;
mod execute;
mod fireworks;
#[cfg(test)]
mod first_pull_tests;
mod fuses;
mod gathering;
mod goblin_elevator;
mod ground_stack;
mod harm_wards;
mod live_targets;
pub(super) mod maior;
mod make_believe;
pub(super) use make_believe::CARGO_CRATE_DISGUISE;
mod mead;
pub(super) mod monsters;
mod mummy;
mod nearby_credit;
#[cfg(test)]
mod owner_tests;
mod paid_projection;
mod party_transfer;
pub(super) mod personal_encounter;
mod personal_trial;
mod phase;
pub(super) mod phosphorus;
mod phosphorus_selection;
mod plain_uses;
pub(super) mod puzzle;
mod pythius_portal;
mod rafzane_elevator;
mod refusal;
mod reward_door;
mod rewards;
mod rotten_flame;
#[cfg(test)]
pub(super) use rotten_flame::INTERRUPT_FLAME_VISUAL;
mod scene;
mod scene_actors;
mod scene_items;
mod scheduler;
pub(super) mod script_actors;
mod script_players;
mod scripts;
mod serpentine_lever;
mod shared_gate;
#[cfg(test)]
pub(super) use shared_gate::TIMED_GATE_READ;
mod shared_latch;
mod soul_war_reward;
mod source_transforms;
mod staged_death;
pub(super) mod startup_transforms;
mod survey;
mod target_range;
pub(super) mod temporary_portal;
pub(super) mod threatened_dreams;
mod timed_encounter;
mod timed_passages;
pub(super) mod timira;
mod timira_bonus;
mod vintage;
pub(super) mod vitals;
mod wave;
mod worn_exchange;

use super::paced_movement::underwater_drown::underwater;
use crate::durability::{
    character_progression::CurrentCharacterGameplayFence,
    quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest},
    quest_world_callback::{QuestWorldContext, may_debit, paid_projection::PaidArrival},
    spell_owner_commit::SpellLanePermit,
};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    MovementPositionSnapshot,
};
use crate::map::{
    boot::BundleMap,
    overlay::TilePos,
    view::{EntryFacts, MapFacts, placement_key},
};
use admission::{character_fence_required, stateless_observation_required};
use oteryn_gameplay_quests::quest::first_pull;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::source_world_objects::source_is_ready;
use oteryn_gameplay_quests::quest::world_callbacks::{
    self, Callback, Position, Trigger, VampireCoffinKind,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use refusal::{finish_quest_use, refused};
use std::sync::OnceLock;

type CallbackGuards<'a> = (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
);
type FencedSceneReservation =
    std::sync::Arc<std::sync::Mutex<Option<crate::map::facts::PreparedSceneClose>>>;

impl PendingCallbacks {
    pub(super) fn timira_shared_charge_active(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<bool> {
        timira_bonus::shared_charge_active(&self.timira_bonus, runtime, (actor, session), now)
    }
}

#[derive(Clone)]
struct Pending {
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    callback: String,
    key: u64,
    revision: u64,
    cause: QuestCause,
    origin: Option<MovementPositionSnapshot>,
    context: Option<QuestWorldContext>,
    paid_arrivals: Vec<PaidArrival>,
    flame: Option<crate::durability::quest_state::rotten_flame::RottenFlameUse>,
    gate_admitted: bool,
    ingress_settled: bool,
    nest_spawn: Option<&'static str>,
    participants: Vec<GameSessionId>,
    projection_target: Option<u64>,
    ground_actors: Option<definition_target::PendingGroundActors>,
    flame_effect_sent: bool,
    /// The exact carried tool bound into the durable World context, if any.
    selected_tool: Option<([u8; 16], Vec<u8>)>,
    fenced_scene: Option<FencedSceneReservation>,
}

struct ReadOnlyGate {
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    callback: String,
}

/// A World observation is retained only until the native actor/object CAS. It is
/// neither a persisted permission nor a movement grant.
struct ObservedWorldCallback {
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    key: u64,
    revision: u64,
    callback: String,
    context: QuestWorldContext,
}

#[derive(Default)]
pub(super) struct PendingCallbacks {
    source_boss: std::sync::Mutex<Option<court_warlock::PendingSourceBoss>>,
    boreth_deaths: std::sync::Mutex<
        oteryn_gameplay_encounters::bosses::boreth::native_death::BorethDeathLedger,
    >,
    pub(super) elemental: std::sync::Mutex<std::collections::HashMap<[u8; 16], ExactActorRef>>,
    personal: personal_encounter::Cohorts,
    temporary: std::sync::Mutex<Vec<creature_effects::TemporaryActor>>,
    mummy: std::sync::Mutex<std::collections::HashMap<GameSessionId, mummy::Pending>>,
    scene_item_receipts: scene_items::SceneItemReceipts,
    #[cfg(test)]
    pub(super) nest_draw: std::sync::atomic::AtomicU8,
    #[cfg(test)]
    pub(super) mound_draw: std::sync::atomic::AtomicU8,
    #[cfg(test)]
    pub(super) delay_scene_commit_ack: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) fixture_outcome_roll: std::sync::atomic::AtomicU8,
    #[cfg(test)]
    pub(super) lose_coffin_delivery_ack: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) lose_source_boss_commit_ack: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) interrupt_source_boss_before_projection: std::sync::atomic::AtomicBool,
    endurance: std::sync::Mutex<endurance::Trials>,
    target_lanes: std::sync::Mutex<target_range::Lanes>,
    fuses: std::sync::Mutex<fuses::Fuses>,
    scripts: std::sync::Mutex<scripts::Scripts>,
    harm_wards_due_us: std::sync::atomic::AtomicU64,
    fireworks: std::sync::Mutex<fireworks::Fireworks>,
    shared_trials: std::sync::Mutex<timed_encounter::shared_trial::Registry>,
    gong: std::sync::Mutex<make_believe::GongPulses>,
    source_boss_parties: std::sync::Arc<court_warlock::PublishingParties>,
    timed: std::sync::Mutex<scheduler::QuestScheduler<timed_encounter::TimedEncounter>>,
    encounters: std::sync::Mutex<encounter::EncounterVisits>,
    phosphorus_selections: std::sync::Mutex<
        std::collections::HashMap<
            CommandRef,
            crate::durability::quest_world_callback::phosphorus_world::PhosphorusSelection,
        >,
    >,
    timira_bonus: std::sync::Mutex<Option<timira_bonus::Attempt>>,
    pub(super) cancelled_creature_uses: std::sync::Mutex<Vec<ExactActorRef>>,
    ground_use_cleanup: std::sync::Mutex<Vec<definition_target::GroundUseTurn>>,
    ground_uses: std::sync::Mutex<
        std::collections::HashMap<GameSessionId, definition_target::PendingGroundUse>,
    >,
    #[cfg(any(test, feature = "test-support"))]
    pub(super) interrupt_ground_use_after_commit: std::sync::atomic::AtomicBool,
    records: std::sync::Mutex<std::collections::HashMap<GameSessionId, Pending>>,
    closing: std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    carrot_refusal:
        std::sync::Mutex<Option<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>>,
    soul_rewards:
        std::sync::Mutex<std::collections::HashMap<GameSessionId, soul_war_reward::Pending>>,
    #[cfg(test)]
    pub(super) fixture: OnceLock<Vec<Callback>>,
    #[cfg(test)]
    pub(super) reward_claims_fixture: OnceLock<Vec<String>>,
    #[cfg(test)]
    pub(super) interrupt_after_commit: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) phase_read_unavailable: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) step_fence_read_unavailable: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) before_commit:
        std::sync::Mutex<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>,
    #[cfg(test)]
    pub(super) observed_corpse_expiry: std::sync::Mutex<Option<CorpseExpiryProbe>>,
    #[cfg(test)]
    pub(super) shared_switch_occurred_test: std::sync::Mutex<Option<i64>>,
    #[cfg(test)]
    pub(super) use_fence_read_busy: std::sync::atomic::AtomicBool,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn owns_lured_damselfly(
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

#[cfg(test)]
pub(super) struct CorpseExpiryProbe {
    pub(super) observed: tokio::sync::oneshot::Sender<tokio::time::Instant>,
    pub(super) resume: tokio::sync::oneshot::Receiver<()>,
}

pub(super) struct PaidCallbackClose<'a> {
    callbacks: &'a PendingCallbacks,
    session: GameSessionId,
}

#[derive(Default)]
pub(super) struct QuestToolUse<'a> {
    pub(super) direct: bool,
    pub(super) explicit_target: bool,
    pub(super) tool_definition: Option<&'a str>,
    pub(super) selected_tool: Option<([u8; 16], Vec<u8>)>,
    /// The selected weapon's attack for a rolled weapon-destruction source.
    pub(super) weapon_attack: Option<i32>,
    /// The row for a tool that no other row takes, put on the used object.
    pub(super) unmatched: Option<&'a Callback>,
}

impl Drop for PaidCallbackClose<'_> {
    fn drop(&mut self) {
        if let Ok(mut closing) = self.callbacks.closing.lock() {
            closing.remove(&self.session);
        }
    }
}

impl PendingCallbacks {
    pub(super) fn next_gong_due_us(&self) -> Option<u64> {
        self.gong.lock().ok()?.next_due_us()
    }

    #[cfg(test)]
    pub(super) fn discard_session_projection(&self, session: GameSessionId) -> bool {
        self.records
            .lock()
            .is_ok_and(|mut records| records.remove(&session).is_some())
    }

    pub(super) fn begin_paid_callback_close(
        &self,
        session: GameSessionId,
    ) -> Option<PaidCallbackClose<'_>> {
        if !self.closing.lock().ok()?.insert(session) {
            return None;
        }
        Some(PaidCallbackClose {
            callbacks: self,
            session,
        })
    }

    fn closing(&self, session: GameSessionId) -> bool {
        self.closing
            .lock()
            .map_or(true, |closing| closing.contains(&session))
    }

    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut records) = self.records.lock() {
            records.remove(&session);
        }
        if let Ok(mut selections) = self.phosphorus_selections.lock() {
            selections.retain(|command, _| command.game_session_id() != session);
        }
    }

    pub(super) fn complete_native_quest(
        &self,
        runtime: &mut ChannelRuntimeV1,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
        session: GameSessionId,
        observed_revision: u64,
    ) -> Result<(), UseDisposition> {
        if !receipt.completes {
            return Ok(());
        }
        if !matches!(receipt.cause, QuestCause::CreatureDeath(_))
            || observed_revision > receipt.original_character_revision.get()
        {
            return Err(UseDisposition::Rejected);
        }
        self.personal
            .complete(
                runtime,
                receipt.character_id.as_bytes(),
                session,
                &receipt.quest_key,
                observed_revision,
            )
            .map(|_| ())
    }
}

impl PendingCallbacks {
    pub(super) fn next_encounter_due_us(&self) -> Option<u64> {
        let timed = self.timed.lock().ok().and_then(|timed| timed.next_due_us());
        let (returns, recovery) = self
            .encounters
            .lock()
            .ok()
            .map(|visits| (visits.next_due_us(), visits.next_recovery_due_us()))
            .unwrap_or_default();
        let trials = self
            .shared_trials
            .lock()
            .ok()
            .and_then(|trials| trials.next_due());
        timed
            .into_iter()
            .chain(returns)
            .chain(recovery)
            .chain(trials)
            .chain(
                self.temporary
                    .lock()
                    .ok()?
                    .iter()
                    .map(|entry| entry.expires_at),
            )
            .min()
    }
}

fn changes_carried_items(callback: &Callback) -> bool {
    may_debit(callback)
        || callback.item_reward().is_some()
        || callback
            .monk_reward
            .as_ref()
            .is_some_and(|reward| reward.item_source_id.is_some())
}

/// Whether a step on this callback works on stored items.
fn takes_stored_items(callback: &Callback) -> bool {
    changes_carried_items(callback) || world_callbacks::phase::sea_ear_route(callback).is_some()
}

/// The boot refuses invalid embedded callbacks with the quest state catalogue.
fn callbacks() -> &'static [Callback] {
    world_callbacks::embedded_callbacks().unwrap_or_default()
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
#[cfg(test)]
pub(super) fn held_counterspell_step_ins() -> Result<Vec<Callback>, serde_json::Error> {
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CallbackRoutes<'a> {
    eroth_authored_mirror: &'a str,
    orchid: &'a str,
    fire_door: &'a str,
    aster: &'a str,
    palace_door: &'a str,
    authored: &'a str,
    supplemental: &'a str,
    preferred: std::collections::BTreeMap<&'a str, &'a str>,
    animals: Vec<&'a str>,
    ape_pairs: std::collections::BTreeMap<&'a str, &'a str>,
    chest_owners: std::collections::BTreeMap<&'a str, &'a str>,
    ape_stage: &'a str,
    inscription: &'a str,
    sign: &'a str,
    nightmare_entry: &'a str,
    grave: &'a str,
    frontier: &'a str,
    spirithunters: &'a str,
    hidden_threats: &'a str,
    rookie_pile: &'a str,
    spike_transform: &'a str,
    shrine_reply: &'a str,
    first_unique: u16,
    last_unique: u16,
    bear_actions: Vec<&'a str>,
    bear_ordinal: u8,
    ingresses: std::collections::BTreeMap<&'a str, u8>,
    elevators: Vec<&'a str>,
    elevator_appearances: [u16; 2],
    desk: (u16, u16, i8),
    desk_appearance: u16,
    waterfalls: Vec<&'a str>,
    waterfall_action: u16,
    net_ordinal: u8,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static ROUTES: std::sync::LazyLock<CallbackRoutes<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/callback-routes.json"
    ))
    .expect("invalid embedded callback-routes")
});

#[test]
fn loads_callback_routes() {
    assert!(
        ROUTES.first_unique <= ROUTES.last_unique
            && !ROUTES.ape_pairs.is_empty()
            && CLEARING.min.floor == CLEARING.max.floor
    );
}

// A shared native station may author disjoint stages. The session copy selects
// a candidate only; the durable Quest owner rechecks every gate before effects.

fn unique_eligible<'a>(
    candidates: impl IntoIterator<Item = &'a Callback>,
    tracks: &std::collections::BTreeMap<String, i64>,
    actor_at: Option<MovementLocalPosition>,
) -> Option<&'a Callback> {
    unique_eligible_at(candidates, tracks, actor_at, None)
}

fn unique_eligible_at<'a>(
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

fn ape_city_route_pair<'a>(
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
fn superseded_chest(callback: &Callback, callbacks: &[Callback]) -> bool {
    let Some(&owner) = ROUTES.chest_owners.get(callback.key.as_str()) else {
        return false;
    };
    callbacks.iter().any(|candidate| candidate.key == owner)
}

pub(super) fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}
/// Whether something can fly from here to there: every tile between the two lets it pass.
fn free_line(map: &BundleMap, from: MovementLocalPosition, to: TilePos) -> bool {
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

fn local(p: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(p.x),
        y: i32::from(p.y),
        floor: -i16::from(p.floor),
    }
}
pub(super) fn native(p: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: p.x.try_into().ok()?,
        y: p.y.try_into().ok()?,
        floor: i8::try_from(p.floor).ok()?.checked_neg()?,
    })
}

pub(super) struct MerchantClearing {
    pub(super) merchant: &'static str,
    pub(super) net: u16,
    pub(super) corpse: u16,
    min: Position,
    max: Position,
}

// Use the same Rottin Wood wave and loot selectors as the quest owner.
#[allow(clippy::expect_used)]
pub(super) static CLEARING: std::sync::LazyLock<MerchantClearing> =
    std::sync::LazyLock::new(|| {
        let rows = world_callbacks::embedded_callbacks().expect("invalid merchant callbacks");
        let wave = rows
            .iter()
            .find(|row| row.starts_merchant_wave())
            .expect("missing merchant wave");
        let room = wave
            .effects
            .encounter
            .as_ref()
            .expect("missing merchant clearing");
        let corpse = rows
            .iter()
            .find(|row| row.effects.loot_merchant)
            .and_then(|row| row.selector.appearance)
            .expect("missing merchant corpse");
        MerchantClearing {
            merchant: room
                .monsters
                .first()
                .expect("missing merchant")
                .creature
                .as_str(),
            net: wave.effects.place_item.expect("missing merchant net"),
            corpse,
            min: room.room_min,
            max: room.room_max,
        }
    });

fn captured_merchant(map: &BundleMap, key: u64) -> Option<(TilePos, crate::map::view::EntryFacts)> {
    use crate::map::view::{EntrySource, MapFacts};
    if key >> 62 != 2 {
        return None;
    }
    let (pos, id) = map.facts.movement_item(key)?;
    let entry = map.facts.movement_items(pos).into_iter().find(|entry| {
        entry.source == EntrySource::Added(id) && entry.facts.appearance_id == CLEARING.corpse
    })?;
    (!entry.facts.pickupable && !map.facts.house_tile(pos)).then_some((pos, entry.facts))
}

/// Resolve only a closed authored shared callback's actual server-created object.
/// The stable origin and current custody must agree; a dropped lookalike fails.
fn shared_added_source(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<(crate::map::overlay::TilePos, crate::map::view::EntryFacts)> {
    use crate::map::view::{EntrySource, MapFacts};
    if callback.effects.loot_merchant {
        let (pos, facts) = captured_merchant(map, key)?;
        return callback
            .selector
            .matches_position(Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            })
            .then_some((pos, facts));
    }
    let (appearance, x, y, z) =
        oteryn_gameplay_items::event_planting::world_change_item_source(key)?;
    let pos = crate::map::overlay::TilePos {
        x,
        y,
        floor: -(i8::try_from(z).ok()?),
    };
    let timira_sparkle = super::world_respawns::timira_water::matches_source(
        callback,
        Position {
            x,
            y,
            floor: pos.floor,
        },
        appearance,
    );
    if (!timira_sparkle && callback.selector.position.map(tile) != Some(pos))
        || callback.selector.appearance != Some(appearance)
        || callback.selector.unique.is_some()
        || callback.selector.action.is_some()
        || !(world_callbacks::light_period::owns(callback)
            || oteryn_gameplay_quests::quest::shared_world_progress::callbacks()
                .iter()
                .any(|expected| expected == callback)
            || oteryn_gameplay_quests::quest::lightbearer::callbacks()
                .is_ok_and(|callbacks| callbacks.contains(callback))
            || oteryn_gameplay_quests::quest::fire_feathered_native::callbacks()
                .iter()
                .any(|expected| expected == callback)
            || super::world_respawns::raven_herb::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || super::world_respawns::secret_chamber_blooms::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || timira_sparkle
            || timira_bonus::matches_source(callback, pos, appearance)
            || encounter::escape_sources::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || oteryn_gameplay_quests::quest::nimmersatt::callbacks()
                .is_ok_and(|expected| expected.iter().any(|expected| expected == callback))
            || oteryn_gameplay_quests::quest::deepling_boss_access::matches(
                &callback.key,
                Position {
                    x: pos.x,
                    y: pos.y,
                    floor: pos.floor,
                },
                appearance,
            ))
        || map.facts.house_tile(pos)
        || map.facts.movement_item(key)?.0 != pos
    {
        return None;
    }
    let entry = map
        .facts
        .movement_items(pos)
        .into_iter()
        .find(|entry| matches!(entry.source,EntrySource::Added(id) if id.get()==key))?;
    (!entry.facts.pickupable && entry.facts.bound && entry.facts.appearance_id == appearance)
        .then_some((pos, entry.facts))
}

fn callback_source_entry(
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

// The shared claim proof authorizes a retained UID at the callback's exact
// selector. An object with a different action keeps that action's owner.
fn matches_legacy_chest_uid(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    appearance: u16,
) -> bool {
    map.facts.quest_callback_source_bound(key)
        && map.facts.action_at(key).is_none()
        && !map.facts.base_hidden(key)
        && world_callbacks::legacy_world_source_unique(callback).is_ok_and(|unique| {
            unique.is_some_and(|uid| {
                map.facts
                    .quest_callback_matches(key, Some(uid), None, Some(appearance))
            })
        })
}

fn native_source_matches(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    id: u32,
    appearance: u16,
) -> bool {
    if let Some(from) = callback.effects.native_teleport_from {
        map.facts
            .quest_callback_native_teleport(key, appearance, tile(from))
    } else {
        map.facts.quest_callback_native_object(key, id, appearance)
    }
}

/// The appearance a placement shows now, through transforms and open swaps.
fn current_form(map: &BundleMap, key: u64) -> Option<u16> {
    let (pos, ordinal) = crate::map::view::placement_of(key)?;
    let id = map
        .overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|base| {
            base.ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
                .map(|(id, _)| *id)
        })?;
    map.facts
        .base_entry(pos, ordinal, id)
        .map(|facts| facts.appearance_id)
}

/// Whether a USE of this base object may belong to a quest or to a passage of its own. Known
/// from Content and memory. Wide on purpose: stage, activation and tool are not asked here.
pub(super) fn claims_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    map: &BundleMap,
    position: TilePos,
    key: u64,
) -> bool {
    use oteryn_gameplay_domain::domain::soulpit::{PassageTrigger, soulpit_passage};
    rafzane_elevator::is_winch(position)
        || soulpit_passage(PassageTrigger::Use, position).is_some()
        || (ROUTES.first_unique..=ROUTES.last_unique).any(|unique| {
            map.facts
                .quest_callback_matches(key, Some(unique), None, None)
        })
        || map.facts.mummy_jar_step(map.overlay.base(), key).is_some()
        || owner.scene_receipt_pending(map, key)
        || owner
            .callback_content()
            .iter()
            .any(|callback| callback.trigger == Trigger::Use && matches(map, callback, key))
}

pub(super) fn matches(map: &BundleMap, callback: &Callback, key: u64) -> bool {
    if callback.effects.survey.is_some() {
        return false;
    }
    if callback
        .effects
        .requires_swap
        .as_deref()
        .is_some_and(|name| !map.facts.timed_swap_open(name))
        || callback
            .effects
            .requires_form
            .is_some_and(|form| current_form(map, key) != Some(form))
    {
        return false;
    }
    if let Some(matches) = super::world_respawns::timira_water::matches_shore(map, callback, key) {
        return matches;
    }
    if let Some(variant) = callback.key.strip_prefix(ROUTES.nightmare_entry)
        && !daily_world_gates::nightmare_entry_active(map, variant)
    {
        return false;
    }
    if callback.effects.loot_merchant
        || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
    {
        return shared_added_source(map, callback, key).is_some();
    }
    if world_callbacks::light_period::owns(callback) {
        return false;
    }
    let Some((pos, ordinal)) = crate::map::view::placement_of(key) else {
        return false;
    };
    if callback.effects.startup_transform.is_some() {
        return startup_transforms::matches_active(map, callback, key);
    }
    if callback.opens_quest_door() && map.facts.doors().opening_requirement(key).is_none() {
        return false;
    }
    // Crystal actions_trap.lua bounds the encounter and its cleanup to this clearing.
    if callback.effects.place_item.is_some()
        && callback.effects.place_item == Some(CLEARING.net)
        && (ordinal != ROUTES.net_ordinal
            || pos.floor != CLEARING.min.floor
            || !(CLEARING.min.x..=CLEARING.max.x).contains(&pos.x)
            || !(CLEARING.min.y..=CLEARING.max.y).contains(&pos.y))
    {
        return false;
    }
    if let Some(row) = oteryn_gameplay_quests::quest::live_targets::of(&callback.key) {
        return live_targets::matches(map, callback, row, key);
    }
    // Definition selectors are admitted through live Ground handles.
    if callback.selector.target_definition.is_some() {
        return false;
    }
    if callback.key == oteryn_gameplay_quests::quest::barbarian_mead::AWAKE_BEAR
        || ROUTES.bear_actions.contains(&callback.key.as_str())
    {
        // Bear actions are selected by the live form at the same source cell.
        // The original palette identity stays awake even during a stun.
        return ordinal == ROUTES.bear_ordinal
            && !map.facts.base_hidden(key)
            && callback
                .selector
                .position
                .is_some_and(|expected| tile(expected) == pos)
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                })
                .and_then(|(id, _)| map.facts.base_entry(pos, ordinal, *id))
                .is_some_and(|live| callback.selector.appearance == Some(live.appearance_id));
    }
    // These source-bound World ingresses retain no startup UID/AID in B3.
    // An appearance elsewhere in the stack cannot impersonate their source.
    let source_ordinal = ROUTES.ingresses.get(callback.key.as_str()).copied();
    if source_ordinal.is_some_and(|source| source != ordinal) {
        return false;
    }
    if let Some(outcome) = &callback.effects.random_outcome
        && callback.selector.native.is_none()
    {
        return callback.selector.matches_position(Position {
            x: pos.x,
            y: pos.y,
            floor: pos.floor,
        }) && callback.selector.ordinal == Some(u16::from(ordinal))
            && !map.facts.quest_callback_source_bound(key)
            && !map.facts.house_tile(pos)
            && !map.facts.base_hidden(key)
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    let (id, _) = base
                        .ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))?;
                    (map.facts.quest_callback_base_appearance(pos, ordinal, *id)
                        == Some(outcome.base_appearance))
                    .then(|| map.facts.base_entry(pos, ordinal, *id))
                    .flatten()
                })
                .is_some_and(|entry| Some(entry.appearance_id) == callback.selector.appearance);
    }
    if let Some(binding) = &callback.selector.native {
        // Eroth's authored route shares the donor crystal's retained AID with
        // the legacy route. Require the exact source action and native placement.
        let eroth_crystal = callback.key == ROUTES.eroth_authored_mirror
            && callback.selector.action.is_some_and(|action| {
                map.facts
                    .quest_callback_matches(key, None, Some(action), Some(binding.appearance))
            })
            && !map.facts.house_tile(pos)
            && !map.facts.base_hidden(key);
        let matched = tile(binding.position) == pos
            && ordinal == binding.ordinal
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                        .map(|(id, _)| *id)
                })
                .is_some_and(|id| {
                    if let Some(appearance) = callback.effects.source_appearance
                        && !map
                            .facts
                            .base_entry(pos, ordinal, id)
                            .is_some_and(|facts| facts.appearance_id == appearance)
                    {
                        return false;
                    }
                    if dreamer_puzzles::matches_source(map, callback, key, binding.appearance) {
                        return true;
                    }
                    use world_callbacks::StepInTransition;
                    match callback.effects.step_in_transition {
                        Some(StepInTransition::FloorChange) => {
                            map.floors.contains(pos)
                                && map.facts.quest_callback_native_object(
                                    key,
                                    id,
                                    binding.appearance,
                                )
                        }
                        Some(StepInTransition::Teleport { destination })
                            if callback.effects.scripted_teleport =>
                        {
                            if callback.key == encounter::thalassara_access::PORTAL {
                                return encounter::thalassara_access::matches_open_portal(
                                    map, key, id,
                                );
                            }
                            if callback.key == encounter::thalassara_access::EXIT {
                                return encounter::thalassara_access::matches_exit(
                                    map,
                                    key,
                                    binding.appearance,
                                );
                            }
                            map.facts
                                .quest_callback_native_object(key, id, binding.appearance)
                                || (map.floors.teleport(pos) == Some(tile(destination))
                                    && map.facts.quest_callback_native_teleport(
                                        key,
                                        binding.appearance,
                                        tile(destination),
                                    ))
                        }
                        Some(StepInTransition::Teleport { destination }) => {
                            map.floors.teleport(pos) == Some(tile(destination))
                                && map.facts.quest_callback_native_teleport(
                                    key,
                                    binding.appearance,
                                    tile(destination),
                                )
                        }
                        None => {
                            eroth_crystal
                                || native_source_matches(map, callback, key, id, binding.appearance)
                                || matches_legacy_chest_uid(map, callback, key, binding.appearance)
                                // The grave retains its epitaph as a sparse map attribute.
                                || (callback.key == ROUTES.grave
                                    && !map.facts.base_hidden(key)
                                    && !map.facts.quest_callback_source_bound(key)
                                    && map.facts.quest_callback_matches(
                                        key,
                                        None,
                                        None,
                                        Some(binding.appearance),
                                    ))
                        }
                    }
                });
        // Counterpart adapters retain a separately authoritative legacy route.
        // Native-only selectors must never become an unconstrained fallback.
        if matched
            || callback.key == oteryn_gameplay_quests::quest::threatened_dreams::KROAZUR_ENTRY
            || callback.effects.step_in_transition.is_some()
            || (callback.selector.position.is_none()
                && callback.selector.unique.is_none()
                && callback.selector.action.is_none())
        {
            return matched;
        }
    }
    if callback.selector.native.is_some()
        && callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.selected_instance)
    {
        return false;
    }
    if oteryn_gameplay_quests::quest::shared_switches::native::bindings(&callback.key)
        .iter()
        .any(|binding| {
            tile(binding.position) == pos
                && ordinal == binding.ordinal
                && map
                    .overlay
                    .base()
                    .tile(pos.x, pos.y, pos.floor)
                    .and_then(|base| {
                        base.ids()
                            .iter()
                            .zip(base.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .nth(usize::from(ordinal))
                            .map(|(id, _)| *id)
                    })
                    .is_some_and(|id| {
                        map.facts
                            .quest_callback_native_object(key, id, binding.appearance)
                    })
        })
    {
        return true;
    }
    if let Some(binding) =
        oteryn_gameplay_quests::quest::carried_step::native_binding(&callback.key)
        && tile(binding.position) == pos
        && ordinal == binding.ordinal
        && map.facts.quest_callback_native_teleport(
            key,
            binding.appearance,
            tile(binding.raw_destination),
        )
    {
        return true;
    }
    let selector = &callback.selector;
    // A native-only selector has no legacy alternative. Empty legacy terms
    // must not turn an exact source mismatch into a wildcard over every tile.
    if selector.position.is_none()
        && selector.unique.is_none()
        && selector.action.is_none()
        && selector.appearance.is_none()
    {
        return false;
    }
    // Crystal action_elevator.lua:18–52 switches between 2772 (travel) and
    // 2773 (reset) on the same placement. Bind the bare source lever once
    // and select the callback from its live appearance after each use.
    if callback
        .key
        .strip_prefix(ROUTES.frontier)
        .is_some_and(|key| ROUTES.elevators.contains(&key))
    {
        return selector.position
            == Some(Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            })
            && selector.ordinal == Some(u16::from(ordinal))
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                        .map(|(id, _)| *id)
                })
                .is_some_and(|id| {
                    ROUTES.elevator_appearances.into_iter().any(|appearance| {
                        map.facts.quest_callback_native_object(key, id, appearance)
                    }) && map
                        .facts
                        .base_entry(pos, ordinal, id)
                        .is_some_and(|entry| selector.appearance == Some(entry.appearance_id))
                });
    }
    // The graves around the Isle of the Kings keep the action id of the holy water
    // quest. The spirit meter measures the same stones by its own selected tool, so
    // the two owners never compete for one USE.
    if callback.quest == ROUTES.spirithunters
        && selector.action.is_none()
        && let (Some(position), Some(expected), Some(appearance), Some(tool)) = (
            selector.position,
            selector.ordinal,
            selector.appearance,
            &callback.item_on_target,
        )
    {
        return tool.selected_instance
            && tile(position) == pos
            && expected == u16::from(ordinal)
            && !map.facts.base_hidden(key)
            && map
                .facts
                .quest_callback_matches(key, None, None, Some(appearance));
    }
    if selector.unique.is_none()
        && selector.action.is_none()
        && map.facts.quest_callback_source_bound(key)
    {
        // Only the exact immutable World/legacy claim pair can share this UID.
        // Position and current appearance are still checked below.
        let Ok(Some(unique)) = world_callbacks::legacy_world_source_unique(callback) else {
            return false;
        };
        if !map
            .facts
            .quest_callback_matches(key, Some(unique), None, selector.appearance)
        {
            return false;
        }
    }
    if selector.ordinal.is_some()
        && selector.unique.is_none()
        && selector.action.is_none()
        && let Some(appearance) = selector.appearance
        && !map
            .overlay
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .and_then(|base| {
                base.ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .nth(usize::from(ordinal))
                    .map(|(id, _)| *id)
            })
            .is_some_and(|id| map.facts.quest_callback_native_object(key, id, appearance))
    {
        // An authored ordinal alias describes a bare native object. Retained
        // UID/AID bindings keep their existing source owner, including chests.
        return false;
    }
    if callback.effects.reward_draw.is_some() && selector.position.is_none() {
        return selector.appearance.is_some_and(|appearance| {
            map.overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                })
                .is_some_and(|(id, _)| map.facts.quest_callback_native_object(key, *id, appearance))
        });
    }
    // A position-registered USE acts on the resolved object the player clicked;
    // its native placement may be above ground. STEP still selects the floor.
    selector.matches_position(Position {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }) && selector
        .ordinal
        .is_none_or(|expected| expected == u16::from(ordinal))
        && (selector.position.is_none()
            || selector.unique.is_some()
            || selector.action.is_some()
            || selector.appearance.is_some()
            || callback.trigger == Trigger::Use
            || ordinal == 0)
        && (map
            .facts
            .quest_callback_matches(key, selector.unique, selector.action, None)
            || (selector.action.is_some()
                && selector.appearance.is_some_and(|appearance| {
                    matches_legacy_chest_uid(map, callback, key, appearance)
                })))
        && (map
            .facts
            .quest_callback_matches(key, None, None, selector.appearance)
            || ((selector.position.is_some()
                || callback.effects.place_item.is_some()
                || callback.key == oteryn_gameplay_quests::quest::rotten_blood::SACRIFICE
                || oteryn_gameplay_quests::quest::rotten_blood::flames::by_key(&callback.key)
                    .is_some())
                && selector.appearance.is_some_and(|appearance| {
                    // The Crystal plate callback is registered by item appearance. Plain
                    // placements are omitted from the sparse attribute index. Resolve
                    // their palette through the selected base stack, never a client item id.
                    map.overlay
                        .base()
                        .tile(pos.x, pos.y, pos.floor)
                        .and_then(|tile| {
                            tile.ids()
                                .iter()
                                .zip(tile.depths())
                                .filter(|(_, depth)| **depth == 0)
                                .nth(usize::from(ordinal))
                        })
                        .is_some_and(|(id, _)| {
                            map.facts.quest_callback_base_appearance(pos, ordinal, *id)
                                == Some(appearance)
                                || map
                                    .facts
                                    .base_entry(pos, ordinal, *id)
                                    .is_some_and(|facts| {
                                        facts.appearance_id == appearance
                                            || (callback.reversible
                                                && callback.lever.is_some_and(|pair| {
                                                    pair.contains(&appearance)
                                                        && pair.contains(&facts.appearance_id)
                                                }))
                                    })
                        })
                })))
}

pub(super) fn step_command(
    actor: ExactActorRef,
    session: GameSessionId,
    revision: u64,
    epoch: u64,
) -> Option<CommandRef> {
    use sha2::{Digest, Sha256};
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

impl PendingCallbacks {
    pub(super) fn forget_ground_use(&self, session: GameSessionId) {
        if let Ok(mut uses) = self.ground_uses.lock() {
            uses.remove(&session);
        }
    }

    pub(super) fn finish_cancelled_ground_uses(&self, runtime: &mut ChannelRuntimeV1) {
        for actor in self
            .cancelled_creature_uses
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
        {
            if runtime.binding().runtime_scope() == actor.runtime_scope()
                && runtime.binding().scope_generation() == actor.scope_generation()
            {
                runtime.retire_owner_cycle();
            }
        }
        if let Ok(mut pending) = self.ground_use_cleanup.lock() {
            for turn in pending.drain(..) {
                turn.release(runtime);
            }
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static ROOKIE_REVISION_WAIT: std::sync::Arc<tokio::sync::Notify>;
    pub(super) static ROOKIE_SNAPSHOT_WAIT: std::sync::Arc<tokio::sync::Notify>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn calendar_admits(&self, callback: &Callback) -> bool {
        callback.effects.annual_window.is_none_or(|window| {
            let millis = super::character_info::unix_now_ms();
            #[cfg(test)]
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

    pub(super) async fn reconcile_reserved_uses_before_control_loss(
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
    pub(super) async fn reconcile_quest_callback_receipts(&self, session: GameSessionId) -> bool {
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
                    && (callback.requires_live_premium()
                        || callback
                            .item_reward()
                            .as_ref()
                            .is_some_and(|reward| reward.premium))
            })
        }) {
            // Settle delivery before channel locks. A historical receipt still
            // replays when the current account gate is closed.
            let _ = self.session_premium_gate(session).await;
        }
        let Some(permit) = self.optional_spell_lane_permit().await else {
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
                crate::gameplay_transport::item_ref_admission::NativeItemWeights(n)
                    .for_admission(self)
            });
            let shared_offering = self.callback_content().iter().any(|callback| {
                callback.key == pending.callback && callback.shared_encounter_offering().is_some()
            });
            let admission = self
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
            let launches_fryclops = pending.callback == cook_quest::FIRE;
            let outcome =
                if pending.callback == oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY {
                    let Some(callback) = self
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
                    ground_actors.release(&mut *self.runtime.lock().await);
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
                            transition_key: pending.callback,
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
            if launches_fryclops {
                let Some(reservation) = &pending.ground_actors else {
                    return false;
                };
                if !cook_quest::settle(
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

    #[cfg(test)]
    pub(super) fn forget_coffin_cohort_for_test(&self) -> Result<(), &'static str> {
        self.states.quest_callbacks.personal.clear_for_test()
    }

    #[cfg(test)]
    pub(super) fn forget_coffin_projection_for_test(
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

    pub(super) fn has_pending_quest_callback(&self, session: GameSessionId) -> bool {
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

    fn callback_needs_end_path_settlement(&self, pending: &Pending) -> bool {
        pending.ground_actors.is_some()
            || self.callback_content().iter().any(|callback| {
                callback.key == pending.callback
                    && (may_debit(callback) || callback.effects.source_appearance.is_some())
            })
    }

    /// A paid occurrence or reserved ground effect needs its original actors for settlement.
    pub(super) fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool {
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

    pub(super) async fn settle_paid_quest_callbacks(&self, session: GameSessionId) -> bool {
        if !self.settle_kill_charges(session).await {
            return false;
        }
        self.settle_fight_items(session).await;
        if self.has_pending_paid_quest_callback(session) {
            Box::pin(self.reconcile_quest_callbacks(session)).await
                && !self.has_pending_paid_quest_callback(session)
        } else {
            true
        }
    }

    /// Called with the common node input gate quiesced. Enumerate the
    /// initiators directly, including those that no longer have a transport.
    pub(super) async fn drain_paid_quest_callbacks(&self) -> usize {
        let sessions = match self.states.quest_callbacks.records.lock() {
            Ok(records) => records
                .values()
                .filter_map(|pending| {
                    self.callback_needs_end_path_settlement(pending)
                        .then_some(pending.session)
                })
                .collect::<Vec<_>>(),
            Err(_) => return 1,
        };
        let mut failed = usize::from(!self.reconcile_source_boss(None).await);
        for session in sessions {
            if !self.settle_paid_quest_callbacks(session).await {
                failed += 1;
            }
        }
        failed
    }

    fn paid_callback_can_start(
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

    pub(super) fn callback_content(&self) -> &[Callback] {
        #[cfg(test)]
        if let Some(content) = self.states.quest_callbacks.fixture.get() {
            return content;
        }
        if let Some(callbacks) = self
            .quest_catalogue
            .as_deref()
            .and_then(|c| c.authored_world_callbacks())
        {
            return callbacks;
        }
        callbacks()
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "native source identity and current source position remain explicit"
    )]
    async fn observe_stateless_world_callback(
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
                super::item_ref_admission::pinned_index(&runtime, self.active_generation)
            };
            if super::loop_move::loop_ground(self, map.overlay.base(), index)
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

    fn release_unadmitted_gate(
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

    /// Before further player input, reconcile an interrupted commit with its original cause.
    /// The Channel's existing input gate closes a connection if a result is still unknown.
    pub(super) async fn reconcile_quest_callbacks(&self, session: GameSessionId) -> bool {
        match self.reconcile_quest_callback_steps(session).await {
            Ok(()) => true,
            Err(step) => {
                super::record_callback_resume_refusal(step);
                false
            }
        }
    }

    /// The steps of [`Self::reconcile_quest_callbacks`]; an error names the one that refused.
    async fn reconcile_quest_callback_steps(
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
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Err("spell_lane");
        };
        for pending in pending {
            let Some(map) = self.bundle_map() else {
                return Err("map");
            };
            let Some(callback) = self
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
                .special_movement_policy(&permit, pending.actor, pending.session)
                .await
            {
                Ok(policy) => policy,
                Err(busy) => {
                    super::flag_busy(busy);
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
                    encounter::STEP_ORIGIN
                        .scope(pending.origin.map(|origin| origin.position()), execution)
                        .await
                }
                Err(disposition) => disposition,
            };
            drop(guards);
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

    /// Both bare source USE and a carried tool on a source use the existing
    /// callback receipt owner, after the wire handle owner resolved the real ID.
    pub(super) async fn use_shared_callback_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: Option<super::item_view::ItemKey>,
        target: Option<super::item_view::ItemKey>,
        intent: Option<&oteryn_protocol_oteryn::world_object::UseIntent>,
    ) -> Option<UseOutcome> {
        use super::item_view::ItemKey;
        use crate::map::view::MapFacts;
        let key = match (source, target) {
            (_, Some(ItemKey::MapAdded(key))) => key,
            (Some(ItemKey::MapAdded(key)), None) => key,
            _ => return None,
        };
        let map = self.bundle_map()?;
        let (pos, _) = map.facts.movement_item(key)?;
        let callback = self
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

    async fn lock_callback_guards(&self) -> CallbackGuards<'_> {
        self.quest_turn_with(&self.states.spell_states).await
    }

    pub(super) async fn use_quest_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.use_quest_callback_with_tool(actor, command, map, target, QuestToolUse::default())
            .await
    }

    pub(super) async fn use_quest_callback_with_tool(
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
        let source = super::world_map::MapViewSource {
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
                return Some(UseOutcome::rejected());
            }
            let (pos, _) = map.facts.movement_item(key)?;
            super::world_map::MapObjectTarget {
                pos,
                ordinal: 0,
                placement_key: key,
                canonical: None::<()>,
            }
        } else {
            super::world_map::resolve_map_target(&source, target, |_| None::<()>).ok()?
        };
        // A relic of a running boss fight, used by one of its players.
        if selected_tool.is_none()
            && super::encounter_phases::use_relic(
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
                selected_tool.as_ref().map(|(item, _)| *item),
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
            return Some(UseOutcome::rejected());
        }
        if selected_tool.is_none()
            && (resolved.pos.x, resolved.pos.y, resolved.pos.floor) == ROUTES.desk
            && !callback_gates::replaces_bare_desk()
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
            let mut outcome = UseOutcome::rejected();
            let permit = self.spell_lane_permit().await.ok()?;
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
                    .unleash_library_desk(&runtime, actor, session, desk)
            {
                outcome.disposition = UseDisposition::Committed;
            }
            return Some(outcome);
        }

        let callbacks = self.callback_content();
        use world_callbacks::timira_group::{self, Route};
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
                            super::mount_taming::quest_objects::is_required_tool(tool, key)
                        })
                    })
                    && (!direct
                        || c.effects.direct_use_area.is_some()
                        || c.direct_native_tool_anchor().is_some())
                    && (c.effects.pour_fluid.is_none() || selected_tool.is_some())
                    && (c.effects.reward_draw.is_none() || selected_tool.is_some())
                    && (selected_tool.is_some()
                        || !super::world_respawns::timira_water::is_shore_callback(c))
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
                    && conditional_cells::matches(map, c)
                    && super::world_respawns::timira_water::shore_available(map, c)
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
            return Some(UseOutcome::rejected());
        }
        if selected
            .iter()
            .any(|c| world_callbacks::spike_mound::chances(c).is_some())
        {
            use std::hash::{BuildHasher, RandomState};
            // A server-secret keyed hash keeps a command's draw stable through retries.
            static DRAW: OnceLock<RandomState> = OnceLock::new();
            let sample = 1
                + (DRAW.get_or_init(RandomState::new).hash_one((
                    command.game_session_id,
                    command.command_id,
                    resolved.placement_key,
                )) % 100) as u8;
            #[cfg(test)]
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
                return Some(UseOutcome::rejected());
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
                return Some(UseOutcome::rejected());
            }
        }
        if selected
            .iter()
            .any(|callback| callback.effects.chance_band.is_some())
        {
            let runtime = self.runtime.lock().await;
            vitals::choose_band(
                &runtime,
                &mut selected,
                (command.game_session_id, command.command_id),
                resolved.placement_key,
            );
            if selected.is_empty() {
                return Some(UseOutcome::rejected());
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
                    .and_then(|state| party_transfer::base_vocation(state.source_party_vocation()))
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
                return Some(UseOutcome::rejected());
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
                return Some(UseOutcome::rejected());
            };
            let Some(outcome) = &first.effects.random_outcome else {
                return Some(UseOutcome::rejected());
            };
            if selected_tool.is_none() || outcome.peer != second.key {
                return Some(UseOutcome::rejected());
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
                let draw = u64::from_be_bytes(super::SecureIdentifiers::random()?);
                let roll = oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(draw, 1, 100);
                let roll = u8::try_from(roll).ok()?;
                #[cfg(test)]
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
                        super::mount_taming::quest_objects::is_required_tool(tool, definition)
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
            return Some(UseOutcome::rejected());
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
                return Some(UseOutcome::rejected());
            };
            // The inventory read of this USE has just given the holder back. Nothing is
            // written yet, so wait for a busy holder instead of refusing the USE.
            let snapshot = super::AdmissionRetryBudget::for_command(self.root)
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
                return Some(UseOutcome::rejected());
            };
            let mut refusal = None;
            selected.retain(|callback| {
                // Choosing the fifth vessel use uses the fenced charge count.
                // The Character transaction still rechecks its bounded decrement.
                if threatened_dreams::is_light_use(callback)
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
                return Some(UseOutcome::rejected());
            }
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
                let permit = self.optional_spell_lane_permit().await?;
                let (index, generation, content, placement) = {
                    let runtime = self.runtime.lock().await;
                    permit.check_scope(runtime.binding().runtime_scope()).ok()?;
                    (
                        super::item_ref_admission::pinned_index(&runtime, self.active_generation)?,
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
                let ground = super::loop_move::loop_ground(self, map.overlay.base(), Some(index)).await?;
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
                return Some(UseOutcome::rejected());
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
                let permit = self.optional_spell_lane_permit().await?;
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
                return Some(UseOutcome::rejected());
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
                    return Some(UseOutcome::rejected());
                };
                Some(now)
            } else {
                None
            };
            let Ok(actor_at) = self.runtime.lock().await.read_actor_position(actor) else {
                return Some(UseOutcome::rejected());
            };
            let eligible = {
                let Ok(sessions) = self.states.quest_sessions.lock() else {
                    return Some(UseOutcome::rejected());
                };
                let Some(copy) = sessions
                    .get(&command.game_session_id)
                    .and_then(|state| state.copy.as_ref())
                else {
                    return Some(UseOutcome::rejected());
                };
                let Some(tracks) = self
                    .quest_catalogue
                    .as_deref()
                    .and_then(|catalogue| copy.read_tracks(catalogue))
                else {
                    return Some(UseOutcome::rejected());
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
                    return Some(UseOutcome::rejected());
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
            self.states.chat.push_quest_feedback(
                command.game_session_id,
                "This object is unavailable at this time of year.",
            );
            return Some(UseOutcome::rejected());
        }
        if callback.requires_live_premium()
            || callback
                .item_reward()
                .as_ref()
                .is_some_and(|reward| reward.premium)
        {
            // The synchronous live view used by MINT needs delivery settled;
            // await that read before taking the spell lane and Channel guards.
            // Do not refuse here: exact historical receipts remain replayable.
            let _ = self.session_premium_gate(command.game_session_id).await;
        }
        let player = (actor, command.game_session_id);
        let at = Position {
            x: resolved.pos.x,
            y: resolved.pos.y,
            floor: resolved.pos.floor,
        };
        if !self.gate_admits(callback, player, at).await {
            return Some(UseOutcome::rejected());
        }
        let script_turn = CommandId::new(command.command_id).ok().map(|id| {
            let command = CommandRef::new(command.game_session_id, id);
            scripts::Turn::of_player(actor, command, at)
        });
        let admitted = match &script_turn {
            Some(turn) => Box::pin(self.scripts_admit(&callback.key, turn)).await,
            None => quest_scripts::of_callback(&callback.key).is_empty(),
        };
        if !admitted {
            return Some(UseOutcome::rejected());
        }
        let deadline = selection_deadline
            .unwrap_or_else(|| tokio::time::Instant::now() + std::time::Duration::from_secs(10));
        let publication = std::sync::atomic::AtomicBool::new(false);
        let source_lever = court_warlock::source_boss_lever(callback).is_some();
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
                        .special_movement_policy(&permit, actor, command.game_session_id)
                        .await
                    {
                        Ok(policy) => (permit, policy),
                        Err(busy) => {
                            drop(permit);
                            super::flag_busy(busy);
                            return UseDisposition::StaleState;
                        }
                    },
                    None if source_lever => match self.optional_spell_lane_permit().await {
                        Some(permit) => (permit, None),
                        None => return refused(),
                    },
                    None => match self
                        .command_special_movement_policy(actor, command.game_session_id, false)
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
                    #[cfg(test)]
                    let injected = self
                        .states
                        .quest_callbacks
                        .use_fence_read_busy
                        .swap(false, std::sync::atomic::Ordering::Relaxed);
                    #[cfg(not(test))]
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
                                        super::AdmissionRetryBudget::for_command(self.root)
                                    })
                                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                                    .await
                            {
                                continue;
                            }
                            super::flag_checkout(error);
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
                            #[cfg(test)]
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
            let reaches = if callback.effects.direct_use_area.is_some() {
                callback.admits_direct_use(actor_position)
            } else {
                callback.reaches(
                    actor_position,
                    Position {
                        x: resolved.pos.x,
                        y: resolved.pos.y,
                        floor: resolved.pos.floor,
                    },
                )
            };
            if !reaches
                || (callback.far_use() && !free_line(map, expected.position(), resolved.pos))
            {
                return UseDisposition::TooFar;
            }
            if !threatened_dreams::admits_light(self, callback) {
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
            let stations = if annihilator::owns(callback) {
                if map.facts.object_revision(resolved.placement_key) != target.expected_revision {
                    return UseDisposition::StaleState;
                }
                if annihilator::lever_spent(map, callback, &resolved) {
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
            if callback.effects.weapon_destruction.is_some() {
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
                if !weapon_roll(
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
            drop(guards);
            drop(slot);
            if result == UseDisposition::Rejected {
                threatened_dreams::report_swan_cooldown(self, command.game_session_id, callback)
                    .await;
            }
            if let Some((after, lever)) = source_boss_use {
                return self
                    .execute_source_boss_lever(
                        actor,
                        expected,
                        permit,
                        &publication,
                        court_warlock::SourceBossUse {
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
            live_targets::show_effect(map, callback, resolved.pos);
            self.settle_gate(callback, player, at).await;
        }
        if let Some(turn) = &script_turn {
            Box::pin(self.settle_scripts(&callback.key, turn, result)).await;
        }
        Some(UseOutcome {
            disposition: result,
            ..UseOutcome::rejected()
        })
    }

    async fn apply_spike_transform(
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
    pub(super) fn publish_quest_ground_add(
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
        for callback in self.callback_content() {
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
    pub(super) async fn items_saved_for_steps_near(
        &self,
        session: GameSessionId,
        spot: TilePos,
    ) -> bool {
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
                    self.callback_content().iter().any(|callback| {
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

    pub(super) async fn step_quest_callback(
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
        if cook_quest::left_ratha_apartment(origin.position(), position.position()) {
            self.retire_departed_visit(actor, session, origin, position)
                .await;
        }
        position
    }

    pub(super) fn is_mimar_floor_step(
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
            && self.callback_content().iter().any(|callback| {
                oteryn_gameplay_quests::quest::make_believe::mimar_floor_portal(&callback.key)
                    && callback.trigger == Trigger::StepIn
                    && callback.return_on_failure
                    && matches(map, callback, key)
            })
    }

    pub(super) async fn step_blocked_quest_callback(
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
            && !super::pending_holder_busy()
            && let Some(map) = self.bundle_map()
        {
            self.rollback_quest_step(actor, session, map, binding.0, entered, origin, true)
                .await
        } else {
            position
        }
    }

    pub(super) async fn rollback_blocked_quest_step(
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

    async fn run_step_quest_callbacks(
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
        if super::pending_holder_busy() {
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

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the exact actor, session, movement snapshots and source trigger"
    )]
    async fn step_quest_trigger(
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
                    self.callback_content()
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
        if let Some((expected, key)) = binding
            && !matches!(selected.as_slice(), [(callback, placement)]
                if std::ptr::eq(*callback, expected) && *placement == key
                    && unchanged_step_source(map, at, key))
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
                super::owner_copy::Part::Worn,
                super::channel_journal::Unsaved::RefuseAny,
            );
            if writing.is_none() {
                super::flag_busy(super::HolderBusy::deadline());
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
        if selected.len() > 1
            && selected.iter().enumerate().all(|(i, (left, _))| {
                selected[..i]
                    .iter()
                    .all(|(right, _)| world_callbacks::phase::exclusive(left, right))
            })
        {
            use super::{CheckoutOutcome, CheckoutResult};
            use crate::durability::character_progression::CharacterProgressionError;
            // The gated action rechecks the selected phase under the Character fence.
            let mut busy_holder = None;
            let preview = async {
                let key = selected[0].1;
                if selected.iter().any(|(_, candidate)| *candidate != key) {
                    return None;
                }
                let catalogue = self.quest_catalogue.as_deref()?;
                let fence =
                    match CheckoutResult::classify(self.current_quest_fence_durable(session).await)
                        .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(fence) => fence?,
                        CheckoutOutcome::Busy(busy) => {
                            busy_holder = Some(busy);
                            return None;
                        }
                        CheckoutOutcome::Failed(error) => {
                            crate::gameplay_transport::report_checkout_failure(&error);
                            return None;
                        }
                    };
                #[cfg(test)]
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
                        busy_holder = super::checkout_outcome(&error);
                        return None;
                    }
                    Err(_) => return None,
                };
                let candidates = selected
                    .iter()
                    .map(|(callback, _)| *callback)
                    .collect::<Vec<_>>();
                let mut tracks = state.read_tracks(catalogue)?;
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
                use world_callbacks::phase;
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
                            crate::gameplay_transport::operator_event(&format!(
                                "event=holder_checkout_failed error={error:?}"
                            ));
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
                super::flag_busy(busy);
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
        let had_callbacks = !selected.is_empty();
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
                let optional_pvp = match self.special_movement_policy(permit, actor, session).await
                {
                    Ok(policy) => policy,
                    Err(busy) => {
                        super::flag_busy(busy);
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
        if callback.requires_live_premium() {
            let _ = self.session_premium_gate(session).await;
        }
        let mut guarded_write_started = false;
        let entered_at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let script_turn = scripts::Turn::of_player(actor, command, entered_at);
        let operation = async {
            let step_allowed = self
                .step_requirements_met(callback, origin, actor, session)
                .await
                && Box::pin(self.scripts_admit(&callback.key, &script_turn)).await;
            #[cfg(test)]
            let simulate_fence_failure = callback.key
                == oteryn_gameplay_quests::quest::dreamer_death_ring::JOURNEY_RESET
                && self
                    .states
                    .quest_callbacks
                    .step_fence_read_unavailable
                    .swap(false, std::sync::atomic::Ordering::Relaxed);
            #[cfg(not(test))]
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
                self.home_temple(session).await.and_then(native)
            } else {
                None
            };
            let optional_pvp = match self.special_movement_policy(permit, actor, session).await {
                Ok(policy) => policy,
                Err(busy) => {
                    super::flag_busy(busy);
                    return (UseDisposition::StaleState, None, None, None);
                }
            };
            let mut guards = Some(self.lock_callback_guards().await);
            let Some((runtime, states)) = guards.as_mut() else {
                return (UseDisposition::StaleState, optional_pvp, None, None);
            };
            if binding.is_some() && !unchanged_step_source(map, at, *key) {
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
        let operation = encounter::STEP_ORIGIN.scope(Some(origin.position()), operation);
        let outcome = tokio::time::timeout_at(deadline, operation).await;
        if let Ok((result, ..)) = &outcome {
            Box::pin(self.settle_scripts(&callback.key, &script_turn, *result)).await;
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

    async fn step_requirements_met(
        &self,
        callback: &Callback,
        origin: MovementPositionSnapshot,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        use super::equipment_move::equipment_effects_owner::canonical_slot;
        use oteryn_gameplay_domain::domain::death::EquipmentSlot;
        use world_callbacks::StepEquipmentSlot;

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
        self.worn_equipment(actor, session)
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
    async fn rollback_quest_step(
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
    pub(super) fn refuse_quest_step(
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
        let blocked = super::pvp_live::pz_blocked(states, actor, session, self.owner_now());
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

fn stage_quest_step_stairhop(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) {
    use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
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

#[allow(
    clippy::too_many_arguments,
    reason = "the relocation keeps the exact movement snapshot, actor and landing policy"
)]
fn commit_quest_step_refusal(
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
    use crate::map::floor::{
        prepare_quest_callback_teleport, prepare_quest_step_refusal, prepare_quest_step_return,
    };
    // Crystal moviments_pythius_boss_teleport.lua:19 returns a refused challenger with
    // `teleportTo(fromPosition, true)` (FLAG_NOLIMIT): an occupied origin cannot strand
    // it on the portal.
    if force_return || callback.key == pythius_portal::FIGHT {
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A source callback owns the native route only when its binding is unambiguous.
/// A blocked source also needs the paced owner's landing proof.
pub(super) struct CallbackPortals<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub map: Option<&'a BundleMap>,
    pub callbacks: &'a [Callback],
    pub blocked_callback: Option<(MovementLocalPosition, &'a Callback, u64)>,
}
impl<'a> CallbackPortals<'a> {
    fn unique_step(&self, at: TilePos) -> Option<(&'a Callback, u64, u8, u32)> {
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

    pub(super) fn blocked_step(
        &self,
        position: MovementLocalPosition,
    ) -> Option<(&'a Callback, u64)> {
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

fn unchanged_step_source(map: &BundleMap, at: TilePos, key: u64) -> bool {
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
pub(super) fn blocked_step_destination(callback: &Callback) -> Option<MovementLocalPosition> {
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

fn world_requirements_match(map: &BundleMap, callback: &Callback) -> bool {
    callback.world_requirements.iter().all(|requirement| {
        // Closed Ground-only slots have no static anchor; the refreshed Ground
        // owner and fenced SQL read-set prove their portable roots separately.
        if requirement.appearance == 0 {
            let position = tile(requirement.position);
            return (requirement.ground_stack.is_some()
                || (requirement.ground.is_some() && callback.has_personal_state()))
                && !map.facts.house_tile(position)
                && map
                    .overlay
                    .base()
                    .tile(position.x, position.y, position.floor)
                    .is_some();
        }
        let position = tile(requirement.position);
        !map.facts.house_tile(position)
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
                            if requirement.hidden {
                                return map.facts.base_hidden(key)
                                    && map
                                        .facts
                                        .quest_callback_base_appearance(position, ordinal, *id)
                                        == Some(requirement.appearance);
                            }
                            !map.facts.base_hidden(key)
                                && map.facts.base_entry(position, ordinal, *id).is_some_and(
                                    |entry| {
                                        !entry.pickupable
                                            && entry.appearance_id == requirement.appearance
                                    },
                                )
                        })
                })
    })
}

fn visible_base_appearance(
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
pub(in crate::gameplay_transport) fn prepare_bak_public_reset(
    runtime: &crate::foundation::ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    prepared: crate::durability::quest_state::rotten_flame::PreparedBakEssences,
) -> Option<crate::durability::quest_state::rotten_flame::phase::BakPhasePublication> {
    rotten_flame::prepare_public_reset(runtime, map, prepared)
}

fn weapon_roll(root: Option<[u8; 32]>, command: CommandRef, target: u64, attack: i32) -> bool {
    use sha2::{Digest, Sha256};
    let Some(root) = root else {
        return false;
    };
    let digest = Sha256::new()
        .chain_update(b"oteryn.world.weapon-destruction.v1")
        .chain_update(command.game_session_id().as_bytes())
        .chain_update(command.command_id().get().to_be_bytes())
        .chain_update(target.to_be_bytes())
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    super::house_destroy::destroy_roll(root, occurrence, "world.weapon.destruction.roll")
        .is_some_and(|roll| super::house_furnishing::destroy_roll_succeeds(roll, attack))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod native_selector_tests {
    use super::*;

    #[test]
    fn trade_guard_covers_every_callback_that_can_debit_an_item() -> Result<(), String> {
        for callback in world_callbacks::load()? {
            if may_debit(&callback) {
                assert!(changes_carried_items(&callback), "{}", callback.key);
            }
        }
        Ok(())
    }

    #[test]
    fn q5_rathleton_use_selects_the_crystal_reward_payload() -> Result<(), String> {
        let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(state.catalogue())?;
        let candidates = callbacks.iter().filter(|callback| {
            callback.trigger == Trigger::Use
                && callback.selector.appearance == Some(1855)
                && callback.selector.matches_position(Position {
                    x: 33571,
                    y: 31952,
                    floor: -14,
                })
        });
        let mut tracks = [
            ("questpc7/hero/programme", 3),
            ("questpc7/hero/constructs", 10),
            ("questpc7/hero/maxxen", 1),
            ("hero_rathleton/access_door", 0),
        ]
        .into_iter()
        .map(|(key, value)| (format!("oteryn:quest-progress/{key}"), value))
        .collect();
        let callback =
            unique_eligible(candidates.clone(), &tracks, None).ok_or("Maxxen chest Use")?;
        let reward = callback.item_reward().as_ref().ok_or("Maxxen reward")?;
        let mut outputs = std::collections::BTreeMap::from([(reward.item.as_str(), reward.count)]);
        for output in &reward.backpack_outputs {
            *outputs.entry(output.item.as_str()).or_default() += output.count;
        }
        // The mint reserves one slot for the root and one per direct output.
        assert_eq!(1 + reward.backpack_outputs.len(), outputs.len());
        // Crystal 201189f8 actions_reward.lua:4–8.
        assert_eq!(
            outputs,
            std::collections::BTreeMap::from([
                ("oteryn:item.tibia.i21203", 5),
                ("oteryn:item.tibia.i3035", 4),
                ("oteryn:item.tibia.i21897", 1),
                ("oteryn:item.tibia.i9058", 1),
                ("oteryn:item.tibia.i836", 1),
            ])
        );
        tracks.insert("oteryn:quest-progress/questpc7/hero/programme".into(), 4);
        assert!(unique_eligible(candidates, &tracks, None).is_none());
        Ok(())
    }

    #[test]
    fn orchid_cooldown_leaves_the_staging_door_usable() -> Result<(), String> {
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("asura")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(loaded.catalogue())?;
        let find = |suffix: &str| {
            let key = format!("oteryn:quest-callback/engenc/asura/{suffix}");
            callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)
        };
        let door = find("s3/door")?;
        let orchid = find("orchid/entry")?;
        let encounter = orchid.effects.encounter.as_ref().ok_or("encounter")?;
        let staging = Some(local(encounter.players.first().ok_or("staging tile")?.from));
        let mut tracks: std::collections::BTreeMap<_, _> = door
            .storage
            .iter()
            .chain(&orchid.storage)
            .map(|gate| (gate.track.clone(), gate.minimum))
            .collect();
        let clock = &orchid.operations().next().ok_or("Orchid cooldown")?.track;
        let now = 1_800_000_000;
        for (last_kill, expected) in [
            (now, door),
            (now - 71_999, door),
            (now - 72_000, orchid),
            (0, orchid),
        ] {
            tracks.insert(clock.clone(), last_kill);
            for pair in [[door, orchid], [orchid, door]] {
                assert_eq!(
                    unique_eligible_at(pair, &tracks, staging, Some(now)),
                    Some(expected)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn q8_unnatural_selection_selects_ordered_skull_viewpoints()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::{BootPins, BundleCollisionIndexExt, boot, tests};
        use oteryn_world_bundle::{bundle, writer};

        let id = |tag| [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world_id = crate::foundation::WorldId::decode(&id(1))?;
        let channel = crate::foundation::ChannelId::decode(&id(2))?;
        let (bytes, mut pins) =
            tests::bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i10205");
        let mut source = bundle::read(&bytes)?;
        let mut bones = source.sectors[0].tiles[6].clone();
        // Crystal corpse.lua:69-73, with the top-level stack retained by the shipped map.
        bones.x = 33054;
        bones.y = 31312;
        bones
            .items
            .insert(1, source.sectors[0].tiles[4].items[1].clone());
        source.manifest.world.max_x = bones.x + 1;
        source.manifest.world.max_y = bones.y + 1;
        source.manifest.world.floors.insert(0, -8);
        source.sectors.insert(
            0,
            bundle::Sector {
                floor: -8,
                sx: bones.x / 32,
                sy: bones.y / 32,
                tiles: vec![bones],
            },
        );
        let bytes = writer::write(&source.manifest, &source.sectors, &source.spawns)?;
        pins.digest = bundle::read(&bytes)?.digest;
        let digest = pins
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: format!("sha256:{digest}"),
                bundle: pins,
                start: TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
            },
            world_id,
            channel,
            |key| {
                if key == "oteryn:item.tibia.i10205" {
                    return Some(crate::map::facts::ItemDefinition {
                        reference: std::num::NonZeroU32::new(2)?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    });
                }
                tests::door_items(key)
            },
        )?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle index".into());
        };
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("q8")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(loaded.catalogue())?;
        let position = TilePos {
            x: 33054,
            y: 31312,
            floor: -8,
        };
        let skull = callbacks
            .iter()
            .find(|callback| {
                callback.trigger == Trigger::Use
                    && callback.key == "oteryn:quest-callback/unnatural-selection-skull"
            })
            .ok_or("skull pickup callback")?;
        assert!(matches(
            index.map(),
            skull,
            placement_key(position, 2).ok_or("pile of bones")?
        ));
        assert!(!matches(
            index.map(),
            skull,
            placement_key(position, 1).ok_or("tile below the bones")?
        ));
        let reward = skull.item_reward().as_ref().ok_or("source skull reward")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i10159", 1)
        );
        let [pickup] = skull.storage.as_slice() else {
            return Err("expected one skull pickup guard".into());
        };
        assert!(pickup.track.ends_with("/mission01"));
        assert_eq!((pickup.minimum, pickup.maximum, pickup.set), (1, 1, 2));
        let views = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/unnatural-selection-view-")
            })
            .collect::<Vec<_>>();
        assert_eq!(
            views
                .iter()
                .map(|view| view.storage[0].minimum)
                .collect::<std::collections::BTreeSet<_>>(),
            (1..=11).collect()
        );
        // Crystal movements_mission2_all_around_the_world.lua:20-36 registers
        // these two edges under the same fifth stage.
        for (x, y, floor, stage) in [
            (33263, 31834, -1, 1),
            (32711, 31668, -1, 2),
            (32537, 31772, -1, 3),
            (33216, 32450, -1, 4),
            (33149, 32841, -2, 5),
            (33153, 32845, -2, 5),
            (32689, 32742, -4, 6),
            (32346, 32808, -2, 7),
            (32789, 31238, -3, 8),
            (32236, 31096, -2, 9),
            (32344, 32265, 0, 10),
            (32316, 31752, 0, 11),
        ] {
            let position = tile(Position { x, y, floor });
            let ground = placement_key(position, 0).ok_or("viewpoint ground")?;
            let above = placement_key(position, 1).ok_or("object above viewpoint")?;
            let found = views
                .iter()
                .copied()
                .filter(|callback| matches(index.map(), callback, ground))
                .collect::<Vec<_>>();
            let [callback] = found.as_slice() else {
                return Err(format!("expected one callback for stage {stage}").into());
            };
            assert_eq!(callback.trigger, Trigger::StepIn);
            let [guard] = callback.storage.as_slice() else {
                return Err("expected one stage guard".into());
            };
            assert_eq!(
                (guard.minimum, guard.maximum, guard.set),
                (stage, stage, stage + 1)
            );
            let [skull] = callback.present.as_slice() else {
                return Err("expected exactly one carried-item prerequisite".into());
            };
            assert_eq!(
                (skull.item.as_str(), skull.count),
                ("oteryn:item.tibia.i10159", 1)
            );
            let catalogue = loaded.catalogue();
            let transition = catalogue
                .transition(&callback.key)
                .ok_or("lowered viewpoint")?;
            let mut tracks = std::collections::BTreeMap::from([(guard.track.clone(), stage)]);
            let changes = catalogue
                .evaluate(transition, &tracks, 0)
                .map_err(|error| format!("{error:?}"))?;
            let [change] = changes.as_slice() else {
                return Err("expected exactly one mission change".into());
            };
            assert_eq!((change.before, change.after), (stage, stage + 1));
            tracks.insert(guard.track.clone(), stage + 1);
            assert_eq!(
                catalogue.evaluate(transition, &tracks, 0),
                Err(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch)
            );
            assert!(!matches(index.map(), callback, above));
            assert!(!callback.return_on_failure);
        }
        Ok(())
    }

    #[test]
    fn unread_lion_sign_selects_one_milestone_in_either_order() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for animal in ["snake", "lizard", "scorpion", "hyena"] {
            let find = |prefix| {
                let key = format!("oteryn:quest-callback/{prefix}{animal}");
                callbacks.iter().find(|row| row.key == key).ok_or(key)
            };
            let native = find("authored-lions-rock-inscription-")?;
            let tales = find("tibia-tales/lion-sign-")?;
            let mut tracks = std::collections::BTreeMap::from([
                (native.storage[0].track.clone(), 0),
                (native.storage[1].track.clone(), 5),
            ]);
            for order in [[native, tales], [tales, native]] {
                assert_eq!(
                    unique_eligible(order, &tracks, None).map(|c| &c.key),
                    Some(&native.key)
                );
            }
            tracks.insert(native.storage[0].track.clone(), 1);
            assert!(unique_eligible([native, tales], &tracks, None).is_none());
        }
        Ok(())
    }

    #[test]
    fn native_selector_mismatch_never_falls_back_to_empty_legacy_selector()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::BundleCollisionIndexExt;
        let world = crate::map::boot::tests::door_world()?;
        let mut world_bytes = [1; 16];
        world_bytes[6] = 0x70;
        world_bytes[8] = 0x80;
        let world_id = crate::foundation::WorldId::decode(&world_bytes)?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle index".into());
        };
        let map = index.map();
        let position = crate::map::boot::tests::DOOR_AT;
        let key = crate::map::view::placement_key(position, 1).ok_or("source key")?;
        let base = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or("source tile")?;
        let id = *base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(1)
            .ok_or("source object")?
            .0;
        let appearance = map
            .facts
            .base_entry(position, 1, id)
            .ok_or("source appearance")?
            .appearance_id;
        let mut callback = world_callbacks::load()?
            .into_iter()
            .next()
            .ok_or("callback")?;
        callback.key = "oteryn:quest-callback/native-selector-regression".into();
        callback.selector.position = None;
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = None;
        callback.selector.native = Some(world_callbacks::NativeSelector {
            position: Position {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
            ordinal: 1,
            appearance,
        });
        assert!(
            matches(map, &callback, key),
            "real bare source binds exactly"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x += 1;
        assert!(
            !matches(map, &callback, key),
            "wrong native position must not use all-None legacy fallback"
        );
        callback.selector.appearance = Some(appearance);
        assert!(
            !matches(map, &callback, key),
            "appearance alone cannot authorize native mismatch fallback"
        );
        callback.selector.position = Some(Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        });
        assert!(
            matches(map, &callback, key),
            "retained exact legacy source position and door appearance remain valid"
        );
        callback.selector.position = None;
        callback.selector.appearance = None;

        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x -= 1;
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance.checked_add(1).ok_or("appearance")?;
        assert!(
            !matches(map, &callback, key),
            "wrong native appearance must not use legacy fallback"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance;
        callback.selector.native.as_mut().ok_or("selector")?.ordinal = 0;
        assert!(
            !matches(map, &callback, key),
            "wrong native stack ordinal must not use legacy fallback"
        );
        Ok(())
    }
}

#[cfg(test)]
mod step_in_tests;
