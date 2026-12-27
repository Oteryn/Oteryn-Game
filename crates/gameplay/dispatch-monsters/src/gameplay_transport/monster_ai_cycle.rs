//! The reads and rules of one monster pass: whom a creature may see and hit, with what, and when the
//! next pass runs. The pass itself is driven by `oteryn-gameplay-dispatch`.
use crate::ai::ResourceLimit;
use crate::ai_monster_melee::MeleeDefinition;
use crate::ai_think::targeting::TargetCandidate;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::{LogicalCell, ProjectV2AuthoringProfileData, ProjectV2BehaviorAuthoring};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{ChannelAttackStates, ChannelSpellStates, TurnCatalogue};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;

pub mod companion;
pub mod player_areas;

/// Names an actor inside one runtime scope and generation, for a set over the World census. The
/// think table's own key is a digest, too dear to compute for every creature of the World.
pub const fn slot_key(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

/// SPAWN-CEILINGS-1 (Codex 4243397472): read one position per supplied player.
/// `melee_targets` verifies each player's current session, vitals, invisibility and protection.
pub fn think_player_census(
    runtime: &ChannelRuntimeV1,
    players: impl IntoIterator<Item = (ExactActorRef, GameSessionId)>,
) -> Vec<(
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
)> {
    players
        .into_iter()
        .filter_map(|(actor, session)| {
            let position = runtime.read_actor_position(actor).ok()?;
            Some((actor, position, Some(session)))
        })
        .collect()
}

/// SPAWN-CEILINGS-1 (Codex 4243189401): when the coalesced pass after one at `now_us` runs. A
/// pass runs at the next swing pass (`swing_due_us`, one `CREATURE_THINK_INTERVAL_MILLIS` after
/// the last). When a think falls due sooner (`earliest_think_us`), the next pass runs at that
/// time, and a think still due now, left over by the window's `CREATUREAI0-RL-05` budget, runs
/// at the start of the next `CREATUREAI0_THINK_WINDOW_MICROS` window, whose budget is fresh. So a
/// backlog of N due thinks takes ceil(N / 1,024) owner windows, not ceil(N / 1,024) think
/// intervals, and a creature whose think was deferred is not delayed again by the pass cadence.
pub fn next_monster_ai_pass_us(
    now_us: u64,
    swing_due_us: u64,
    earliest_think_us: Option<u64>,
) -> u64 {
    let Some(earliest) = earliest_think_us else {
        return swing_due_us;
    };
    let window = crate::ai_think::CREATUREAI0_THINK_WINDOW_MICROS;
    let next_window = (now_us / window).saturating_add(1).saturating_mul(window);
    if earliest <= now_us {
        next_window.min(swing_due_us)
    } else {
        earliest.min(swing_due_us)
    }
}

/// Whether thinks a bounded pass left due may run in another pass of the same window. Without
/// room in the window they wait for the next one, as [`next_monster_ai_pass_us`] says.
pub fn backlog_runs_on(now_us: u64, earliest_think_us: Option<u64>, window_has_room: bool) -> bool {
    window_has_room && earliest_think_us.is_some_and(|due| due <= now_us)
}

/// SPAWN-CEILINGS-1 (Codex 4242381774): the swings of one pass over the `len` monsters whose
/// think holds a target, as (first index, count). It replaces `AI01-EVALUATION-WORK` 8, which
/// left a Channel of hundreds of targeting monsters swinging once in dozens of passes: a pass
/// swings every one of them up to `CREATUREAI0-RL-05`, and above it the cursor serves the rest
/// first in the next passes. A swing is one evaluation of at most `CREATUREAI0-RL-06` units, and
/// a pass swings once per `CREATURE_THINK_INTERVAL_MILLIS` (20 owner windows; the passes between
/// only run thinks left due, Codex 4243189401), so the swings stay within one window's think
/// budget.
pub fn swing_window(len: usize, cursor: usize) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    (
        cursor % len,
        len.min(crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW),
    )
}

/// BUNDLE-MONSTER-AI-1: whether `cells` are a World Bundle's.
#[cfg(any(test, feature = "test-support"))]
pub fn bundle_cells(cells: &crate::content::NativeEntryMovementCells) -> bool {
    matches!(
        cells.index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    )
}

/// A present dead actor still has an observable vitals state until respawn. It must
/// not occupy the nearest-candidate slot and prevent attacks on a living player.
pub fn current_player_target<'a>(
    runtime: &ChannelRuntimeV1,
    states: &'a ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<&'a crate::spell::cast::PlayerSpellState> {
    if runtime.actor_staff_visibility(actor).ok()?.0
        || states.is_dead(actor)
        || states.has_pending_spell_commit(actor, session)
        || runtime.assert_actor_spell_unreserved(actor).is_err()
    {
        return None;
    }
    let state = states.get(runtime, actor, session)?;
    (state.vitals().health > 0).then_some(state)
}

pub fn think_candidates(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    now: u64,
    targets: &[(
        ExactActorRef,
        MovementLocalPosition,
        GameSessionId,
        bool,
        bool,
    )],
) -> Vec<TargetCandidate> {
    targets
        .iter()
        .filter_map(|(actor, position, session, invisible, protected)| {
            let state = current_player_target(runtime, states, *actor, *session)?;
            Some(TargetCandidate {
                actor: *actor,
                position: *position,
                eligible: !*protected,
                invisible: *invisible,
                recifar_disguise: recifar_disguise(state, *position, now),
                health: u64::from(state.vitals().health),
                // The per-creature think fills this from its generation-owned damage ledger.
                damage: 0,
            })
        })
        .collect()
}

/// SPAWN-1a (CREATURE-AI-0 §6.3): runs the respawn occurrences due at `now` with the MOVE-RL-11
/// reference view. It needs no melee content. A refusal leaves the occurrences pending.
#[cfg(any(test, feature = "test-support"))]
pub fn drive_owner_spawns(runtime: &mut ChannelRuntimeV1, now: u64) {
    let _ = oteryn_gameplay_monster_ai::monster_owner_cycle::respawn_job::drive_owner_spawns(
        runtime, now, None,
    );
}

/// One monster the first playable melee dispatch serves: a wild hostile Creature whose bound
/// profile has a native melee schedule.
pub struct QualifiedMelee<'a> {
    pub behavior: &'a ProjectV2BehaviorAuthoring,
    pub definition: MeleeDefinition,
    pub race_key: String,
    pub conditions: Vec<crate::foundation::ConditionDefinition>,
    pub source: Option<crate::creature_auto_attack::MeleeSource>,
}

pub fn qualified_melee<'a>(
    runtime: &ChannelRuntimeV1,
    content: &'a crate::content::native_gameplay::NativeGameplayState,
    catalogue: &TurnCatalogue,
    actor: ExactActorRef,
) -> Option<Vec<QualifiedMelee<'a>>> {
    let role = crate::monster_summon::current_source_creature_role(runtime, actor).ok()?;
    if !matches!(
        role,
        crate::monster_summon::CurrentSourceCreatureRole::Ordinary
            | crate::monster_summon::CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    melee_entries(runtime, content, catalogue, actor).filter(|entries| {
        entries
            .iter()
            .all(|entry| entry.behavior.targeting.hostile && entry.behavior.targeting.can_target)
    })
}

/// The melee entries of any live creature's profile, whoever commands it.
pub fn melee_entries<'a>(
    runtime: &ChannelRuntimeV1,
    content: &'a crate::content::native_gameplay::NativeGameplayState,
    catalogue: &TurnCatalogue,
    actor: ExactActorRef,
) -> Option<Vec<QualifiedMelee<'a>>> {
    let snapshot = runtime.companion_snapshot(actor).ok()?;
    let record = catalogue.record(
        content,
        &snapshot.state.policy.definition_key,
        &snapshot.state.policy.definition_revision,
    )?;
    let ProjectV2AuthoringProfileData::Behavior(behavior) = &record.behavior.as_ref()?.data else {
        return None;
    };
    let source_at = |index| {
        let definitions = record.attack_definitions.as_ref()?;
        crate::creature_auto_attack::MeleeSource::from_native(
            &record.profile.target,
            index,
            &definitions.records,
            &definitions.profiles,
            content.source_digest(),
        )
        .ok()
    };
    // Retain every qualified melee source in authored order. The legacy balance binding
    // applies only to its matching slot; it cannot erase the remaining native entries.
    let mut entries = Vec::new();
    for (index, schedule) in behavior.attacks.iter().enumerate() {
        let source = source_at(index);
        let legacy = record.monster_melee.as_ref().filter(|melee| {
            schedule.ability == melee.ability
                && schedule.interval_ms == melee.interval_ms
                && schedule.chance_ppm == melee.chance_ppm
        });
        let (minimum, maximum) = if let Some(melee) = legacy {
            (melee.minimum, melee.maximum)
        } else if let Some(source) = &source {
            (source.minimum, source.maximum)
        } else {
            continue;
        };
        let make_definition = if legacy.is_some() {
            MeleeDefinition::new
        } else {
            MeleeDefinition::new_native
        };
        let Some(definition) = make_definition(
            content.source_digest(),
            schedule.interval_ms,
            schedule.chance_ppm,
            minimum,
            maximum,
        ) else {
            continue;
        };
        let definition = definition.with_entry_index(u16::try_from(index).ok()?);
        let conditions = source
            .as_ref()
            .map_or_else(Vec::new, |source| source.conditions().to_vec());
        let source =
            source.filter(|source| source.admits_bite_definition(runtime, actor, definition));
        if source.is_none() && legacy.is_none() {
            continue;
        }
        entries.push(QualifiedMelee {
            behavior,
            definition,
            race_key: snapshot.state.policy.definition_key.clone(),
            conditions,
            source,
        });
    }
    (!entries.is_empty()).then_some(entries)
}

pub fn recifar_disguise(
    state: &crate::spell::cast::PlayerSpellState,
    position: MovementLocalPosition,
    now: u64,
) -> bool {
    oteryn_gameplay_quests::quest::make_believe::recifar(position.x, position.y, position.floor)
        && crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
            state.owned_conditions(),
            now,
        )
}

/// One melee pass's player candidates from the melee census, sorted by placement: each with its
/// position, session, invisibility and protection. A player whose control was lost is a
/// candidate only while its in-fight deadline holds it in the world (ATTACK0-RL-03).
pub fn melee_targets(
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &ChannelAttackStates,
    census: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    now: u64,
) -> Vec<(
    ExactActorRef,
    MovementLocalPosition,
    GameSessionId,
    bool,
    bool,
)> {
    let semantic_now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
    let mut targets = census
        .iter()
        .filter_map(|(actor, position, session)| {
            let session = (*session)?;
            let state = current_player_target(runtime, states, *actor, session)?;
            let invisible = state.owned_invisible_at(now).ok()?
                || runtime.actor_staff_visibility(*actor).ok()?.1;
            let protected =
                attack.creature_target_protection(runtime, *actor, session, semantic_now)?;
            let p = position.position();
            let tile = room
                .movement_cells()
                .spell_tiles()
                .lookup(
                    room.movement_cells().scope(),
                    LogicalCell {
                        x: p.x,
                        y: p.y,
                        z: i32::from(p.floor),
                    },
                )
                .ok()?;
            Some((
                *actor,
                p,
                session,
                invisible,
                protected || tile.flags().protection_zone,
            ))
        })
        .collect::<Vec<_>>();
    targets.sort_by_cached_key(|(actor, ..)| actor.placement_identity());
    targets
}

/// Keep the nearest eligible players in the same order as creature Think. Each target comes with
/// its index in the pass's target list.
pub fn local_target_indices(
    origin: MovementLocalPosition,
    sense_invisible: bool,
    targets: impl IntoIterator<Item = (usize, (MovementLocalPosition, bool, bool))>,
) -> Vec<usize> {
    use crate::ai_think::targeting::plane_distance;
    use std::collections::BinaryHeap;

    let limit = ResourceLimit::PerceptionCandidates.maximum();
    let mut nearest = BinaryHeap::with_capacity(limit);
    for (index, (position, invisible, protected)) in targets {
        // CREATURE-AI-1 §2.1 item 2: perception is VIS-1's `can_see` from the player.
        if protected
            || (invisible && !sense_invisible)
            || position.floor != origin.floor
            || !crate::ai_think::targeting::sees(position, origin)
        {
            continue;
        }
        // The census is already sorted by placement identity, the distance tie-breaker.
        let candidate = (plane_distance(origin, position), index);
        if nearest.len() < limit {
            nearest.push(candidate);
        } else if let Some(mut farthest) = nearest.peek_mut()
            && candidate < *farthest
        {
            *farthest = candidate;
        }
    }
    nearest
        .into_sorted_vec()
        .into_iter()
        .map(|(_, index)| index)
        .collect()
}

/// How many slots a pass reads the placement identities of ahead of the questions for them.
pub const ACTOR_NAMES_PER_PASS: usize = 1_024;

#[cfg(any(test, feature = "test-support"))]
pub struct NativeAiLastPhase<'a> {
    pub room: Option<&'a QualifiedNativeEntryRoom>,
    pub phase: std::cell::Cell<&'static str>,
}

#[cfg(any(test, feature = "test-support"))]
impl NativeAiLastPhase<'_> {
    pub fn set(&self, phase: &'static str) {
        self.phase.set(phase);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for NativeAiLastPhase<'_> {
    fn drop(&mut self) {
        if let Some(room) = self.room {
            crate::gameplay_transport::monster_profile_cycle::native_owner_turn(
                room,
                self.phase.get(),
                "return",
            );
        }
    }
}

/// Whether a turn has work of its own, apart from the think interval and a due
/// source death.
pub fn native_work_due(runtime: &ChannelRuntimeV1, states: &ChannelSpellStates, now: u64) -> bool {
    states
        .monster_melee
        .creature_ai
        .has_movement_melee_retry(runtime)
        || states.primal_callbacks.has_native_due(now)
        || states.soul_war_callbacks.has_native_due(now)
        || states.native_callbacks.has_native_due(now)
        || states.rotten_blood_callbacks.has_native_due(now)
        || states.native_profile_pass.has_pending()
        || states.spite_steps.creatures.is_pending()
        || states.rotten_area.pending()
        || runtime.has_pending_source_creature_deaths()
}

pub fn spite_step_allows_cycle(result: Result<bool, KillDrainError>) -> bool {
    match result {
        Ok(drained) => drained,
        Err(error) => {
            let error = error.into_durability();
            // The driver already named the reason of an occurrence it ended.
            if !matches!(error, crate::durability::DurabilityError::CommitRejected) {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_source_callback_retained(
                    "spite_global",
                    &error,
                );
            }
            true
        }
    }
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    pub fn publish_melee_armor_block(
        &self,
        runtime: &mut ChannelRuntimeV1,
        attacker: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
    ) {
        if let Some(map) = self.bundle_map()
            && let Ok(at) = runtime.read_actor_position(target)
            && let Some(tile) = oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene::wire_position(at.position())
            && let Ok(stamp) = runtime.issue_owner_work()
            // Crystal game.cpp:128–132, 7283–7286: full armor absorption shows BLOCKHIT.
            && let Some(cue) = crate::map::facts::CreatureVisualCue::effect_from_registered_source(
                runtime, stamp, attacker, tile, 4,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
        // Qualification needs both exact actors; an ordinary visual only carries a tile.
        // The disposable node-boot harness explicitly enables this private evidence.
        if cfg!(any(test, feature = "test-support"))
            || std::env::var_os("OTERYN_QUALIFICATION_ARMOR_BLOCKS").as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
            self.states.server_messages.send_current(
                session,
                ServerMessage::StatusText(format!(
                    "Armor block {:032x}/{} {:032x}/{}",
                    u128::from_be_bytes(attacker.placement_identity()),
                    attacker.actor_local_generation(),
                    u128::from_be_bytes(target.placement_identity()),
                    target.actor_local_generation(),
                )),
            );
        }
    }

    /// One coalesced creature think pass, driven by the shared source-owner cycle.
    /// Player count never multiplies monster attack frequency.
    pub async fn drain_monster_melee(&self) {
        #[cfg(any(test, feature = "test-support"))]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        if !self.host.drain_cloak_blood_events().await {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_arena");
        self.host.drain_arena_matches(self.owner_now().get()).await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_bak_claims");
        self.host.drain_bak_first_think_claims().await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_permit");
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_inner");
        if let Err(error) = self
            .host
            .drain_monster_melee_with_permit(permit, self.owner_now())
            .await
        {
            error.report();
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_complete");
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_monster_melee_at(
        &self,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        if !self.host.drain_cloak_blood_events().await {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_arena");
        self.host.drain_arena_matches(now.get()).await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_bak_claims");
        self.host.drain_bak_first_think_claims().await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_permit");
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_inner");
        if let Err(error) = self.host.drain_monster_melee_with_permit(permit, now).await {
            error.report();
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_complete");
    }

    /// The fields that turns from memory left to write. Nothing queued: no pass.
    pub async fn write_source_casts(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) {
        let queued = self
            .states
            .spell_states
            .try_lock()
            .is_ok_and(|states| states.native_profile_pass.has_source_casts());
        if queued
            && let Some(room) = self.host.monster_ai_room()
            && let Some(content) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
        {
            self.flush_source_casts(permit, room, content).await;
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiContent {
    #[serde(borrow)]
    pub callbacks: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static AI: std::sync::LazyLock<AiContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/think-callbacks.json"
    ))
    .expect("invalid encounters/think-callbacks content")
});

#[test]
pub fn load_ai_content() {
    assert!(!AI.callbacks.is_empty());
}
