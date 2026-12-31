//! Core part of `gameplay_transport::quest_callbacks::encounter::moonsnow`, moved unchanged from `oteryn-gameplay-dispatch`.

mod portals;

use super::*;

#[test]
fn fiddle_area_is_ordered() {
    assert!(FLOCK.fiddle_x.0 <= FLOCK.fiddle_x.1);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoonsnowContent {
    #[serde(rename = "source")]
    _source: &'static str,
    pub portal: u16,
    pub flock_cells: [(i32, i32); 8],
    pub jaracal: &'static str,
    pub corridor_x: (i32, i32),
    pub corridor_y: (i32, i32),
    pub fiddle_x: (i32, i32),
    pub fiddle_y: (i32, i32),
    pub floor: i16,
    pub flock_delay_us: u64,
    pub flock_limit: usize,
    pub collapse: &'static str,
    pub victory: &'static str,
    pub feast: &'static str,
    pub song: &'static str,
    pub fiddle: &'static str,
    pub ice_damage: u32,
    pub effect: u16,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static FLOCK: std::sync::LazyLock<MoonsnowContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/moonsnow.json"
    ))
    .expect("invalid moonsnow content")
});

#[test]
fn moonsnow_content_invariants() {
    assert_eq!(FLOCK.flock_cells.len(), 8);
    assert!(
        FLOCK
            .flock_cells
            .iter()
            .enumerate()
            .all(|(i, row)| !FLOCK.flock_cells[..i].iter().any(|prior| prior == row))
    );
}

pub struct Attempt {
    pub boss: ExactActorRef,
    initial_birds: [ExactActorRef; 2],
    birds_due: u64,
    wave: portals::Wave,
    pub escape_open: bool,
}

impl Attempt {
    pub fn contains_escape_corridor(&self, at: MovementLocalPosition) -> bool {
        self.escape_open
            && at.floor == FLOCK.floor
            && (FLOCK.corridor_x.0..=FLOCK.corridor_x.1).contains(&at.x)
            && (FLOCK.corridor_y.0..=FLOCK.corridor_y.1).contains(&at.y)
    }

    pub fn new(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let [boss, first, second] = *actors else {
            return Err(crate::foundation::CarrierError::PlanConflict);
        };
        if ![first, second]
            .iter()
            .all(|actor| runtime.matches_live_creature_identity(*actor, FLOCK.jaracal.as_bytes()))
        {
            return Err(crate::foundation::CarrierError::CreatureTargetMismatch);
        }
        runtime.arm_moonsnow_magnolia(boss)?;
        Ok(Self {
            boss,
            initial_birds: [first, second],
            birds_due: now.saturating_add(FLOCK.flock_delay_us),
            wave: portals::Wave::default(),
            escape_open: false,
        })
    }

    pub fn delay_birds(&mut self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if !runtime.moonsnow_first_life(self.boss)
            || self
                .initial_birds
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
        {
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK.flock_delay_us);
        true
    }

    pub fn bring_birds(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        now: u64,
        map: &BundleMap,
    ) -> bool {
        if !runtime.moonsnow_first_life(self.boss) {
            return false;
        }
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        let living = creatures
            .iter()
            .filter(|actor| {
                runtime.matches_live_creature_identity(**actor, FLOCK.jaracal.as_bytes())
            })
            .count();
        let capacity = FLOCK.flock_limit.saturating_sub(living);
        if now < self.birds_due {
            self.wave.open(map, runtime, capacity);
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK.flock_delay_us);
        let unsealed = self.wave.resolve(map);
        let Ok(policy) = runtime.companion_policy(FLOCK.jaracal) else {
            return false;
        };
        let life = policy.maximum_health;
        if capacity == 0 || creatures.try_reserve(capacity).is_err() {
            return false;
        }
        let before = creatures.len();
        for ((x, y), open) in FLOCK.flock_cells.into_iter().zip(unsealed) {
            if !open {
                continue;
            }
            if creatures.len() - before == capacity {
                break;
            }
            let at = MovementLocalPosition {
                x,
                y,
                floor: FLOCK.floor,
            };
            if runtime.native_summon_cell_free(at)
                && let Ok(actor) = runtime.admit_encounter_actor(FLOCK.jaracal, life, at)
            {
                if runtime
                    .install_creature_policy(actor, FLOCK.jaracal)
                    .is_ok()
                {
                    creatures.push(actor);
                } else {
                    let _ = runtime.remove_encounter_actor(actor);
                }
            }
        }
        creatures.len() > before
    }
}
