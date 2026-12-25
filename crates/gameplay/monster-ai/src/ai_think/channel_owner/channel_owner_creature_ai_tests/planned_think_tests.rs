//! Answers worked out beside the owner decide what the owner alone would decide, and one that no
//! longer fits the live state is dropped.
use super::reserved_current_think_tests::finish_with_players;
use super::*;
use crate::ai_think::ThinkReport;
use crate::ai_think::movement_goal::MovementGoal;
use crate::ai_think::near_players::NearPlayers;
use crate::ai_think::plans::{CreatureAnswer, CreaturePlanner, CreatureQuestion};
use crate::content::LogicalCell;
use crate::movement::path_search::measured_route;
use crate::movement::relocate::creature_cell_admissible;
use std::sync::Mutex;

const TURN: u64 = 50_000;

fn sendable<T: Send + 'static>() {}

#[test]
fn questions_and_answers_cross_threads() {
    sendable::<CreatureQuestion>();
    sendable::<CreaturePlanner>();
    sendable::<CreatureAnswer>();
}

fn draw(seed: &mut u64, bound: i32) -> i32 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    i32::try_from(*seed >> 40).expect("24 bits") % bound
}

/// A Channel with `players` players and `creatures` creatures on tiles of their own around
/// (105, 105), the same for the same seed.
struct World {
    channel: Channel,
    players: Vec<ExactActorRef>,
    creatures: Vec<ExactActorRef>,
}

impl World {
    fn random(seed: u64, players: u8, creatures: usize) -> Self {
        let mut seed = seed.wrapping_add(11);
        let mut channel = Channel::with_capacity(usize::from(players) + creatures + 1);
        let mut taken = BTreeSet::from([(115, 100)]);
        let mut free = |channel: &Channel| loop {
            let (x, y) = (95 + draw(&mut seed, 22), 95 + draw(&mut seed, 22));
            if creature_cell_admissible(&channel.cells, &BTreeSet::new(), at(x, y))
                && taken.insert((x, y))
            {
                return at(x, y);
            }
        };
        let mut present = vec![channel.player];
        for tag in 1..players {
            let session = GameSessionId::decode(&uuid(20 + tag)).expect("session");
            let reservation = channel
                .runtime
                .reserve_fresh_session(session)
                .expect("reserve");
            let player = channel
                .runtime
                .commit_fresh_session(reservation)
                .expect("commit");
            let place = free(&channel);
            channel
                .runtime
                .initialize_pinned_test_position(player, place)
                .expect("player position");
            present.push(player);
        }
        let creatures = (0..creatures)
            .map(|_| {
                let place = free(&channel);
                channel.admit(place, 0)
            })
            .collect();
        Self {
            channel,
            players: present,
            creatures,
        }
    }

    fn candidates(&self) -> Vec<TargetCandidate> {
        self.players
            .iter()
            .map(|player| TargetCandidate {
                actor: *player,
                position: self.channel.position(*player),
                ..self.channel.player_candidate()
            })
            .collect()
    }

    fn thinks(&mut self, now: u64) -> Vec<(ExactActorRef, ThinkReport)> {
        let players = self.candidates();
        let mut reports = Vec::new();
        loop {
            let batch = self
                .channel
                .table
                .reserve_current_thinks(&mut self.channel.runtime, now)
                .expect("reserve");
            if batch.occurrences().is_empty() {
                return reports;
            }
            reports
                .extend(finish_with_players(&mut self.channel, batch, &players).expect("no reads"));
        }
    }

    fn movement(&mut self, now: u64) {
        let players = self.candidates();
        self.channel
            .advance_movement_with_players(now, true, &players);
    }

    /// Asks at `now` and hands over what `tasks` threads answer in sets of `batch`, in the order
    /// they finish.
    fn plan(&mut self, now: u64, tasks: usize, batch: usize) {
        let players = self.candidates();
        let channel = &mut self.channel;
        let Some((field, questions)) = channel.table.asked(
            &channel.runtime,
            now,
            &channel.root,
            &channel.revisions,
            &players,
        ) else {
            channel.table.take_answers(Vec::new());
            return;
        };
        let mut sets = Vec::new();
        let mut questions = questions.into_iter().peekable();
        while questions.peek().is_some() {
            sets.push(questions.by_ref().take(batch).collect::<Vec<_>>());
        }
        let sets = Mutex::new(sets);
        let answers = Mutex::new(Vec::new());
        let cells = &channel.cells;
        std::thread::scope(|scope| {
            for _ in 0..tasks {
                scope.spawn(|| {
                    let next = || sets.lock().expect("sets").pop();
                    while let Some(set) = next() {
                        let blocking = BTreeSet::<LogicalCell>::new();
                        let answered = field.answer(set, |path| {
                            measured_route(path.start, path.target, path.exact, |at| {
                                ((path.exact || at != path.target)
                                    && creature_cell_admissible(cells, &blocking, at))
                                .then(|| path.occupancy.extra_cost(at, path.start))
                            })
                        });
                        answers.lock().expect("answers").extend(answered);
                    }
                });
            }
        });
        channel
            .table
            .take_answers(answers.into_inner().expect("answers"));
    }

    /// One player tries a step onto a free tile.
    fn player_steps(&mut self, seed: &mut u64) {
        let player =
            self.players[usize::try_from(draw(seed, 4)).expect("small") % self.players.len()];
        let before = self
            .channel
            .runtime
            .read_actor_position(player)
            .expect("player");
        let mut to = before.position();
        let (dx, dy) =
            [(1, 0), (-1, 0), (0, 1), (0, -1)][usize::try_from(draw(seed, 4)).expect("small")];
        to.x += dx;
        to.y += dy;
        if creature_cell_admissible(&self.channel.cells, &BTreeSet::new(), to)
            && self.channel.runtime.position_occupied_by_other(player, to) == Ok(false)
        {
            self.channel
                .runtime
                .borrow_movement_position()
                .commit_cardinal(before, to)
                .expect("player step");
        }
    }

    fn motion(&self, creature: ExactActorRef) -> &crate::ai_think::creature_steps::CreatureMotion {
        &self.channel.table.entry(creature).expect("entry").motion
    }
}

/// What a think decided, without the count of what it looked at.
fn decisions(mut reports: Vec<(ExactActorRef, ThinkReport)>) -> Vec<(ExactActorRef, ThinkReport)> {
    for (_, report) in &mut reports {
        report.units = 0;
    }
    reports
}

#[test]
fn answered_thinks_decide_what_the_owner_alone_decides_in_random_worlds() {
    let mut answered = 0;
    for seed in 0..20 {
        let mut alone = World::random(seed, 4, 24);
        let mut beside = World::random(seed, 4, 24);
        let (mut left, mut right) = (seed + 100, seed + 100);
        for second in 0..8 {
            let now = second * SECOND;
            beside.plan(now.saturating_sub(20_000), 3, 5);
            answered += beside.channel.table.plans.thinks.len();
            // Half the turns find players that moved since the question.
            for _ in 0..if second % 2 == 0 { 0 } else { 3 } {
                alone.player_steps(&mut left);
                beside.player_steps(&mut right);
            }
            assert_eq!(
                decisions(beside.thinks(now)),
                decisions(alone.thinks(now)),
                "seed {seed} second {second}"
            );
        }
    }
    assert!(answered > 500, "only {answered} thinks were answered");
}

#[test]
fn answered_routes_are_the_routes_the_owner_searches_in_random_worlds() {
    let mut routes = 0;
    for seed in 0..20 {
        let mut alone = World::random(seed, 3, 24);
        let mut beside = World::random(seed, 3, 24);
        alone.thinks(0);
        alone.movement(0);
        beside.thinks(0);
        beside.channel.table.plan_beside(true);
        beside.movement(0);
        assert!(
            beside
                .creatures
                .iter()
                .all(|creature| beside.motion(*creature).route.is_none()),
            "the owner searches nothing itself"
        );
        beside.plan(0, 3, 5);
        beside.movement(0);
        for (a, b) in alone.creatures.iter().zip(&beside.creatures) {
            let (a_motion, b_motion) = (alone.motion(*a), beside.motion(*b));
            let steps = |motion: &crate::ai_think::creature_steps::CreatureMotion| {
                motion.route.as_ref().map(|route| route.steps().to_vec())
            };
            assert_eq!(steps(b_motion), steps(a_motion), "seed {seed}");
            assert_eq!(b_motion.due, a_motion.due, "seed {seed}");
            assert_eq!(b_motion.goal, a_motion.goal, "seed {seed}");
            routes += usize::from(b_motion.route.is_some());
        }
    }
    assert!(routes > 100, "only {routes} routes were found");
}

/// One creature with an answered route to the player, not yet taken.
fn answered_route() -> (World, ExactActorRef) {
    let mut world = World {
        channel: Channel::new(),
        players: Vec::new(),
        creatures: Vec::new(),
    };
    world.players.push(world.channel.player);
    let creature = world.channel.admit(at(110, 100), 0);
    world.creatures.push(creature);
    world.thinks(0);
    world.channel.table.plan_beside(true);
    world.movement(0);
    world.plan(0, 1, 8);
    (world, creature)
}

#[test]
fn a_route_is_dropped_when_its_tile_is_taken_its_target_moved_or_its_creature_is_gone() {
    let (mut fits, creature) = answered_route();
    fits.movement(TURN);
    assert!(fits.motion(creature).route.is_some());

    let (mut taken, creature) = answered_route();
    let first = |world: &World| {
        let answers = &world.channel.table.plans.routes;
        answers.values().next().and_then(|answer| answer.first)
    };
    let (tile, free) = first(&taken).expect("first tile");
    assert!(free);
    taken
        .channel
        .runtime
        .admit_pinned_test_creature(tile)
        .expect("the other creature");
    taken.movement(TURN);
    assert!(taken.motion(creature).route.is_none());
    assert!(taken.motion(creature).pending.is_some(), "asked again");
    taken.plan(TURN, 1, 8);
    taken.movement(TURN);
    assert!(taken.motion(creature).route.is_some());

    let (mut moved, creature) = answered_route();
    moved.channel.walk(at(114, 100), TURN);
    moved.movement(TURN);
    assert!(moved.motion(creature).route.is_none());
    assert_eq!(moved.motion(creature).goal, MovementGoal::Stand);

    let (mut dead, creature) = answered_route();
    dead.channel
        .runtime
        .remove_test_actor(creature)
        .expect("death");
    dead.movement(TURN);
    assert!(dead.channel.table.entry(creature).is_none());
}

/// Whether an answered think is still taken a second later, after `change`.
fn think_taken(change: &dyn Fn(&mut World, ExactActorRef), health: u64, sequence: u64) -> bool {
    let mut world = World {
        channel: Channel::new(),
        players: Vec::new(),
        creatures: Vec::new(),
    };
    world.players.push(world.channel.player);
    let actor = world.channel.admit(at(110, 100), 0);
    world.thinks(0);
    world.plan(SECOND - 20_000, 1, 8);
    assert_eq!(world.channel.table.plans.thinks.len(), 1);
    change(&mut world, actor);
    let players = NearPlayers::new(world.candidates());
    let place = world.channel.position(actor);
    world
        .channel
        .table
        .take_planned_think(
            &world.channel.runtime,
            crate::ai_think::ThinkOccurrence { actor, sequence },
            place,
            health,
            SECOND,
            &players,
        )
        .is_some()
}

#[test]
fn a_think_is_dropped_when_what_it_rests_on_changed() {
    let now = SECOND;
    let none: &dyn Fn(&mut World, ExactActorRef) = &|_, _| {};
    assert!(think_taken(none, 20, 2));
    assert!(!think_taken(none, 5, 2), "it flees");
    assert!(!think_taken(none, 20, 3), "another think");
    assert!(
        !think_taken(
            &|world, _| {
                world.channel.walk(at(114, 100), now);
            },
            20,
            2
        ),
        "the target moved"
    );
    assert!(
        !think_taken(
            &|world, actor| {
                let before = world
                    .channel
                    .runtime
                    .read_actor_position(actor)
                    .expect("creature");
                world
                    .channel
                    .runtime
                    .borrow_movement_position()
                    .commit_cardinal(before, at(111, 100))
                    .expect("creature step");
            },
            20,
            2
        ),
        "the creature moved"
    );
    assert!(
        !think_taken(
            &|world, actor| {
                let forced = crate::ai_think::CreatureAiOverride::ForcedTarget {
                    actor: world.channel.player,
                    until_us: 9 * SECOND,
                };
                assert!(world.channel.table.set_override(actor, forced));
            },
            20,
            2
        ),
        "a challenge came"
    );

    // A creature that died after the question neither thinks nor keeps its entry.
    let mut world = World::random(3, 1, 1);
    let creature = world.channel.admit(at(110, 100), 0);
    world.thinks(0);
    world.plan(now - 20_000, 1, 8);
    world
        .channel
        .runtime
        .remove_test_actor(creature)
        .expect("death");
    assert!(
        world
            .thinks(now)
            .iter()
            .all(|(actor, _)| *actor != creature)
    );
    assert!(world.channel.table.entry(creature).is_none());
}

/// Everybody's place at each turn of eight seconds of a fight around walking players.
fn fight(tasks: usize, batch: usize) -> Vec<Vec<MovementLocalPosition>> {
    let mut world = World::random(7, 3, 20);
    world.channel.table.plan_beside(true);
    let mut seed = 40;
    let mut history = Vec::new();
    for turn in 0..160_u64 {
        let now = turn * TURN;
        world.movement(now);
        if turn % 9 == 4 {
            world.player_steps(&mut seed);
        }
        world.thinks(now);
        world.movement(now);
        world.plan(now, tasks, batch);
        let places = world
            .creatures
            .iter()
            .chain(&world.players)
            .map(|actor| world.channel.position(*actor))
            .collect::<Vec<_>>();
        let tiles = places
            .iter()
            .map(|at| (at.x, at.y, at.floor))
            .collect::<BTreeSet<_>>();
        assert_eq!(tiles.len(), places.len(), "two actors on one tile");
        history.push(places);
    }
    history
}

#[test]
fn a_fight_is_the_same_with_one_and_with_eight_tasks_and_no_tile_holds_two() {
    let one = fight(1, 1_000);
    assert_ne!(one.first(), one.last(), "somebody walked");
    assert_eq!(fight(8, 1), one);
    assert_eq!(fight(8, 3), one);
}

#[test]
fn a_crowd_is_asked_about_in_bounded_sets() {
    let mut world = World {
        channel: Channel::with_capacity(1_100),
        players: Vec::new(),
        creatures: Vec::new(),
    };
    world.players.push(world.channel.player);
    // Every creature waits for a route and has a think due; none looks at the player's tile.
    let profile =
        CreatureBehaviourProfile::project(Some(&rat(1)), &abilities()).expect("rat profile");
    let start = at(110, 100);
    for _ in 0..1_000 {
        let actor = world
            .channel
            .runtime
            .admit_pinned_test_creature(start)
            .expect("creature");
        world
            .channel
            .table
            .admit(CreatureAiState::new(actor, profile.clone(), start), 0);
        let entry = world.channel.table.entry_mut(actor).expect("entry");
        entry.state.target = Some(world.channel.player);
        entry.motion.goal = MovementGoal::Chase {
            actor: world.channel.player,
            at: at(115, 100),
        };
        entry.motion.pending = Some(0);
    }
    let players = world.candidates();
    let channel = &mut world.channel;
    let (_, questions) = channel
        .table
        .asked(
            &channel.runtime,
            0,
            &channel.root,
            &channel.revisions,
            &players,
        )
        .expect("questions");
    assert_eq!(questions.len(), 512 + 256);
}
