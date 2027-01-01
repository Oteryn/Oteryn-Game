//! Thinks and path searches worked out beside the Channel owner.
//!
//! The owner asks at the end of a turn: which creatures wait for a route, whose think is due
//! soon, and where everybody stands. [`CreaturePlanner`] answers on any thread from that copy;
//! it reads no live state and writes none. At a later turn the owner takes the answers and
//! checks each against the live state before it uses it. An answer that no longer fits is
//! dropped: the route is asked again, the think runs at its own time on current facts, as it does
//! without any answer. The owner never waits for one.
//!
//! Draws stay reproducible. A think draws from its creature and its sequence alone, and both the
//! planner and the owner run the same [`CreatureAiState::select_think`], so neither the thread,
//! the batch nor a dropped answer changes a draw.

use super::creature_steps::PathAnswer;
use super::movement_goal::{MovementGoal, destination};
use super::near_players::NearPlayers;
use super::summon_plan::PreparedCreatureThink;
use super::targeting::{self, TargetCandidate};
use super::*;
use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::planned_path::{PathQuestion, PathTiles, PathWorld};
use crate::movement::path_search::{CHASE_SEARCH_DISTANCE, PathOccupancy, WALK_BACK_DISTANCE};

/// Thinks one turn may ask for: several turns' worth, so a full turn finds its thinks answered.
const THINK_QUESTIONS: usize = 256;
/// Routes one turn may ask for; the rest keep their order for the next question.
const PATH_QUESTIONS: usize = 512;
/// How far ahead thinks are asked for: the longest wait between two turns with work.
const THINK_AHEAD_US: u64 = 50_000;
/// Side of the areas that share one copy of who stands where.
const AREA_TILES: i32 = 16;

/// The facts all thinks of one question set share.
pub(super) struct ThinkField {
    players: NearPlayers,
    root: GameplayDecisionRoot,
    revisions: RevisionSet,
    now_us: u64,
}

struct ThinkQuestion {
    /// What the choice of a target reads of the creature, without its schedule or overrides.
    state: CreatureAiState,
    sequence: u64,
    position: MovementLocalPosition,
    health: u64,
}

struct RouteQuestion {
    actor: ExactActorRef,
    asked_us: u64,
    path: PathQuestion,
}

impl RouteQuestion {
    fn found(self, (route, work): (Option<Vec<CardinalStep>>, usize)) -> PathAnswer {
        let path = self.path;
        let first = route
            .as_ref()
            .and_then(|route| destination(path.start, *route.first()?));
        PathAnswer {
            actor: self.actor,
            asked_us: self.asked_us,
            start: path.start,
            target: path.target,
            exact: path.exact,
            first: first.map(|at| (at, path.occupancy.extra_cost(at, path.start) == 0)),
            route,
            work,
        }
    }
}

enum Asked {
    Route(RouteQuestion),
    Think(Box<ThinkQuestion>),
}

/// One creature's question, complete in itself.
pub struct CreatureQuestion(Asked);

impl CreatureQuestion {
    /// The map area it is about: questions of one area share tiles.
    #[must_use]
    pub fn area(&self) -> (i16, i32, i32) {
        let at = match &self.0 {
            Asked::Route(question) => question.path.start,
            Asked::Think(question) => question.position,
        };
        (
            at.floor,
            at.x.div_euclid(AREA_TILES),
            at.y.div_euclid(AREA_TILES),
        )
    }
}

enum Answered {
    Route(PathAnswer),
    Think(Box<ThinkAnswer>),
}

/// What the planner made of one question.
pub struct CreatureAnswer(Answered);

pub(super) struct ThinkAnswer {
    actor: ExactActorRef,
    profile: Arc<CreatureBehaviourProfile>,
    position: MovementLocalPosition,
    change_ticks_ms: u64,
    /// Where the chosen target stood.
    target_at: MovementLocalPosition,
    selected: PreparedCreatureThink,
}

/// Answers the questions of one turn. Cheap to clone; every clone gives the same answers.
#[derive(Clone)]
pub struct CreaturePlanner {
    world: PathWorld,
    field: Arc<ThinkField>,
}

impl CreaturePlanner {
    #[must_use]
    pub fn answer(&self, questions: Vec<CreatureQuestion>) -> Vec<CreatureAnswer> {
        let mut tiles = PathTiles::default();
        self.field
            .answer(questions, |path| self.world.route(path, &mut tiles))
    }
}

impl ThinkField {
    pub(super) fn answer(
        &self,
        questions: Vec<CreatureQuestion>,
        mut search: impl FnMut(&PathQuestion) -> (Option<Vec<CardinalStep>>, usize),
    ) -> Vec<CreatureAnswer> {
        questions
            .into_iter()
            .filter_map(|question| match question.0 {
                Asked::Route(question) => {
                    let found = search(&question.path);
                    Some(Answered::Route(question.found(found)))
                }
                Asked::Think(question) => self
                    .think(*question)
                    .map(|answer| Answered::Think(Box::new(answer))),
            })
            .map(CreatureAnswer)
            .collect()
    }

    /// `None` where the choice needs facts this copy lacks: a changed target, a flight, or a
    /// refusal.
    fn think(&self, question: ThinkQuestion) -> Option<ThinkAnswer> {
        let ThinkQuestion {
            state,
            sequence,
            position,
            health,
        } = question;
        let players = self.players.around(position).copied().collect::<Vec<_>>();
        let facts = CreatureThinkFacts {
            position,
            health,
            has_active_condition: false,
            players: &players,
            now_us: self.now_us,
            root: &self.root,
            revisions: &self.revisions,
        };
        // The owner refuses this answer unless the creature stands above its flight threshold.
        let selected = state.select_think(sequence, &facts, 0, &[]).ok()?;
        let target = selected
            .settled_target()
            .filter(|target| state.target == Some(*target))?;
        let target_at = players
            .iter()
            .find(|player| player.actor == target)?
            .position;
        Some(ThinkAnswer {
            actor: state.actor,
            profile: state.profile,
            position,
            change_ticks_ms: state.change_ticks_ms,
            target_at,
            selected,
        })
    }
}

/// The answers of the last finished question set, by carrier slot.
#[derive(Default)]
pub(super) struct ReadyPlans {
    /// Whether routes are searched beside the owner. Off, the owner searches them itself.
    pub(super) on: bool,
    pub(super) routes: HashMap<u32, PathAnswer>,
    pub(super) thinks: HashMap<u32, Box<ThinkAnswer>>,
}

impl std::fmt::Debug for ReadyPlans {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadyPlans")
            .field("on", &self.on)
            .field("routes", &self.routes.len())
            .field("thinks", &self.thinks.len())
            .finish()
    }
}

impl CreatureAiState {
    /// The part of the state that chooses a target and a goal.
    fn for_choice(&self) -> Self {
        Self {
            actor: self.actor,
            profile: Arc::clone(&self.profile),
            anchor: self.anchor,
            spawn: self.spawn,
            unreachable: self.unreachable,
            target: self.target,
            attack_facing: self.attack_facing,
            is_summon: self.is_summon,
            master_target: self.master_target,
            attack_observation: None,
            forced_target: None,
            forced_distance: None,
            fatal_hold_until: 0,
            change_ticks_ms: self.change_ticks_ms,
            voice_ticks_ms: 0,
            schedule: ProfileScheduleState::new(self.actor),
            last: None,
            creature_key: None,
            creature_revision: None,
            companion: None,
        }
    }
}

impl CreatureAiTable {
    /// Whether this turn's routes come from a planner. Turning it off keeps no answer.
    pub fn plan_beside(&mut self, on: bool) {
        if !on {
            self.plans = ReadyPlans::default();
        }
        self.plans.on = on;
    }

    /// Takes the answers of a finished question set in place of the ones before.
    pub fn take_answers(&mut self, answers: Vec<CreatureAnswer>) {
        self.plans.routes.clear();
        self.plans.thinks.clear();
        for answer in answers {
            match answer.0 {
                Answered::Route(answer) => {
                    self.plans
                        .routes
                        .insert(answer.actor.actor_local_id(), answer);
                }
                Answered::Think(answer) => {
                    self.plans
                        .thinks
                        .insert(answer.actor.actor_local_id(), answer);
                }
            }
        }
    }

    /// What to work out before the next turns: the waiting routes in their order and the thinks
    /// due soon. Bounded by its own limits, not by the creatures of the Channel. `None` when
    /// there is nothing to ask.
    pub fn questions(
        &mut self,
        runtime: &ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
        world: PathWorld,
    ) -> Option<(CreaturePlanner, Vec<CreatureQuestion>)> {
        let (field, questions) = self.asked(runtime, now_us, root, revisions, players)?;
        let field = Arc::new(field);
        Some((CreaturePlanner { world, field }, questions))
    }

    pub(super) fn asked(
        &mut self,
        runtime: &ChannelRuntimeV1,
        now_us: u64,
        root: &GameplayDecisionRoot,
        revisions: &RevisionSet,
        players: &[TargetCandidate],
    ) -> Option<(ThinkField, Vec<CreatureQuestion>)> {
        let mut questions = self.route_questions(runtime, now_us);
        questions.extend(self.think_questions(runtime, now_us));
        if questions.is_empty() {
            return None;
        }
        let players = NearPlayers::new(players.iter().filter_map(|candidate| {
            let position = runtime.read_actor_position(candidate.actor).ok()?;
            (position.context() == runtime.pinned_movement_context()).then(|| TargetCandidate {
                position: position.position(),
                // The creatures asked about are no part of a Tibiadrome run.
                eligible: candidate.eligible && !runtime.is_tibiadrome(candidate.actor),
                ..*candidate
            })
        }));
        Some((
            ThinkField {
                players,
                root: root.clone(),
                revisions: revisions.clone(),
                now_us,
            },
            questions,
        ))
    }

    /// The creatures that wait for a route, in the order the owner serves them.
    pub(super) fn waiting_routes(&self) -> Vec<(u64, u32, ExactActorRef)> {
        let mut waiting = self
            .entries
            .path_waiting()
            .filter_map(|entry| {
                let actor = entry.state.actor;
                Some((entry.motion.pending?, actor.actor_local_id(), actor))
            })
            .collect::<Vec<_>>();
        waiting.sort_unstable_by_key(|(due, identity, _)| (*due, *identity));
        waiting
    }

    fn route_questions(&self, runtime: &ChannelRuntimeV1, now_us: u64) -> Vec<CreatureQuestion> {
        let mut waiting = self.waiting_routes();
        waiting.truncate(PATH_QUESTIONS);
        // Creatures crowd around players: one look at an area serves all that start in it.
        let mut standing = HashMap::<_, Arc<PathOccupancy>>::new();
        waiting
            .into_iter()
            .filter_map(|(_, _, actor)| {
                let entry = self.entry(actor)?;
                let (target, exact) = entry.motion.goal.searched()?;
                let start = runtime.read_actor_position(actor).ok()?.position();
                let area = (
                    start.x.div_euclid(AREA_TILES),
                    start.y.div_euclid(AREA_TILES),
                );
                let occupancy = standing.entry((area, exact)).or_insert_with(|| {
                    let centre = |index: i32| {
                        index
                            .saturating_mul(AREA_TILES)
                            .saturating_add(AREA_TILES / 2)
                    };
                    let reach = if exact {
                        WALK_BACK_DISTANCE
                    } else {
                        CHASE_SEARCH_DISTANCE
                    };
                    Arc::new(PathOccupancy::around(
                        runtime,
                        MovementLocalPosition {
                            x: centre(area.0),
                            y: centre(area.1),
                            floor: start.floor,
                        },
                        reach + AREA_TILES,
                    ))
                });
                let movement = &entry.state.profile.behavior().movement;
                Some(CreatureQuestion(Asked::Route(RouteQuestion {
                    actor,
                    asked_us: now_us,
                    path: PathQuestion {
                        start,
                        target,
                        exact,
                        pass: entry.state.pass(),
                        walks_on_fields: [
                            movement.walks_on_fire,
                            movement.walks_on_energy,
                            movement.walks_on_poison,
                        ],
                        occupancy: Arc::clone(occupancy),
                    },
                })))
            })
            .collect()
    }

    fn think_questions(
        &mut self,
        runtime: &ChannelRuntimeV1,
        now_us: u64,
    ) -> Vec<CreatureQuestion> {
        let until = now_us.saturating_add(THINK_AHEAD_US);
        self.entries.thinks();
        self.entries
            .settled_thinks()
            .take_while(|(due, _)| *due <= until)
            .take(THINK_QUESTIONS)
            .filter_map(|(_, key)| {
                let entry = self.entries.get(key)?;
                let state = &entry.state;
                let actor = state.actor;
                // Without a target it can attack a creature chooses among all it sees at its turn.
                if state.target.is_none()
                    || state.unreachable
                    || state.forced_target.is_some()
                    || state.forced_distance.is_some()
                    || state
                        .creature_key()
                        .is_some_and(targeting::recifar_cult_member)
                    || runtime.is_tibiadrome(actor)
                {
                    return None;
                }
                let health = runtime
                    .live_creature_health(actor)
                    .filter(|health| *health > state.profile.targeting().flee_health)?;
                Some(CreatureQuestion(Asked::Think(Box::new(ThinkQuestion {
                    state: state.for_choice(),
                    sequence: entry.sequence.checked_add(1)?,
                    position: runtime.read_actor_position(actor).ok()?.position(),
                    health,
                }))))
            })
            .collect()
    }

    /// The answered choice of `actor`'s think `sequence` with its target as it stands now, if
    /// everything the choice rests on still holds: the creature with its place, profile and
    /// target, no override, health above the flight threshold, and the target in its place,
    /// still seen and still a legal target. Such a creature keeps its target whoever else is
    /// near, so the choice is the one the think would make now.
    pub(super) fn take_planned_think(
        &mut self,
        runtime: &ChannelRuntimeV1,
        occurrence: ThinkOccurrence,
        at: MovementLocalPosition,
        health: u64,
        now_us: u64,
        players: &NearPlayers,
    ) -> Option<(PreparedCreatureThink, TargetCandidate)> {
        let ThinkOccurrence { actor, sequence } = occurrence;
        let answer = self.plans.thinks.remove(&actor.actor_local_id())?;
        let state = &self.entry(actor)?.state;
        let flees = !state.is_summon
            && now_us >= state.fatal_hold_until
            && health <= state.current_flee_health(runtime);
        let target = answer.selected.settled_target()?;
        let candidate = players
            .around(at)
            .find(|player| player.actor == target)
            .copied()?;
        (answer.actor == actor
            && answer.selected.sequence() == sequence
            && Arc::ptr_eq(&answer.profile, &state.profile)
            && answer.position == at
            && state.target == Some(target)
            && state.master_target.is_none_or(|ordered| ordered == target)
            && !state.unreachable
            && answer.change_ticks_ms == state.change_ticks_ms
            && state.forced_target.is_none()
            && state.forced_distance.is_none()
            && !flees
            && candidate.position == answer.target_at
            && targeting::perceives(state.profile.is_native(), at, candidate.position)
            && targeting::is_eligible(state.profile.targeting(), at, &candidate)
            && runtime.tibiadrome_combat_compatible(actor, target))
        .then_some((answer.selected, candidate))
    }
}

impl MovementGoal {
    /// The cell a route is searched to, and whether the creature must stand on it.
    pub(super) fn searched(self) -> Option<(MovementLocalPosition, bool)> {
        match self {
            Self::Chase { at, .. } | Self::KeepDistance { at, .. } | Self::Follow { at, .. } => {
                Some((at, false))
            }
            Self::WalkBack { spawn } => Some((spawn, true)),
            _ => None,
        }
    }
}
