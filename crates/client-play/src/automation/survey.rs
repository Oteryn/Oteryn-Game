//! What the `survey` step has seen in the world: which actors moved and how they faced. It reads
//! the server's entities as the play view received them, never the drawn picture.
pub use oteryn_client_ui::creature_health_hidden::health;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// How long an actor stands in one place before it counts as one that does not walk.
const STILL: Duration = Duration::from_secs(10);
/// So many monsters standing at once mean that their steps do not arrive. One alone may be shut
/// in, and an NPC may keep its place for good.
const STILL_MONSTERS: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Works,
    Broken,
    /// The run never reached a state that could answer this check.
    NotTested,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Finding {
    pub check: String,
    pub result: Verdict,
    pub detail: String,
}

impl Finding {
    pub fn new(check: impl Into<String>, result: Verdict, detail: impl Into<String>) -> Self {
        Self {
            check: check.into(),
            result,
            detail: detail.into(),
        }
    }
}

#[derive(Default)]
struct Actors {
    /// Where each actor in view stands, and since when.
    last: BTreeMap<EntityRef, (ActorPosition, Instant)>,
    /// The most actors that stood long at the same time.
    still: usize,
    seen: BTreeSet<EntityRef>,
    moved: BTreeSet<EntityRef>,
    faced: u32,
    misfaced: u32,
}

impl Actors {
    fn observe<'a>(&mut self, rows: impl Iterator<Item = &'a WorldSpatialEntity>, now: Instant) {
        let mut current = BTreeMap::new();
        let mut still = 0;
        for row in rows {
            self.seen.insert(row.entity);
            let last = self.last.get(&row.entity);
            let since = last
                .filter(|(before, _)| *before == row.position)
                .map_or(now, |(_, since)| *since);
            current.insert(row.entity, (row.position, since));
            if now.duration_since(since) >= STILL {
                still += 1;
            }
            let Some((before, _)) = last else {
                continue;
            };
            let delta = (
                row.position.x.saturating_sub(before.x),
                row.position.y.saturating_sub(before.y),
            );
            // A longer jump is a teleport, not a walk.
            if before.floor != row.position.floor
                || delta == (0, 0)
                || delta.0.unsigned_abs().max(delta.1.unsigned_abs()) > 1
            {
                continue;
            }
            self.moved.insert(row.entity);
            match direction(row) {
                Some(facing) if faces(facing, delta) => self.faced += 1,
                Some(_) => self.misfaced += 1,
                None => {}
            }
        }
        self.still = self.still.max(still);
        // An actor that left the view and came back elsewhere has not been seen walking.
        self.last = current;
    }

    /// `walkers`: so many standing actors, none of them seen walking, are a fault.
    fn judge(&self, name: &str, walkers: Option<usize>) -> [Finding; 2] {
        let (seen, moved) = (self.seen.len(), self.moved.len());
        let still = self.still;
        let walking = if moved > 0 {
            Verdict::Works
        } else if walkers.is_some_and(|walkers| still >= walkers) {
            Verdict::Broken
        } else {
            Verdict::NotTested
        };
        let facing = match (self.faced, self.misfaced) {
            (0, 0) => Verdict::NotTested,
            // A monster may turn to its target right after a step.
            (faced, misfaced) if misfaced > faced => Verdict::Broken,
            _ => Verdict::Works,
        };
        [
            Finding::new(
                format!("{name}_move"),
                walking,
                format!("seen {seen}, moved {moved}, stood {still}"),
            ),
            Finding::new(
                format!("{name}_face_their_step"),
                facing,
                format!("matching {}, other {}", self.faced, self.misfaced),
            ),
        ]
    }
}

fn direction(row: &WorldSpatialEntity) -> Option<StepDirection> {
    match &row.detail {
        EntityDetail::Actor { direction, .. } | EntityDetail::ActorWithIcons { direction, .. } => {
            Some(*direction)
        }
        _ => None,
    }
}

/// A diagonal step may be drawn facing either of its two sides.
fn faces(direction: StepDirection, (dx, dy): (i32, i32)) -> bool {
    let (x, y) = match direction {
        StepDirection::North => (0, -1),
        StepDirection::East => (1, 0),
        StepDirection::South => (0, 1),
        StepDirection::West => (-1, 0),
        StepDirection::NorthEast => (1, -1),
        StepDirection::SouthEast => (1, 1),
        StepDirection::SouthWest => (-1, 1),
        StepDirection::NorthWest => (-1, -1),
    };
    x * dx + y * dy > 0
}

#[derive(Default)]
pub struct Motion {
    monsters: Actors,
    npcs: Actors,
}

impl Motion {
    pub fn observe(&mut self, entities: &[WorldSpatialEntity], now: Instant) {
        let of = |kind| entities.iter().filter(move |row| row.kind == kind);
        self.monsters.observe(of(EntityKind::Creature), now);
        self.npcs.observe(of(EntityKind::Npc), now);
    }

    pub fn findings(&self) -> Vec<Finding> {
        [
            self.monsters.judge("monsters", Some(STILL_MONSTERS)),
            self.npcs.judge("npcs", None),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// The attackable monster closest to `own` on its floor.
pub fn nearest_monster(entities: &[WorldSpatialEntity], own: ActorPosition) -> Option<EntityRef> {
    entities
        .iter()
        .filter(|row| row.kind == EntityKind::Creature && row.position.floor == own.floor)
        .min_by_key(|row| distance(row.position, own))
        .map(|row| row.entity)
}

pub fn distance(a: ActorPosition, b: ActorPosition) -> u32 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    fn actor(
        id: u8,
        kind: EntityKind,
        x: i32,
        y: i32,
        facing: StepDirection,
    ) -> WorldSpatialEntity {
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind,
            entity: EntityRef {
                identity: [id; 16],
                generation: 1,
            },
            position: ActorPosition { x, y, floor: 7 },
            detail: EntityDetail::Actor {
                direction: facing,
                appearance_ref: 1,
                health_percent: 100,
            },
        }
    }

    fn verdicts(motion: &Motion) -> Vec<Verdict> {
        motion.findings().iter().map(|row| row.result).collect()
    }

    #[test]
    fn only_several_monsters_that_stand_for_long_are_broken() {
        let start = Instant::now();
        let standing = |monsters: u8, npcs: u8, long: Duration| {
            let of = |ids: std::ops::Range<u8>, kind| {
                ids.map(move |id| actor(id, kind, i32::from(id), 5, StepDirection::South))
            };
            let rows = of(0..monsters, EntityKind::Creature)
                .chain(of(50..50 + npcs, EntityKind::Npc))
                .collect::<Vec<_>>();
            let mut motion = Motion::default();
            motion.observe(&rows, start);
            motion.observe(&rows, start + long);
            let findings = motion.findings();
            (findings[0].result, findings[2].result)
        };
        let untested = Verdict::NotTested;
        assert_eq!(standing(3, 9, STILL), (Verdict::Broken, untested));
        assert_eq!(standing(2, 9, STILL), (untested, untested));
        assert_eq!(standing(3, 9, STILL / 2), (untested, untested));
        assert_eq!(standing(0, 0, STILL), (untested, untested));
    }

    #[test]
    fn monsters_that_stand_one_after_another_are_not_broken() {
        let start = Instant::now();
        let mut motion = Motion::default();
        for id in 0..3_u8 {
            let rows = [actor(id, EntityKind::Creature, 5, 5, StepDirection::South)];
            let met = start + STILL * 2 * u32::from(id);
            motion.observe(&rows, met);
            motion.observe(&rows, met + STILL);
        }
        assert_eq!(verdicts(&motion)[0], Verdict::NotTested);
    }

    #[test]
    fn a_step_counts_and_its_facing_is_compared() {
        let mut motion = Motion::default();
        let now = Instant::now();
        let before = [
            actor(1, EntityKind::Creature, 5, 5, StepDirection::South),
            actor(2, EntityKind::Npc, 9, 9, StepDirection::South),
        ];
        motion.observe(&before, now);
        let after = [
            actor(1, EntityKind::Creature, 6, 4, StepDirection::East),
            actor(2, EntityKind::Npc, 8, 9, StepDirection::South),
        ];
        motion.observe(&after, now);
        assert_eq!(
            verdicts(&motion),
            [
                Verdict::Works,
                Verdict::Works,
                Verdict::Works,
                Verdict::Broken
            ]
        );
    }

    #[test]
    fn a_teleport_or_a_return_to_the_view_is_not_a_step() {
        let at = |x| [actor(1, EntityKind::Creature, x, 5, StepDirection::East)];
        let mut motion = Motion::default();
        let now = Instant::now();
        for rows in [&at(5)[..], &at(9), &[], &at(10)] {
            motion.observe(rows, now);
        }
        assert_eq!(verdicts(&motion)[0], Verdict::NotTested);
    }

    #[test]
    fn the_nearest_monster_on_the_own_floor_is_chosen() {
        let own = ActorPosition {
            x: 0,
            y: 0,
            floor: 7,
        };
        let mut above = actor(3, EntityKind::Creature, 1, 0, StepDirection::East);
        above.position.floor = 6;
        let rows = [
            actor(1, EntityKind::Creature, 4, 4, StepDirection::East),
            actor(2, EntityKind::Creature, -2, 3, StepDirection::East),
            actor(4, EntityKind::Npc, 1, 1, StepDirection::East),
            above,
        ];
        assert_eq!(nearest_monster(&rows, own), Some(rows[1].entity));
        assert_eq!(nearest_monster(&[], own), None);
        assert_eq!(health(&rows[1]), Some(100));
    }
}
