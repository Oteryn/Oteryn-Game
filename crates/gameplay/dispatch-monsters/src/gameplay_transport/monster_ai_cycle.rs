//! The reads and rules of one monster pass: whom a creature may see and hit, with what, and when the
//! next pass runs, and the pass itself.
use crate::ability::creature_bite::ReentryProtection;
use crate::ai::ResourceLimit;
use crate::ai::{AiProvenance, AiProvenanceInput};
use crate::ai_monster_melee::MeleeDefinition;
use crate::ai_monster_melee::{Dispatch, think_target_only};
use crate::ai_think::targeting::TargetCandidate;
use crate::ai_think::{AttackReadiness, CreatureThinkInput, PerceivedPlayer, PerceivedPlayerId};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::{LogicalCell, ProjectV2AuthoringProfileData, ProjectV2BehaviorAuthoring};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{ChannelAttackStates, ChannelSpellStates, TurnCatalogue};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use crate::gameplay_transport::monster_ai_cycle::player_areas::PlayerAreas;
use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{RuntimeUser, wait_runtime};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

pub mod companion;
pub mod player_areas;

/// The secondary conditions that one native melee entry puts on the bitten player.
pub struct PlayerBiteConditions {
    pub definitions: Vec<crate::foundation::ConditionDefinition>,
    pub occurrence_text: String,
    pub stamp: crate::foundation::RuntimeWorkStamp,
}

/// One monster bite as the player's defence, charms and shielding training receive it.
pub struct PlayerBite<'a> {
    pub source: ExactActorRef,
    pub root: oteryn_simulation_determinism::GameplayDecisionRoot,
    pub occurrence: oteryn_simulation_determinism::DecisionOccurrenceId,
    pub sequence: u64,
    pub race: &'a str,
    pub conditions: Option<PlayerBiteConditions>,
    pub states: &'a mut ChannelSpellStates,
    pub attack: &'a mut ChannelAttackStates,
    pub formula: Option<&'a crate::spell::mana_training::CompiledTrainingFormula>,
    pub trained: &'a mut Vec<(ExactActorRef, GameSessionId)>,
}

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
        if let Err(error) = self.drain_monster_melee_with_permit(permit, now).await {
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

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// Names the earlier work that took this turn, for a source death that stays queued.
    async fn source_death_waits(&self, work: &'static str) -> Result<(), KillDrainError> {
        self.states.spell_states.lock().await.source_death_stop = Some(work);
        Ok(())
    }

    pub async fn drain_monster_melee_with_permit(
        &self,
        permit: crate::durability::spell_owner_commit::SpellLanePermit,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), KillDrainError> {
        #[cfg(any(test, feature = "test-support"))]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_retained_uses");
        self.host.drain_retained_soul_war_uses(&permit).await?;
        // Another owner turn may have retained a health callback between the
        // map-bootstrap preflight and acquisition of this physical lane.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_cloak_permit");
        if !self.host.drain_cloak_blood_with_permit(&permit).await? {
            return self.source_death_waits("cloak_blood").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_uncredited");
        if self.drain_uncredited_herald_defeat().await
            || self.host.uncredited_source_corpse_worked(&permit).await?
        {
            return self.source_death_waits("uncredited_corpse").await;
        }
        if !Box::pin(self.host.drain_herald_floor_reset(&permit)).await {
            return self.source_death_waits("herald_floor").await;
        }
        let monster_room = self.host.monster_ai_room();
        if let Some(room) = monster_room
            && !Box::pin(
                self.host
                    .drain_herald_fire_field_attack(&permit, room, now.get()),
            )
            .await
        {
            return self.source_death_waits("herald_fire").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_step_due");
        if self
            .host
            .selected_creature_source_step_worked(&permit, now.get())
            .await?
        {
            return self.source_death_waits("creature_step").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_spite_due");
        if !spite_step_allows_cycle(self.drive_spite_global_due(&permit, now.get()).await) {
            return self.source_death_waits("spite_step").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_item_expiry");
        if !self.drain_w01_death_item_expiry(&permit, now.get()).await? {
            return self.source_death_waits("item_expiry").await;
        }
        self.host.gc_shared_rotten_areas(now.get());
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_malice_due");
        if self
            .host
            .drain_detached_malice_before_source_death(&permit, now.get())
            .await?
        {
            return self.source_death_waits("malice").await;
        }
        if self
            .drain_detached_rotten_before_source_death(&permit, now.get())
            .await?
        {
            return self.source_death_waits("rotten").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_primal_core");
        // Snapshot the real core prefix before native owners. While present,
        // only its detached retained Primal work runs; no fresh Think/expiry sweep.
        if self.rooms().gate_monster_ai().is_some_and(|room| {
            room.pinned_activity_source_room()
                == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        }) {
            let head = self.states.attack.lock().await.kills().core_head();
            match head {
                Ok(Some((target, _, Some(cutoff)))) => {
                    self.host
                        .drain_primal_core_prefix_with_permit(&permit, target, cutoff.get())
                        .await?;
                    return Ok(());
                }
                Ok(None) => {}
                Ok(Some((_, _, None))) | Err(()) => return Err(KillDrainError::local(())),
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_primal_prefix");
        let primal_source_pending = self
            .states
            .spell_states
            .lock()
            .await
            .primal_callbacks
            .normal_pending()
            .is_some_and(|pending| !pending.source_ready());
        if primal_source_pending {
            self.host.finish_primal_normal_source(&permit).await?;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_primal_due");
        if self
            .host
            .drain_selected_primal_source_work(&permit, now.get())
            .await?
        {
            return self.source_death_waits("primal").await;
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_source_casts");
        self.write_source_casts(&permit).await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_health_names");
        let health_names = self.read_native_health_names(&permit).await?;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_content");
        let Some(content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(());
        };
        // Qualification binds these immutable cells to the compiled artifact.
        // Compare that retained generation without bulk hashing under the runtime lock.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_arbiter");
        let wait = wait_runtime(RuntimeUser::Monsters);
        let mut runtime = wait.held(self.runtime.lock().await);
        let (retained_work, source_due, facts_due) = {
            let Ok(mut states) = self.states.spell_states.try_lock() else {
                return Ok(());
            };
            let Ok(next) = self.host.next_source_work_due(&runtime, &states, content) else {
                states.source_death_stop = Some("source_work");
                return Ok(());
            };
            let source_due = next.is_some_and(|due| due <= now.get());
            let retained = source_due
                || runtime.has_pending_source_creature_deaths()
                || states.native_profile_pass.has_pending()
                || states.spite_steps.creatures.is_pending();
            // Nothing below has changed the runtime yet, so a stale copy is read
            // again here, before this turn, with no guard held.
            let turn_due = retained
                || native_work_due(&runtime, &states, now.get())
                || (now.get() >= states.next_monster_ai_pass_us
                    && !states.monster_melee.creature_ai.is_empty());
            let facts_due = self
                .host
                .monster_ai_room()
                .filter(|_| turn_due)
                .and_then(|room| self.monster_turn_facts_due(&runtime, &mut states, room, content));
            (retained, source_due, facts_due)
        };
        if let Some(request) = facts_due
            && let Some(room) = self.host.monster_ai_room()
        {
            drop(runtime);
            self.load_monster_turn_facts(room, content, request).await;
            return Box::pin(self.drain_monster_melee_with_permit(permit, now)).await;
        }
        // SPAWN-1a (CREATURE-AI-0 §6.3): the respawn occurrences due on this owner turn run
        // before the creature think pass, whether or not melee content is active.
        if !retained_work {
            let _ = crate::monster_owner_cycle::respawn_job::drive_owner_spawns(
                &mut runtime,
                now.get(),
                Some(self.movement_cells()),
            );
            self.host.arena_match_tick(&mut runtime);
            self.host.tibiadrome_tick(&mut runtime);
        }
        // BUNDLE-MONSTER-AI-1: the pass reads the combat room, the entry room on the fixture
        // World and its bundle view (bundle cells and map revision) on a bundle World.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_room");
        let Some(room) = self.host.monster_ai_room() else {
            return Ok(());
        };
        // Qualification binds these immutable cells to the compiled artifact.
        // Compare that retained generation without bulk hashing under the runtime lock.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_fences");
        if runtime.owner_fence().is_err()
            || content.source_digest() != runtime.content_pin().server_artifact_digest()
            || room.movement_cells().scope().generation_digest
                != runtime.content_pin().server_artifact_digest()
        {
            return Ok(());
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_health_seal");
        let native_health_names = match self.seal_native_health_names(&runtime, health_names) {
            Ok(observations) => observations,
            Err(()) => return Err(KillDrainError::local(())),
        };
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_states");
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return Ok(());
        };
        // A lethal producer may have won the runtime lock after the detached
        // snapshot. Revalidate before any fresh native work; retry detached.
        if room.pinned_activity_source_room()
            == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        {
            let Ok(attack) = self.states.attack.try_lock() else {
                return Ok(());
            };
            if !matches!(attack.kills().core_head(), Ok(None)) {
                return Ok(());
            }
        }

        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_prepared_death");
        if states.source_death_action_ready {
            drop(states);
            drop(runtime);
            self.host
                .finish_prepared_source_death_action(&permit)
                .await?;
            return Ok(());
        }
        states.source_death_stop = Some("turn");
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_rotten");
        if states.rotten_area.pending()
            && (!retained_work
                || self
                    .source_profile_pass_can_resume(&runtime, &states, content, now.get())
                    .unwrap_or(false))
        {
            drop(states);
            drop(runtime);
            self.finish_rotten_area(&permit).await?;
            return Ok(());
        }
        // The source-qualified callback owner already owns this Primal room.
        // Retain the catalogue owner's route for other qualified main rooms.
        if !retained_work
            && room.pinned_activity_source_room()
                != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        {
            self.host
                .primal_menace_tick(&mut runtime, room, content, now.get() / 1_000);
        } else if !retained_work {
            // Deaths in the Primal room itself draw the same Hazard drops.
            self.host.hazard_drops(&mut runtime, now.get() / 1_000);
            self.host.primal_pods_tick(&mut runtime, now.get() / 1_000);
        }
        if !retained_work && let Ok(Some(actor)) = runtime.tick_activity_boss_form(now.get()) {
            let ai = &mut states.monster_melee.creature_ai;
            if ai.state(actor).is_some() {
                let _ = ai.refresh_current_native_creature(&runtime, content, actor);
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_periodic_due");
        let periodic_pass = !retained_work && now.get() >= states.next_monster_ai_pass_us;
        if periodic_pass {
            runtime.learn_actor_names(ACTOR_NAMES_PER_PASS);
            self.host
                .wake_open_rooms(&mut runtime, &states, room.movement_cells(), now.get());
            for (session, message) in
                self.host
                    .encounter_phases_tick(&mut runtime, &states, now.get())
            {
                self.states.chat.push_quest_feedback(session, message);
            }
            self.host.dispatch_shard_explosions(
                &runtime,
                &mut states,
                SemanticTimeMicros::from_micros(now.get()),
            );
            self.host
                .tick_linked_waves(&mut runtime, room.movement_cells());
            self.host
                .apply_wave_curses(&runtime, &mut states, now.get());
        } else if !retained_work {
            self.host.tick_due_fire(&mut runtime, &states, now.get());
        }
        if !periodic_pass && !source_due && !native_work_due(&runtime, &states, now.get()) {
            return Ok(());
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_clock_sequence");
        let (due, sequence) = if periodic_pass {
            let Some(due) = now
                .get()
                .checked_add(crate::ai_think::CREATURE_THINK_INTERVAL_MILLIS * 1_000)
            else {
                return Ok(());
            };
            let Some(sequence) = states.monster_ai_sequence.checked_add(1) else {
                return Ok(());
            };
            (due, sequence)
        } else {
            (states.next_monster_ai_pass_us, states.monster_ai_sequence)
        };
        // SPAWN-CEILINGS-1 (Codex 4242381774): no Channel-wide actor gate. The census holds at
        // most the carrier's slots, and the work below is budgeted per pass instead, so a Channel
        // past the old `AI01-ACTIVE-ACTORS` 256 keeps thinking and swinging.
        // Codex 4243397472: only a swing pass (one per think interval) takes the census and
        // admits, forgets and wakes creatures. Between those passes, the carried movement
        // and bounded thinks need only the current player actors, including new arrivals.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_census");
        let swing_due = periodic_pass && now.get() >= states.monster_melee.next_swing_pass_us;
        // While the holder serves a foreground owner (a join, a logout) the profile checkout
        // below is refused, so the swing cannot finish and stays due. Take its census once per
        // think interval then, for admission and wake-up, not on every retry: the retries share
        // the serving task with the very join they wait for and used up its admission window.
        let swing_pass = swing_due
            && ((oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory(&states, room)
                && !runtime.activity_herald_is_alive())
                || self.root.background_holder_ready()
                || now.get() >= states.monster_melee.next_refused_census_us);
        if swing_pass {
            states.monster_melee.next_refused_census_us = due;
        }
        let mut census = if swing_pass {
            // Only the played areas and the creatures already thinking: a World of creatures
            // nobody sees costs this pass nothing.
            let Ok(players) = runtime.positioned_melee_player_census() else {
                return Ok(());
            };
            let areas =
                PlayerAreas::new(players.iter().map(|(_, position, _)| position.position()));
            let Ok(census) = runtime.positioned_melee_census_near(
                areas.centres(),
                PlayerAreas::CENTRE_REACH,
                states.monster_melee.creature_ai.thinking_actors(),
            ) else {
                return Ok(());
            };
            census
        } else {
            think_player_census(
                &runtime,
                states
                    .actors
                    .iter()
                    .map(|(actor, session, _)| (*actor, *session)),
            )
        };
        if swing_pass {
            // Dormant distant creatures need no executable profile. In particular,
            // native admission resolves a spawn origin by searching the spawn sources:
            // doing that for every World creature makes the first pass quadratic.
            let players = PlayerAreas::new(
                census
                    .iter()
                    .filter(|(_, _, session)| session.is_some())
                    .map(|(_, position, _)| position.position()),
            );
            let pending = census
                .iter()
                .filter(|(actor, position, session)| {
                    // Sight first: it rules out almost every creature of the World, and each
                    // table lookup computes the actor's digest.
                    session.is_none()
                        && players.any_seen_native(position.position())
                        && !states.encounter_phases.has_passive_actor(*actor)
                        && states.monster_melee.creature_ai.state(*actor).is_none()
                })
                .map(|(actor, ..)| *actor)
                .collect::<Vec<_>>();
            if !pending.is_empty() {
                let previous_pass = states.next_monster_ai_pass_us;
                let previous_sequence = states.monster_ai_sequence;
                drop(states);
                drop(runtime);
                // A crowded visible area must also return Pending. Release the
                // owner locks before yielding; revalidate each exact actor afterwards.
                for chunk in pending.chunks(32) {
                    tokio::task::yield_now().await;
                    let wait = wait_runtime(RuntimeUser::Monsters);
                    let runtime = wait.held(self.runtime.lock().await);
                    if runtime.owner_fence().is_err() {
                        return Ok(());
                    }
                    let mut states = self.states.spell_states.lock().await;
                    for &actor in chunk {
                        if states.monster_melee.creature_ai.state(actor).is_some() {
                            continue;
                        }
                        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
                            continue;
                        };
                        let creature = crate::content::ProjectV2DefinitionRef {
                            family: crate::content::ProjectV2Family::Creature,
                            key: snapshot.state.policy.definition_key.clone(),
                            revision: snapshot.state.policy.definition_revision.clone(),
                        };
                        let _ = states.monster_melee.creature_ai.admit_native_creature(
                            &runtime,
                            content,
                            actor,
                            &creature,
                            now.get(),
                        );
                    }
                }
                let wait = wait_runtime(RuntimeUser::Monsters);
                runtime = wait.held(self.runtime.lock().await);
                states = self.states.spell_states.lock().await;
                // Another caller may have completed the coalesced pass while this
                // one yielded. Never repeat its sequence or use a retired owner.
                if runtime.owner_fence().is_err()
                    || states.next_monster_ai_pass_us != previous_pass
                    || states.monster_ai_sequence != previous_sequence
                {
                    return Ok(());
                }
                census.retain_mut(|(actor, position, _)| {
                    let Ok(current) = runtime.read_actor_position(*actor) else {
                        return false;
                    };
                    *position = current;
                    true
                });
            }
        }
        // ATTACK-1b: lock order runtime, spell states, attack.
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_attack");
        let Ok(mut attack) = self.states.attack.try_lock() else {
            return Ok(());
        };
        let semantic_now =
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get());
        let targets = melee_targets(room, &runtime, &states, &attack, &census, now.get());
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_monsters");
        let monsters = census
            .iter()
            .filter(|(_, _, session)| session.is_none())
            .collect::<Vec<_>>();
        if swing_pass
            && monsters.is_empty()
            && !runtime.any_positioned_live_creature()
            && !states.primal_callbacks.has_native_work()
            && !states.soul_war_callbacks.has_native_work()
            && !states.native_callbacks.has_native_work()
            && !states.rotten_blood_callbacks.has_native_work()
            && !states.native_profile_pass.has_pending()
            && !states.spite_steps.creatures.is_pending()
            && !states.rotten_area.pending()
            && !runtime.has_pending_source_creature_deaths()
        {
            states.next_monster_ai_pass_us = due;
            states.monster_melee.next_swing_pass_us = due;
            return Ok(());
        }
        let digest = content
            .source_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let Ok(revisions) = crate::ability::RevisionSet::new(
            "ruleset:ai-v1",
            &format!("content:{digest}"),
            "world:ai-v1",
            "formula:source-melee-baseline",
            "simulation:v1",
        ) else {
            return Ok(());
        };
        // Use the same actor/session roster for the think and for both melee batches,
        // including players published since the previous swing.
        let player_roster = census
            .iter()
            .filter_map(|(actor, _, session)| session.map(|session| (*actor, session)))
            .collect::<Vec<_>>();
        if swing_pass {
            let ai = &mut states.monster_melee.creature_ai;
            // An idle creature that died or despawned has no due think to remove it.
            ai.sweep_dead(&runtime);
            // A monster already admitted keeps its clocks; a source setType rebinds only its
            // qualified profile. Admission of new visible monsters happens above.
            for actor in ai.thinking_actors() {
                let _ = ai.refresh_current_native_creature(&runtime, content, actor);
            }
        }
        let companion_turn = companion::CompanionTurn::new(
            self.bundle_map(),
            room,
            content,
            &self.states.chat,
            semantic_now,
        );
        companion_turn.death_followups(&mut runtime, attack.kills().take_death_followups());
        companion_turn.orders(&mut runtime, &mut states, &mut attack, &revisions);
        if states.monster_melee.creature_ai.is_empty()
            && !source_due
            && !states.primal_callbacks.has_native_work()
            && !states.soul_war_callbacks.has_native_work()
            && !states.native_callbacks.has_native_work()
            && !states.rotten_blood_callbacks.has_native_work()
            && !states.native_profile_pass.has_pending()
            && !states.spite_steps.creatures.is_pending()
            && !runtime.has_pending_source_creature_deaths()
        {
            // An empty or entirely passive area still parks until the next cadence. A swing that
            // is still due has not read this area yet, so it returns at its next refused census;
            // with no creature to think or swing, an earlier free holder wakes nothing here.
            states.next_monster_ai_pass_us = if swing_due && !swing_pass {
                due.min(states.monster_melee.next_refused_census_us)
            } else {
                due
            };
            if swing_pass {
                states.monster_melee.next_swing_pass_us = due;
            }
            return Ok(());
        }
        if swing_pass {
            // §2.1 item 1: players wake the idle creatures they see; a creature already thinking
            // is unaffected. One indexed pass for all players (Codex 4242808144): its work does
            // not grow with players times creatures.
            let players = targets
                .iter()
                .map(|(player, ..)| *player)
                .collect::<Vec<_>>();
            let _ = states.monster_melee.creature_ai.wake_standing(
                &runtime,
                &players,
                monsters
                    .iter()
                    .map(|(actor, position, _)| (*actor, position.position())),
                now.get(),
            );
        }
        // Crystal monster.cpp searchTarget reads current player health. The admitted content
        // describes the strategy; the held player-state owner supplies its live input.
        let candidates = think_candidates(&runtime, &states, now.get(), &targets);
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_profile_gate");
        let mut profile_busy = None;
        let (next_think, thought_actors, ran_profile) = if periodic_pass
            || source_due
            || states.primal_callbacks.has_native_due(now.get())
            || states.soul_war_callbacks.has_native_due(now.get())
            || states.native_callbacks.has_native_due(now.get())
            || states.rotten_blood_callbacks.has_native_due(now.get())
            || states.native_profile_pass.has_pending()
            || states.spite_steps.creatures.is_pending()
            || states.rotten_area.pending()
            || runtime.has_pending_source_creature_deaths()
        {
            // The first turn of this Channel, or one after creatures were just
            // admitted: read its facts first, then run this turn.
            if states.native_profile_pass.turn_facts().is_none()
                && let Some(request) =
                    self.monster_turn_facts_due(&runtime, &mut states, room, content)
            {
                drop((attack, states, runtime));
                self.load_monster_turn_facts(room, content, request).await;
                return Box::pin(self.drain_monster_melee_with_permit(permit, now)).await;
            }
            #[cfg(any(test, feature = "test-support"))]
            trace.set("ai_profile_call");
            match self
                .drive_monster_profiles(
                    &mut runtime,
                    &mut states,
                    &mut attack,
                    room,
                    content,
                    &permit,
                    &revisions,
                    &candidates,
                    now.get(),
                    &native_health_names,
                )
                .await
            {
                Ok(next) => next,
                Err(crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::MonsterPushCommitted) => {
                    // The same due movement can now read committed Ground.
                    states.next_monster_ai_pass_us = now.get();
                    return Ok(());
                }
                Err(crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::MonsterPushPlanned(plan)) => {
                    // The retained step runs again over the Ground this write leaves.
                    let facts = states.native_profile_pass.turn_facts();
                    let binding = runtime.binding();
                    drop((attack, states, runtime));
                    let settled = match facts {
                        Some(facts) => {
                            self.write_planned_monster_push(
                                &permit,
                                room,
                                content,
                                (binding.runtime_scope(), binding.scope_generation().get()),
                                &plan,
                                &facts,
                            )
                            .await
                        }
                        None => false,
                    };
                    self.states
                        .spell_states
                        .lock()
                        .await
                        .next_monster_ai_pass_us = if settled {
                        now.get()
                    } else {
                        // The holder serves another owner: ask again next window.
                        now.get()
                            .saturating_add(crate::ai_think::CREATUREAI0_THINK_WINDOW_MICROS)
                    };
                    return Ok(());
                }
                Err(crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::GhuloshBeam(returning)) => {
                    let lane_fence = permit.read_fence();
                    #[cfg(any(test, feature = "test-support"))]
                    let pause = states
                        .native_profile_pass
                        .ghulosh_profile_return_pause
                        .take();
                    drop((attack, states, runtime, permit));
                    // A turn from memory has no pass to return; the owners are free here all the same.
                    #[cfg(any(test, feature = "test-support"))]
                    if let Some((entered, resume)) = pause {
                        entered.notify_one();
                        resume.notified().await;
                    }
                    if let Some(returning) = returning
                        && returning.finish().await.is_err()
                    {
                        return Ok(());
                    }
                    let _ = self
                        .drain_detached_ghulosh_beam(&lane_fence, room, content, now.get())
                        .await;
                    return Ok(());
                }
                Err(crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::Unavailable) => {
                    let source_action = states.source_death_action.is_some();
                    drop((attack, states, runtime));
                    if source_action {
                        self.host.finish_prepared_source_death_action(&permit).await?;
                    }
                    return Ok(());
                }
                Err(crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::FreshCheckoutBusy(busy))
                    if periodic_pass
                        && !source_due
                        && room.pinned_activity_source_room().is_none()
                        && matches!(
                            runtime.binding().runtime_scope(),
                            crate::foundation::RuntimeScopeRefV1::Channel { .. }
                        ) =>
                {
                    profile_busy = Some(busy);
                    let actors =
                        Box::pin(states.monster_melee.creature_ai.run_due_melee_only_thinks(
                            &mut runtime,
                            now.get(),
                            &crate::gameplay_transport::monster_profile_cycle::native_think_root(content),
                            &revisions,
                            &candidates,
                            |key| !AI.callbacks.contains(&key),
                        ))
                        .await;
                    (
                        None,
                        actors.into_iter().map(|(actor, _)| actor).collect(),
                        false,
                    )
                }
                Err(
                    crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::Retry(busy)
                    | crate::gameplay_transport::monster_profile_cycle::ProfileTurnStop::FreshCheckoutBusy(busy),
                ) => {
                    return Err(KillDrainError::Busy(busy));
                }
            }
        } else {
            (None, Vec::new(), true)
        };
        // A split source callback retains this pass's reservation, but its
        // periodic admission is already consumed. Advance the cadence before
        // continuing it so completion cannot start endless empty fresh passes.
        if periodic_pass && !ran_profile && profile_busy.is_none() {
            states.next_monster_ai_pass_us = due;
            states.monster_ai_sequence = sequence;
            if swing_pass {
                states.monster_melee.next_swing_pass_us = due;
            }
        }
        if !ran_profile && states.soul_war_callbacks.take_megalomania_flood_wake() {
            drop((attack, states, runtime));
            Box::pin(self.drain_monster_melee_with_permit(permit, now)).await?;
            return Ok(());
        }
        if states
            .primal_callbacks
            .normal_pending()
            .is_some_and(|pending| !pending.source_ready())
        {
            drop(attack);
            drop(states);
            drop(runtime);
            self.host.finish_primal_normal_source(&permit).await?;
            {
                // A Primal-only continuation transitions once from source-pending
                // to known source. Resume the SAME reservation/time under SAME lane.
                Box::pin(self.drain_monster_melee_with_permit(permit, now)).await?;
            }
            return Ok(());
        }
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_rotten");
        if states.rotten_area.pending()
            && self
                .source_profile_pass_can_resume(&runtime, &states, content, now.get())
                .unwrap_or(false)
        {
            drop(attack);
            drop(states);
            drop(runtime);
            self.finish_rotten_area(&permit).await?;
            return Ok(());
        }
        if profile_busy.is_none() && (!ran_profile || (retained_work && thought_actors.is_empty()))
        {
            if ran_profile {
                states.next_monster_ai_pass_us = next_monster_ai_pass_us(
                    now.get(),
                    states.monster_melee.next_swing_pass_us,
                    next_think
                        .into_iter()
                        .chain(states.monster_melee.creature_ai.earliest_due())
                        .min(),
                );
            }
            let source_action = states.source_death_action_ready;
            drop(attack);
            drop(states);
            drop(runtime);
            if source_action {
                self.host
                    .finish_prepared_source_death_action(&permit)
                    .await?;
            }
            return Ok(());
        }
        if profile_busy.is_none()
            && let Some(map) = self.bundle_map()
        {
            self.host.apply_monster_trap_steps(
                &mut runtime,
                &mut states,
                &mut attack,
                map,
                now.get(),
            );
        }
        let swing_pass = swing_pass && profile_busy.is_none();
        if periodic_pass && profile_busy.is_none() {
            states.next_monster_ai_pass_us = due;
            states.monster_ai_sequence = sequence;
        }
        // CREATUREAI0-RL-05 (Codex 4243189401): thinks left due past this window's budget, or
        // due before the next interval pass, run in a pass of their own as soon as the budget
        // allows, not one think interval later. Native selected melee follows those actual
        // thinks; the compatibility swing pass keeps its original interval deadline.
        if swing_pass {
            states.monster_melee.next_swing_pass_us = due;
        }
        let next_pass =
            if profile_busy.is_none() && (periodic_pass || (retained_work && ran_profile)) {
                next_monster_ai_pass_us(
                    now.get(),
                    states.monster_melee.next_swing_pass_us,
                    next_think,
                )
            } else {
                states.next_monster_ai_pass_us
            };
        // One pass takes a bounded set of thinks. While it made progress from memory and the
        // window still has room, the rest follows at once and does not wait for a window each.
        let backlog = profile_busy.is_none()
            && !thought_actors.is_empty()
            && states.native_profile_pass.plans.is_live()
            && oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory(&states, room)
            && backlog_runs_on(
                now.get(),
                states.monster_melee.creature_ai.earliest_due(),
                states.monster_melee.creature_ai.window_has_room(now.get()),
            );
        let next_pass = if backlog { now.get() } else { next_pass };
        // A master that walks off or picks a target is noticed between two swing passes.
        let next_pass = if states.monster_melee.creature_ai.has_companions() {
            next_pass.min(now.get().saturating_add(companion::ORDER_PERIOD_US))
        } else {
            next_pass
        };
        let mut melee_owner = std::mem::take(&mut states.monster_melee);
        let mut trained = Vec::<(ExactActorRef, GameSessionId)>::new();
        // The accepted Drome role clock is independent of melee chance/cooldown.
        // Reuse this admitted native think's exact current target; no second AI selects one.
        for actor in &thought_actors {
            let Some(target) = melee_owner
                .creature_ai
                .state(*actor)
                .and_then(|state| state.target())
            else {
                continue;
            };
            let Some((_, _, session, _, _)) = targets.iter().find(|(player, ..)| *player == target)
            else {
                continue;
            };
            let _ = states.apply_drome_murmillion_paralyze(
                &mut runtime,
                target,
                *session,
                *actor,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            );
        }
        // §2.1: only a monster whose think holds a target swings, in census order from the
        // cursor and at most `CREATUREAI0-RL-05` per pass. A creature that stepped swings from,
        // and is perceived at, its new cell.
        let targeting = if swing_pass {
            melee_owner
                .creature_ai
                .thinking_actors()
                .into_iter()
                .filter(|actor| {
                    melee_owner
                        .creature_ai
                        .state(*actor)
                        .and_then(|state| state.target())
                        .is_some()
                })
                .map(slot_key)
                .collect::<std::collections::HashSet<_>>()
        } else {
            Default::default()
        };
        let swinging = monsters
            .iter()
            .filter(|(actor, ..)| targeting.contains(&slot_key(*actor)))
            .map(|(actor, position, _)| {
                (
                    *actor,
                    runtime.read_actor_position(*actor).unwrap_or(*position),
                )
            })
            .collect::<Vec<_>>();
        // Native selections belong to the actual full thinks, including a budget-draining
        // pass between legacy swing deadlines. Consume N before preparing movement N+1:
        // an earlier selected source entry must not disappear when another grants extra.
        let mut ordinary = thought_actors
            .iter()
            .copied()
            .filter_map(|actor| {
                let state = melee_owner.creature_ai.state(actor)?;
                let selected = (0..state.profile().behavior().attacks.len()).any(|index| {
                    melee_owner
                        .creature_ai
                        .native_melee_selection(actor, index)
                        .is_some_and(|selection| selection.target.is_some())
                });
                if !selected {
                    return None;
                }
                runtime
                    .read_actor_position(actor)
                    .ok()
                    .map(|position| (actor, position))
            })
            .collect::<Vec<_>>();
        let mut ordinary_ids = ordinary
            .iter()
            .map(|(actor, _)| slot_key(*actor))
            .collect::<std::collections::HashSet<_>>();
        let (cursor, count) = swing_window(swinging.len(), states.monster_ai_cursor);
        let count = count
            .min(crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW.saturating_sub(ordinary.len()));
        for offset in 0..count {
            let pair = swinging[(cursor + offset) % swinging.len()];
            if ordinary_ids.insert(slot_key(pair.0)) {
                ordinary.push(pair);
            }
        }
        let catalogue = states.native_profile_pass.catalogue(content);
        for movement_retry in [false, true] {
            if movement_retry && runtime.has_pending_source_creature_deaths() {
                continue;
            }
            // Re-read current player positions and vitals after profile movement and after
            // the first melee batch. No all-actor census is needed for a movement-only pass.
            let player_census = think_player_census(&runtime, player_roster.iter().copied());
            let targets =
                melee_targets(room, &runtime, &states, &attack, &player_census, now.get());
            let batch = if movement_retry {
                let candidates = think_candidates(&runtime, &states, now.get(), &targets);
                melee_owner
                    .creature_ai
                    .prepare_movement_melee_retries(&runtime, &candidates, now.get())
                    .into_iter()
                    .filter_map(|actor| {
                        runtime
                            .read_actor_position(actor)
                            .ok()
                            .map(|position| (actor, position))
                    })
                    .collect::<Vec<_>>()
            } else {
                std::mem::take(&mut ordinary)
            };
            // A pass without a swing asks for no area.
            let areas = PlayerAreas::new(
                targets
                    .iter()
                    .filter(|_| !batch.is_empty())
                    .map(|(_, position, ..)| *position),
            );
            for (actor, position) in &batch {
                crate::gameplay_transport::monster_profile_cycle::publish_native_facing(
                    &mut runtime,
                    &melee_owner.creature_ai,
                    *actor,
                );
                let Some(entries) = qualified_melee(&runtime, content, &catalogue, *actor) else {
                    continue;
                };
                for monster in entries {
                    if monster.source.is_none() && (movement_retry || !swing_pass) {
                        continue;
                    }
                    let native_selection = if monster.source.is_some() {
                        let Some(selected) = melee_owner.creature_ai.native_melee_selection(
                            *actor,
                            usize::from(monster.definition.entry_index),
                        ) else {
                            continue;
                        };
                        if selected.target.is_none() {
                            continue;
                        }
                        Some(selected)
                    } else {
                        None
                    };
                    let sequence =
                        native_selection.map_or(sequence, |selected| selected.occurrence.sequence);
                    let p = position.position();
                    let Ok(tile) = room.movement_cells().spell_tiles().lookup(
                        room.movement_cells().scope(),
                        LogicalCell {
                            x: p.x,
                            y: p.y,
                            z: i32::from(p.floor),
                        },
                    ) else {
                        continue;
                    };
                    if tile.flags().protection_zone {
                        continue;
                    }
                    // Perception's limit applies to this monster's eligible local
                    // candidates, not every player elsewhere in the Channel. Protected
                    // players cannot occupy the nearest-candidate slot. The areas leave out
                    // only players whose view cannot reach this monster.
                    let indices = local_target_indices(
                        p,
                        monster.behavior.targeting.sense_invisible,
                        areas.near(p).iter().filter_map(|index| {
                            let (target, p, session, invisible, protected) = targets.get(*index)?;
                            let neutral =
                                crate::ai_think::targeting::recifar_cult_member(&monster.race_key)
                                    && states.get(&runtime, *target, *session).is_some_and(
                                        |state| recifar_disguise(state, *p, now.get()),
                                    );
                            Some((
                                *index,
                                (
                                    *p,
                                    *invisible,
                                    *protected
                                        || neutral
                                        || !runtime.tibiadrome_combat_compatible(*actor, *target),
                                ),
                            ))
                        }),
                    );
                    attack.kills().boss_targets(
                        &runtime,
                        *actor,
                        indices
                            .iter()
                            .map(|index| (targets[*index].0, targets[*index].2)),
                    );
                    // CREATURE-AI-1 §2.1: the swing goes only at the target the think decided.
                    let perceived = think_target_only(
                        melee_owner
                            .creature_ai
                            .state(*actor)
                            .and_then(|state| state.target()),
                        indices.iter().map(|index| {
                            (
                                targets[*index].0,
                                PerceivedPlayer {
                                    id: PerceivedPlayerId::new(*index as u64 + 1),
                                    position: targets[*index].1,
                                    legal_attack_target: true,
                                },
                            )
                        }),
                    );
                    let mut root = content.source_digest();
                    let placement = actor.placement_identity();
                    for (byte, actor_byte) in root.iter_mut().zip(placement) {
                        *byte ^= actor_byte;
                    }
                    let mut occurrence = placement;
                    for (byte, seq_byte) in occurrence.iter_mut().zip(sequence.to_be_bytes()) {
                        *byte ^= seq_byte;
                    }
                    if native_selection.is_some() {
                        let digest = Sha256::new()
                            .chain_update(b"oteryn:native-melee-entry:v1")
                            .chain_update(placement)
                            .chain_update(sequence.to_be_bytes())
                            .chain_update(monster.definition.entry_index.to_be_bytes())
                            .finalize();
                        occurrence.copy_from_slice(&digest[..16]);
                    }
                    // Numeric provenance markers hash actual opaque identities/revisions;
                    // they are local deterministic snapshot keys, never canonical IDs or grants.
                    let marker = |bytes: &[u8]| {
                        let mut value = [0; 8];
                        value.copy_from_slice(&bytes[..8]);
                        u64::from_be_bytes(value)
                    };
                    let input = CreatureThinkInput {
                        provenance: AiProvenance::new(AiProvenanceInput {
                            scope_id: match runtime.binding().runtime_scope() {
                                crate::foundation::RuntimeScopeRefV1::Channel {
                                    channel_id,
                                    ..
                                } => marker(channel_id.as_bytes()),
                                crate::foundation::RuntimeScopeRefV1::Instance {
                                    instance_id,
                                    ..
                                } => marker(&instance_id),
                            },
                            scope_generation: runtime.binding().scope_generation().get(),
                            actor_generation: marker(&placement),
                            behavior_revision: marker(&content.source_digest()),
                            content_revision: marker(&content.source_digest()),
                            navigation_revision: marker(&room.map_revision_digest()),
                            ruleset_revision: 1,
                            determinism_profile_revision: 1,
                        }),
                        decision_root: GameplayDecisionRoot::from_bytes(root),
                        occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                        path_work_id: sequence,
                        position: p,
                        home: p,
                        attack: AttackReadiness {
                            off_cooldown: false,
                            chance_percent: 0,
                        },
                    };
                    let decision_root = GameplayDecisionRoot::from_bytes(root);
                    let decision_occurrence = DecisionOccurrenceId::from_bytes(occurrence);
                    let conditions = if monster.conditions.is_empty() {
                        None
                    } else {
                        let Ok(stamp) = runtime.issue_owner_work() else {
                            continue;
                        };
                        Some(PlayerBiteConditions {
                            definitions: monster.conditions,
                            occurrence_text: {
                                let mut text = format!(
                                    "ai-bite:{}:{}",
                                    placement
                                        .iter()
                                        .map(|byte| format!("{byte:02x}"))
                                        .collect::<String>(),
                                    sequence
                                );
                                if native_selection.is_some() {
                                    text.push_str(&format!(":{}", monster.definition.entry_index));
                                }
                                text
                            },
                            stamp,
                        })
                    };
                    let race_key = &monster.race_key;
                    // ATTACK-1b: the player this think resolved, for the incoming hooks below.
                    let attacked = std::cell::Cell::new(None);
                    let dispatch = melee_owner.think_with_native_source(
                        &mut runtime,
                        &mut self.host.player_bite_vitals(PlayerBite {
                            source: *actor,
                            root: decision_root,
                            occurrence: decision_occurrence,
                            sequence,
                            race: race_key,
                            conditions,
                            states: &mut states,
                            attack: &mut attack,
                            formula: content.training_formula(),
                            trained: &mut trained,
                        }),
                        *actor,
                        sequence,
                        monster.definition,
                        input,
                        &perceived,
                        |id| {
                            let index = usize::try_from(id.get().checked_sub(1)?).ok()?;
                            let (actor, _, session, _, protected) = *targets.get(index)?;
                            if protected {
                                return None;
                            }
                            attacked.set(Some((actor, session)));
                            // The held runtime owner and exact current protection
                            // read above remain live through the synchronous bite commit.
                            Some((
                                actor,
                                session,
                                ReentryProtection {
                                    protected_until: None,
                                },
                            ))
                        },
                        revisions.clone(),
                        SemanticTimeMicros::from_micros(now.get()),
                        monster.source.as_ref(),
                    );
                    // ATTACK-0 §4: a creature attack on a player runs the incoming Charm hooks, and a
                    // landed attack starts the player's in-fight deadline. A replayed think returns its
                    // recorded dispatch without resolving a target again, so nothing runs twice.
                    // A prior bite may have killed the target in this batch. Refusals
                    // finish without writing to stderr while the owner locks are held.
                    let (Some((player, session)), Ok(dispatch)) = (attacked.get(), dispatch) else {
                        continue;
                    };
                    let received_damage = match dispatch {
                        Dispatch::Bite(Ok(applied)) => {
                            if applied.armor_blocked {
                                self.publish_melee_armor_block(
                                    &mut runtime,
                                    *actor,
                                    player,
                                    session,
                                );
                            }
                            if let Some(map) = self.bundle_map()
                                && let Ok(stamp) = runtime.issue_owner_work()
                                && let Some(cue) =
                                    crate::map::facts::CreatureVisualCue::melee_damage(
                                        &runtime,
                                        stamp,
                                        *actor,
                                        player,
                                        crate::map::facts::CreatureMeleeDamage {
                                            requested: applied.requested,
                                            block_reduction: applied.block_reduction,
                                            armor_reduction: applied.armor_reduction,
                                            applied: applied.damage.applied,
                                            vitals_revision: applied.vitals_revision,
                                        },
                                    )
                            {
                                map.facts.emit_creature_visual(&runtime, cue);
                            }
                            if applied.damage.applied > 0 {
                                attack.kills().boss_damage_received(
                                    &runtime,
                                    *actor,
                                    player,
                                    session,
                                    u64::from(applied.damage.applied),
                                    applied.vitals_revision,
                                );
                            }
                            applied.damage.applied > 0
                        }
                        Dispatch::ZeroDamage => false,
                        Dispatch::Bite(Err(_)) | Dispatch::Decision(_) => continue,
                    };
                    self.host.modifiers_melee(&mut runtime, *actor);
                    states.prey_activity(&runtime, player, session, oteryn_gameplay_dispatch_core::gameplay_transport::prey::PreyActivity {
                        creature: race_key,
                        kind: if received_damage {
                            oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage
                        } else {
                            oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::Attacked
                        },
                        now: now.get(),
                    });
                    attack.record_player_hit_taken(
                        &runtime,
                        &mut states,
                        player,
                        session,
                        semantic_now,
                    );
                }
            }
        }
        // Start Scissorion's concealment after this turn's attacks. A melee
        // selected on the same turn must leave time for the next attack to reveal it.
        for actor in &thought_actors {
            if let Some(target) = melee_owner
                .creature_ai
                .state(*actor)
                .and_then(|state| state.target())
            {
                let _ = runtime.begin_due_drome_invisibility(*actor, target, now.get());
            }
        }
        states.monster_melee = melee_owner;
        companion_turn.wild_attacks(&mut runtime, &mut states, &mut attack, &thought_actors);
        companion_turn.welter_brood(&mut runtime, &mut states.welter_brood, &thought_actors);
        // Source executeConditions follows this actor's complete onAttacking phase,
        // including the native melee selection committed above. Timer-only owner
        // turns cannot expire a marker belonging to an actor that did not think.
        let callbacks = states.native_callbacks.clone();
        if profile_busy.is_none()
            && callbacks
                .expire_native_conditions(&mut runtime, room, content, &thought_actors, now.get())
                .await
                .is_err()
        {
            return Ok(());
        }
        states.next_monster_ai_pass_us = next_pass;
        if backlog {
            states.owner_wake.notify_one();
        }
        if !swinging.is_empty() {
            states.monster_ai_cursor = (cursor + count) % swinging.len();
        }
        let activity = attack.shared_experience_cells();
        attack
            .kills()
            .bind_kill_notices(&self.states.server_messages);
        for (target, lethal, at) in std::mem::take(&mut states.equipment_reflection_kills) {
            self.record_creature_kill(
                &mut runtime,
                oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink {
                    prey: Some(&states),
                    queue: attack.kills(),
                    rewards: self.host.reward_table(),
                    activity: &activity,
                    charms: Some(self.imported_charms),
                },
                target,
                lethal,
                at / 1_000,
                Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(at)),
            );
        }
        drop(attack);
        drop(states);
        drop(runtime);
        self.write_source_casts(&permit).await;
        drop(permit);
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_save");
        self.host.save_trained_levels(trained).await;
        #[cfg(any(test, feature = "test-support"))]
        trace.set("ai_complete");
        profile_busy.map_or(Ok(()), |busy| Err(KillDrainError::Busy(busy)))
    }
}
