//! CREATURE-AI-1 §2.1: the Channel owner's side of the creature think. The think
//! (`CreatureAiState`) decides; these admit, wake and budget thinks, returning goals and Ability
//! proposals to the caller. Independent step deadlines commit only through Movement; the caller
//! which issues them through Ability. A refused step or proposal changes only the next think.
//!
//! The table is held beside `ChannelRuntimeV1` by its owner rather than inside `foundation`:
//! standalone test crates path-include `foundation/mod.rs` without `ai_think`/`content`.

use std::collections::{BTreeMap, BTreeSet};

use super::behaviour_profile::{CreatureBehaviourProfile, ProfileRefusal};
use super::targeting::{self, TargetCandidate};
use super::{
    CREATUREAI0_THINK_WINDOW_MICROS, CREATUREAI0_THINKS_PER_WINDOW, CREATUREAI1_WAKE_CANDIDATES,
    CreatureAiState, CreatureAiTable, CreatureThinkFacts, ThinkReport,
};
use crate::ability::RevisionSet;
use crate::content::{
    ProjectV2AbilityAuthoring, ProjectV2BehaviorAuthoring, ProjectV2DefinitionRef,
};
use crate::movement::interest::tibia_floor;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use {
    crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition},
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

/// Rows of the think table one call of `sweep_dead` reads.
const DEAD_SWEEP_ROWS: usize = 512;

impl CreatureAiTable {
    /// Admits live creature `actor` of `runtime` to thinking with its projected behaviour
    /// profile; its first think is due at `now_us`. A missing or invalid profile is refused and
    /// admits nothing.
    pub fn admit_creature(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        behavior: Option<&ProjectV2BehaviorAuthoring>,
        abilities: &BTreeMap<ProjectV2DefinitionRef, ProjectV2AbilityAuthoring>,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let profile = CreatureBehaviourProfile::project(behavior, abilities).map_err(
            |refusal| match refusal {
                ProfileRefusal::Missing => CarrierError::ProfileMissing,
                ProfileRefusal::Invalid => CarrierError::ProfileInvalid,
            },
        )?;
        if !runtime.contains_live_creature(actor) {
            return Err(CarrierError::NotCreature);
        }
        let anchor = runtime.read_actor_position(actor)?.position();
        let mut state = CreatureAiState::new(actor, profile, anchor);
        state.spawn = runtime.creature_spawn_cell(actor);
        self.admit(state, now_us);
        Ok(())
    }

    /// Forgets every creature that is no longer live (SPAWN-CEILINGS-1). A thinking creature
    /// leaves at its next think, but one that died or despawned while idle has no due think, so
    /// without this its entry would outlive its slot. The table then holds at most one entry per
    /// live creature, so at most `CREATUREAI0-RL-04`.
    pub fn forget_dead(&mut self, runtime: &ChannelRuntimeV1) {
        self.entries
            .retain(|entry| runtime.contains_live_creature(entry.state.actor()));
    }

    /// [`Self::forget_dead`] in bounded parts: the next rows of the table, the whole of a small
    /// one. An owner that calls it every turn drops a creature that died idle some turns later;
    /// nothing asks about it in between, and a thinking or moving one leaves at its own turn.
    pub fn sweep_dead(&mut self, runtime: &ChannelRuntimeV1) {
        self.entries.sweep(DEAD_SWEEP_ROWS, |entry| {
            runtime.contains_live_creature(entry.state.actor())
        });
    }

    /// The creatures with a pending think, in no order: the ones a pass has to care about. An
    /// idle creature holds no target and neither steps nor swings, and its profile is refreshed
    /// when a player wakes it.
    pub fn thinking_actors(&self) -> Vec<ExactActorRef> {
        self.entries
            .thinking()
            .map(|entry| entry.state.actor())
            .collect()
    }

    /// The earliest pending think, `None` while every creature is idle (SPAWN-CEILINGS-1, Codex
    /// 4243189401). A think left due past the window's `CREATUREAI0-RL-05` budget keeps its due
    /// time, so after a pass this is at most that pass's time while a backlog remains.
    pub fn earliest_due(&self) -> Option<u64> {
        self.entries.first_think()
    }

    /// §2.1 item 1: `player` moved or was admitted; wakes the idle creatures it sees.
    pub fn wake_for_player(
        &mut self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        now_us: u64,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        let at = runtime.read_actor_position(player)?.position();
        Ok(self
            .wake_indexed(&[at], |creature| live_position(runtime, creature), now_us)
            .0)
    }

    /// §2.1 item 1 for every player of one pass, in `players` order: the result equals one
    /// `wake` per player in turn (a creature woken for an earlier player is no longer idle), and
    /// a player whose position cannot be read wakes nothing (SPAWN-CEILINGS-1, Codex 4242808144).
    pub fn wake_for_players(
        &mut self,
        runtime: &ChannelRuntimeV1,
        players: &[ExactActorRef],
        now_us: u64,
    ) -> Vec<ExactActorRef> {
        let viewers = players
            .iter()
            .filter_map(|player| runtime.read_actor_position(*player).ok())
            .map(|snapshot| snapshot.position())
            .collect::<Vec<_>>();
        self.wake_indexed(
            &viewers,
            |creature| live_position(runtime, creature),
            now_us,
        )
        .0
    }

    /// [`Self::wake_for_players`] for an owner that already read which creatures stand near its
    /// players: only the idle ones among `standing` are asked. The caller names at least every
    /// creature within reach of a player's view, at its current position.
    pub fn wake_standing(
        &mut self,
        runtime: &ChannelRuntimeV1,
        players: &[ExactActorRef],
        standing: impl IntoIterator<Item = (ExactActorRef, MovementLocalPosition)>,
        now_us: u64,
    ) -> Vec<ExactActorRef> {
        let viewers = players
            .iter()
            .filter_map(|player| runtime.read_actor_position(*player).ok())
            .map(|snapshot| snapshot.position())
            .collect::<Vec<_>>();
        let idle = standing
            .into_iter()
            .filter(|(actor, _)| runtime.contains_live_creature(*actor))
            .filter_map(|(actor, at)| {
                let key = self.key(actor)?;
                let entry = self.entries.get(&key)?;
                (entry.state.actor() == actor && entry.is_idle())
                    .then_some((at.floor, at.x, at.y, key))
            })
            .collect();
        self.wake_idle(&viewers, idle, now_us).0
    }

    /// The wake of `viewers` in turn, bounded independently of the product of players and
    /// creatures: one walk of the table with one `position_of` per idle creature builds an index
    /// by (floor, x, y); each viewer then examines only the index rows of its view box, at most
    /// the 16 VIS-1 floors of `2 * WAKE_VIEW_REACH + 1` rows. Returns the woken and the number
    /// of index entries the viewers examined.
    pub fn wake_indexed(
        &mut self,
        viewers: &[MovementLocalPosition],
        position_of: impl Fn(ExactActorRef) -> Option<MovementLocalPosition>,
        now_us: u64,
    ) -> (Vec<ExactActorRef>, usize) {
        if viewers.is_empty() {
            return (Vec::new(), 0);
        }
        let idle = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.is_idle())
            .filter_map(|(identity, entry)| {
                let position = position_of(entry.state.actor())?;
                Some((position.floor, position.x, position.y, *identity))
            })
            .collect();
        self.wake_idle(viewers, idle, now_us)
    }

    fn wake_idle(
        &mut self,
        viewers: &[MovementLocalPosition],
        idle: BTreeSet<(i16, i32, i32, [u8; 16])>,
        now_us: u64,
    ) -> (Vec<ExactActorRef>, usize) {
        let floors = idle.iter().map(|key| key.0).collect::<BTreeSet<_>>();
        let mut woken = Vec::new();
        let mut taken = BTreeSet::new();
        let mut examined = 0_usize;
        for viewer in viewers {
            let mut seen = Vec::new();
            for &floor in &floors {
                let Some((columns, rows)) = wake_view_box(*viewer, floor) else {
                    continue;
                };
                for x in columns {
                    let low = (floor, x, *rows.start(), [u8::MIN; 16]);
                    let high = (floor, x, *rows.end(), [u8::MAX; 16]);
                    for &(_, x, y, identity) in idle.range(low..=high) {
                        examined += 1;
                        let position = MovementLocalPosition { x, y, floor };
                        if !taken.contains(&identity)
                            && self.entries.get(&identity).is_some_and(|entry| {
                                targeting::perceives(
                                    entry.state.profile.is_native(),
                                    position,
                                    *viewer,
                                )
                            })
                        {
                            seen.push((targeting::plane_distance(*viewer, position), identity));
                        }
                    }
                }
            }
            seen.sort_unstable();
            seen.truncate(CREATUREAI1_WAKE_CANDIDATES);
            for (_, identity) in seen {
                if let Some(entry) = self.entries.get_mut(&identity) {
                    entry.due_us = Some(now_us);
                    taken.insert(identity);
                    woken.push(entry.state.actor());
                }
            }
        }
        (woken, examined)
    }

    /// The thinks to start at `now_us` under `CREATUREAI0-RL-05`, in (due, placement) order,
    /// each counted against the window, and the earliest due think left in the table
    /// (SPAWN-CEILINGS-1, Codex 4243397472). The same selection as `take_due`. The pending
    /// thinks are held in that order, so the cost is the thinks taken and refused, not the
    /// creatures of the table or their backlog.
    pub fn take_due_bounded(&mut self, now_us: u64) -> (Vec<ExactActorRef>, Option<u64>) {
        self.take_due_bounded_where(now_us, CREATUREAI0_THINKS_PER_WINDOW, |_, _| true)
    }

    /// Whether a think may still start in the window of `now_us` (`CREATUREAI0-RL-05`).
    pub fn window_has_room(&self, now_us: u64) -> bool {
        self.window != Some(now_us / CREATUREAI0_THINK_WINDOW_MICROS)
            || self.window_started < CREATUREAI0_THINKS_PER_WINDOW
    }

    pub(super) fn take_due_bounded_where(
        &mut self,
        now_us: u64,
        limit: usize,
        accepts: impl Fn(ExactActorRef, &CreatureAiState) -> bool,
    ) -> (Vec<ExactActorRef>, Option<u64>) {
        let window = now_us / CREATUREAI0_THINK_WINDOW_MICROS;
        if self.window != Some(window) {
            self.window = Some(window);
            self.window_started = 0;
        }
        let budget = limit.min(CREATUREAI0_THINKS_PER_WINDOW.saturating_sub(self.window_started));
        // The pending thinks lie in (due, placement) order: this reads the ones it takes, the
        // refused ones before them and the first one left.
        let mut taken = Vec::new();
        let mut rest: Option<u64> = None;
        self.entries.thinks();
        for (due, identity) in self.entries.settled_thinks() {
            if *due <= now_us
                && taken.len() < budget
                && let Some(entry) = self.entries.get(identity)
                && accepts(entry.state.actor(), &entry.state)
            {
                taken.push(entry.state.actor());
                continue;
            }
            rest.get_or_insert(*due);
            if *due > now_us || taken.len() >= budget {
                break;
            }
        }
        self.window_started += taken.len();
        let actors = taken;
        (actors, rest)
    }

    /// Runs the thinks due at `now_us` within `CREATUREAI0-RL-05`. `players` are the Channel's
    /// player candidates with the owner's eligibility facts. A dead or despawned creature
    /// leaves the table. Position commits belong to the step lane.
    pub fn run_due_thinks(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        self.run_due_thinks_until_next(runtime, now_us, root, revisions, players)
            .0
    }

    /// [`Self::run_due_thinks`], also returning the earliest pending think after the pass
    /// (`earliest_due` without its walk of the table, SPAWN-CEILINGS-1, Codex 4243397472): the
    /// earliest think the selection left, or a taken creature's next think.
    pub fn run_due_thinks_until_next(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
    ) -> (Vec<(ExactActorRef, ThinkReport)>, Option<u64>) {
        let (taken, mut next) = self.take_due_bounded(now_us);
        let reports = self.run_taken_thinks(runtime, &taken, now_us, root, revisions, players);
        for actor in taken {
            if let Some(due) = self.due(actor) {
                next = Some(next.map_or(due, |next| next.min(due)));
            }
        }
        (reports, next)
    }

    /// Tells the summon `actor`, before it thinks, what its master attacks now.
    pub(super) fn follow_master_target(
        &mut self,
        actor: ExactActorRef,
        master_of: impl Fn(ExactActorRef) -> Option<ExactActorRef>,
    ) {
        if self.state(actor).is_none_or(|state| !state.is_summon) {
            return;
        }
        let ordered = master_of(actor)
            .and_then(|master| self.state(master))
            .and_then(CreatureAiState::target);
        if let Some(entry) = self.entry_mut(actor) {
            entry.state.master_target = ordered;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_taken_thinks(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        taken: &[ExactActorRef],
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
    ) -> Vec<(ExactActorRef, ThinkReport)> {
        let mut reports = Vec::new();
        for &actor in taken {
            let Some(health) = runtime.live_creature_health(actor) else {
                self.remove(actor);
                continue;
            };
            let Ok(snapshot) = runtime.read_actor_position(actor) else {
                self.remove(actor);
                continue;
            };
            let has_active_condition = runtime
                .actor_conditions(actor, None)
                .is_ok_and(|store| !store.instances().is_empty());
            let facts = CreatureThinkFacts {
                position: snapshot.position(),
                health,
                has_active_condition,
                players,
                now_us,
                root,
                revisions,
            };
            self.follow_master_target(actor, |actor| runtime.native_summon_master(actor));
            let report = self.think(actor, &facts);
            let Some(Ok(report)) = report else {
                continue;
            };
            if report.idle && !report.over_budget {
                runtime.clear_source_player_damage(actor);
            }
            reports.push((actor, report));
        }
        reports
    }
}

/// Superset for the native eleven-tile and legacy reference viewports. The
/// profile-specific predicate still decides each indexed actor independently.
const WAKE_VIEW_REACH: i64 = 11;

/// The cells of `floor` a player at `viewer` may see, as (columns, rows); `None` when it sees no
/// cell of `floor`. A superset of `targeting::sees`, which still decides each cell: a native floor
/// sees as the Tibia floor of its negation, and a player off the VIS-1 floors sees nothing.
fn wake_view_box(
    viewer: MovementLocalPosition,
    floor: i16,
) -> Option<(std::ops::RangeInclusive<i32>, std::ops::RangeInclusive<i32>)> {
    let shift = i64::from(tibia_floor(viewer.floor)?) - i64::from(tibia_floor(floor)?);
    let span = |centre: i32| {
        let centre = i64::from(centre) + shift;
        to_i32(centre - WAKE_VIEW_REACH)..=to_i32(centre + WAKE_VIEW_REACH)
    };
    Some((span(viewer.x), span(viewer.y)))
}

fn to_i32(value: i64) -> i32 {
    i32::try_from(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or_default()
}

/// The owner's read of a creature's position: `None` unless it is a live creature.
fn live_position(
    runtime: &ChannelRuntimeV1,
    creature: ExactActorRef,
) -> Option<MovementLocalPosition> {
    if !runtime.contains_live_creature(creature) {
        return None;
    }
    runtime
        .read_actor_position(creature)
        .ok()
        .map(|snapshot| snapshot.position())
}

#[cfg(test)]
mod channel_owner_creature_ai_tests;
