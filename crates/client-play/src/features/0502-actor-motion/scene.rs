use super::*;
use oteryn_client_simulation::walk::Glide;
use oteryn_session::{ActorPosition, EntityRef, WorldSpatialEntity};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub(super) struct ActorClock {
    position: ActorPosition,
    revision: u64,
    since: Instant,
    glide: Option<Glide>,
    reported: Option<oteryn_session::StepDirection>,
    /// The server sent another facing with or after the last step.
    turned: bool,
    /// The direction of the step, drawn instead of the reported facing.
    pub(super) heading: Option<u32>,
    legs: Legs,
}

/// One server beat: how long the legs stay as they are after a step.
const LEGS_REST: Duration = Duration::from_millis(50);

/// The legs of the reference client (`Creature::updateWalkAnimation`): a timer of their own
/// moves them, and it runs on from one step to the next.
#[derive(Clone, Copy, Debug, Default)]
struct Legs {
    /// Counted from one; zero stands.
    phase: u32,
    changed: Option<Instant>,
    /// When the last step ends.
    until: Option<Instant>,
    diagonal: bool,
}

impl Legs {
    fn at(&mut self, now: Instant, walk: Option<(Glide, Instant)>, phases: u32) -> u32 {
        if let Some((glide, start)) = walk {
            self.until = Some(start + glide.duration());
            self.diagonal = !glide.direction().contains(&0);
            let [divisor, shortest, longest] = if phases > 2 {
                [phases * 2 / 3, 30, 80]
            } else {
                [phases.max(1), 20, 205]
            };
            let step = glide.duration().as_millis() as u32;
            let delay = Duration::from_millis(u64::from((step / divisor).clamp(shortest, longest)));
            if self
                .changed
                .is_none_or(|changed| now.saturating_duration_since(changed) >= delay)
            {
                self.phase = if self.phase >= phases {
                    1
                } else {
                    self.phase + 1
                };
                self.changed = Some(now);
            }
        } else {
            // A walk may also end early, on a teleport.
            self.until = self.until.map(|until| until.min(now));
            let rested = self
                .until
                .is_none_or(|until| now.saturating_duration_since(until) >= LEGS_REST);
            if self.diagonal || rested {
                self.phase = 0;
            }
        }
        self.phase
    }
}

#[derive(Clone, Debug)]
pub(super) struct ActorClocks {
    pub(super) entries: BTreeMap<EntityRef, ActorClock>,
    pub(super) now: Instant,
    pub(super) own_walk: Option<(Glide, Instant)>,
}
impl Default for ActorClocks {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            now: Instant::now(),
            own_walk: None,
        }
    }
}

impl Scene {
    pub fn actor_offset(&self, entity: EntityRef) -> [f32; 2] {
        if self.own_identity == Some(entity.identity) {
            return [0.; 2];
        }
        self.actor_clocks
            .entries
            .get(&entity)
            .and_then(|clock| {
                let glide = clock.glide?;
                let elapsed = self.actor_clocks.now.saturating_duration_since(clock.since);
                (!glide.finished(elapsed))
                    .then(|| glide.offset(elapsed, self.view.tile_px() as f32))
            })
            .unwrap_or([0.; 2])
    }

    /// The creature that still walks off `tile` in the drawn picture. Three quarters into the
    /// step it counts for its new tile only, as in OTClient's `getTopCreature`. The creatures of
    /// the other drawn floors walk over tiles with the same numbers.
    pub(crate) fn actor_leaving(&self, tile: TileCoord, floor: i16) -> Option<EntityRef> {
        self.actor_clocks
            .entries
            .iter()
            .filter(|(_, clock)| clock.position.floor == floor)
            .find_map(|(entity, clock)| {
                let elapsed = self.actor_clocks.now.saturating_duration_since(clock.since);
                clock
                    .glide
                    .filter(|glide| glide.from() == tile && elapsed < glide.duration() * 3 / 4)
                    .map(|_| *entity)
            })
    }

    pub(crate) fn reset_actor_animation(&mut self) {
        self.actor_clocks = ActorClocks::default();
    }

    pub(crate) fn actor_animation(&mut self, now: Instant, walk: Option<(Glide, Instant)>) {
        self.actor_clocks.now = now;
        self.actor_clocks.own_walk = walk;
    }
}

impl ActorClocks {
    /// The direction of the step that `entity` is walking now.
    pub(super) fn step(&self, entity: EntityRef) -> Option<[i32; 2]> {
        let clock = self.entries.get(&entity)?;
        let glide = clock.glide?;
        (!glide.finished(self.now.saturating_duration_since(clock.since)))
            .then(|| glide.direction())
    }

    /// The walking phase that `entity` shows after [`Self::sample`], `None` when it stands.
    pub(super) fn legs(&mut self, entity: EntityRef, own: bool, phases: u32) -> Option<u32> {
        let (now, own_walk) = (self.now, self.own_walk);
        let clock = self.entries.get_mut(&entity)?;
        let walk = if own {
            own_walk
        } else {
            clock.glide.map(|glide| (glide, clock.since))
        };
        let walk =
            walk.filter(|(glide, start)| !glide.finished(now.saturating_duration_since(*start)));
        let phase = clock.legs.at(now, walk, phases);
        (phase != 0).then_some(phase)
    }

    pub(super) fn sample(
        &mut self,
        entity: &WorldSpatialEntity,
        own: bool,
    ) -> ((u64, Option<u32>), [f32; 2]) {
        let npc = entity.kind == oteryn_session::EntityKind::Npc;
        let creature = entity.kind == oteryn_session::EntityKind::Creature;
        if entity.motion.is_none() && !npc && !creature {
            return ((0, None), [0.; 2]);
        }
        let reported = match &entity.detail {
            oteryn_session::EntityDetail::Actor { direction, .. }
            | oteryn_session::EntityDetail::ActorWithIcons { direction, .. } => Some(*direction),
            _ => None,
        };
        let motion = entity.motion.unwrap_or_default();
        let clock = self.entries.entry(entity.entity).or_insert(ActorClock {
            position: entity.position,
            revision: motion.translation_revision,
            since: self.now,
            glide: None,
            reported,
            turned: false,
            heading: None,
            legs: Legs::default(),
        });
        let changed_tile = clock.position != entity.position;
        let turned = clock.reported != reported;
        clock.reported = reported;
        clock.turned |= turned;
        if clock.revision != motion.translation_revision || ((npc || creature) && changed_tile) {
            if oteryn_client_ui::actor_motion::trace() {
                let took = self.now.saturating_duration_since(clock.since).as_millis();
                let drawn = clock.glide.map_or(0, |glide| glide.duration().as_millis());
                eprintln!(
                    "motion {:?} own={own} id={:?} after={took} drawn={drawn} next={:?} delta=({},{})",
                    entity.kind,
                    entity.entity.identity,
                    entity.motion.map(|motion| motion.step_duration_ms),
                    entity.position.x.saturating_sub(clock.position.x),
                    entity.position.y.saturating_sub(clock.position.y),
                );
            }
            let duration = if npc && entity.motion.is_none() {
                250
            } else {
                motion.step_duration_ms
            };
            clock.heading = None;
            clock.turned = turned;
            let from = TileCoord::new(clock.position.x, clock.position.y);
            let to = TileCoord::new(entity.position.x, entity.position.y);
            let previous = clock.glide;
            clock.glide = (clock.position.floor == entity.position.floor)
                .then(|| Glide::step(from, to, Duration::from_millis(u64::from(duration))))
                .flatten()
                .map(|glide| {
                    previous.map_or(glide, |previous| {
                        glide.continuing(previous, self.now.saturating_duration_since(clock.since))
                    })
                });
            if clock.glide.is_some() {
                clock.heading = match (
                    entity.position.x.cmp(&clock.position.x),
                    entity.position.y.cmp(&clock.position.y),
                ) {
                    (std::cmp::Ordering::Greater, _) => Some(1),
                    (std::cmp::Ordering::Less, _) => Some(3),
                    (_, std::cmp::Ordering::Less) => Some(0),
                    (_, std::cmp::Ordering::Greater) => Some(2),
                    _ => None,
                };
            }
            clock.position = entity.position;
            clock.revision = motion.translation_revision;
            clock.since = self.now;
        }
        // A walking actor looks where it goes; a turn sent meanwhile shows when the step ends.
        // An NPC step may leave the reported facing stale, so its heading stays until a turn.
        let walking = clock
            .glide
            .is_some_and(|glide| !glide.finished(self.now.saturating_duration_since(clock.since)));
        if !walking && (!npc || clock.turned) {
            clock.heading = None;
        }
        let walk = if own {
            self.own_walk
        } else {
            clock.glide.map(|glide| (glide, clock.since))
        };
        if let Some((glide, start)) = walk {
            let elapsed = self.now.saturating_duration_since(start);
            if !glide.finished(elapsed) {
                return (
                    (
                        elapsed.as_millis() as u64,
                        Some(glide.duration().as_millis() as u32),
                    ),
                    glide.offset(elapsed, 32.),
                );
            }
        }
        (
            (
                self.now.saturating_duration_since(clock.since).as_millis() as u64,
                None,
            ),
            [0.; 2],
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use oteryn_session::{EntityDetail, EntityKind, StepDirection, actor_motion::ActorMotion};

    #[test]
    fn actor_motion_remote_gaits_use_each_step_duration_and_adjacent_teleports_snap()
    -> Result<(), Box<dyn std::error::Error>> {
        let now = Instant::now();
        let mut clocks = ActorClocks {
            now,
            ..ActorClocks::default()
        };
        let actor = |tag| WorldSpatialEntity {
            motion: Some(ActorMotion::default()),
            display_name: None,
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [tag; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::East,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        let mut npc = actor(3);
        npc.kind = EntityKind::Npc;
        npc.motion = None;
        clocks.sample(&npc, false);
        npc.position.y -= 1;
        assert_eq!(clocks.sample(&npc, false).0.1, Some(250));
        assert_eq!(clocks.entries[&npc.entity].heading, Some(0));
        clocks.now = now + Duration::from_millis(125);
        assert_eq!(clocks.sample(&npc, false).1, [0., 16.]);
        clocks.now = now + Duration::from_millis(300);
        assert_eq!(clocks.sample(&npc, false).0.1, None);
        assert_eq!(clocks.entries[&npc.entity].heading, Some(0));
        if let EntityDetail::Actor { direction, .. } = &mut npc.detail {
            *direction = StepDirection::West;
        }
        clocks.sample(&npc, false);
        assert_eq!(clocks.entries[&npc.entity].heading, None);
        npc.position.x += 3;
        assert_eq!(clocks.sample(&npc, false).0.1, None);
        clocks.now = now;
        let (mut fast, mut slow) = (actor(1), actor(2));
        clocks.sample(&fast, false);
        clocks.sample(&slow, false);
        for (entity, ms) in [(&mut fast, 200), (&mut slow, 800)] {
            entity.position.x = 1;
            entity.motion = Some(ActorMotion {
                translation_revision: 1,
                step_duration_ms: ms,
                ..ActorMotion::default()
            });
            clocks.sample(entity, false);
        }
        clocks.now = now + Duration::from_millis(100);
        assert_eq!(clocks.sample(&fast, false), ((100, Some(200)), [-16., 0.]));
        assert_eq!(clocks.sample(&slow, false), ((100, Some(800)), [-28., 0.]));
        // Same adjacent distance, explicitly a relocation, including while a walk is active.
        slow.position.x = 2;
        slow.motion = Some(ActorMotion {
            translation_revision: 2,
            ..ActorMotion::default()
        });
        assert_eq!(clocks.sample(&slow, false), ((0, None), [0.; 2]));
        clocks.now = now + Duration::from_millis(200);
        assert_eq!(clocks.sample(&fast, false).0.1, None);
        fast.position.x = 2;
        fast.motion = Some(ActorMotion {
            translation_revision: 2,
            step_duration_ms: 200,
            ..ActorMotion::default()
        });
        clocks.sample(&fast, false);
        clocks.now = now + Duration::from_millis(300);
        fast.position.x = 3;
        fast.motion = Some(ActorMotion {
            translation_revision: 3,
            step_duration_ms: 200,
            ..ActorMotion::default()
        });
        assert_eq!(clocks.sample(&fast, false).1, [-48., 0.]);
        Ok(())
    }

    /// `Creature::updateWalkAnimation`: eight phases on a step of 200 ms change every 40 ms,
    /// go on over the next step and stand one server beat after the last one.
    #[test]
    fn the_legs_keep_their_own_time_over_several_steps() -> Result<(), Box<dyn std::error::Error>> {
        let origin = TileCoord::new(0, 0);
        let step = |x, y, ms| {
            let to = TileCoord::new(x, y);
            Glide::new(origin, to, Duration::from_millis(ms)).ok_or("no step")
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut legs = Legs::default();
        let first = step(1, 0, 200)?;
        let mut shown = Vec::new();
        for ms in [0, 39, 40, 80, 120, 160] {
            shown.push(legs.at(at(ms), Some((first, start)), 8));
        }
        assert_eq!(shown, [1, 1, 2, 3, 4, 5]);
        // The next step does not start over.
        let mut shown = Vec::new();
        for ms in [200, 240, 280, 320] {
            shown.push(legs.at(at(ms), Some((first, at(200))), 8));
        }
        assert_eq!(shown, [6, 7, 8, 1]);
        assert_eq!(legs.at(at(449), None, 8), 1);
        assert_eq!(legs.at(at(450), None, 8), 0);

        // A slow step does not slow the legs under 80 ms, a fast one does not go under 30 ms.
        for (ms, delay) in [(1000, 80), (100, 30)] {
            let mut legs = Legs::default();
            let walk = Some((step(0, 1, ms)?, start));
            assert_eq!(legs.at(start, walk, 8), 1);
            assert_eq!(legs.at(at(delay - 1), walk, 8), 1);
            assert_eq!(legs.at(at(delay), walk, 8), 2);
        }
        // Two phases take half of the step each, at most 205 ms; a diagonal step ends standing.
        let mut legs = Legs::default();
        let walk = Some((step(1, 1, 1000)?, start));
        assert_eq!(legs.at(start, walk, 2), 1);
        assert_eq!(legs.at(at(204), walk, 2), 1);
        assert_eq!(legs.at(at(205), walk, 2), 2);
        assert_eq!(legs.at(at(1000), None, 2), 0);
        Ok(())
    }
}
