//! Core part of `gameplay_transport::quest_callbacks::encounter::mimar`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::cannon_window::Battery;
use super::cannon_window::Charge;
use super::*;
use oteryn_gameplay_encounters::bosses::phase_controller::gates;
use oteryn_gameplay_quests::quest::make_believe;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excavation<'a> {
    pub miner: &'a str,
    pub miner_wave_us: u64,
    pub crystal: &'a str,
    pub miner_cells: [(i32, i32); 6],
    pub upper_x: (i32, i32),
    pub upper_y: (i32, i32),
    pub lower_x: (i32, i32),
    pub lower_y: (i32, i32),
    pub charge: u16,
    pub lower_floor: i16,
    pub upper_floor: i16,
    pub discharge: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static EXCAVATION: std::sync::LazyLock<Excavation<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/mimar-excavation.json"
    ))
    .expect("invalid mimar-excavation content")
});

#[test]
fn loads_excavation() {
    assert!(EXCAVATION.miner_wave_us > 0);
}

pub(super) fn upper_floor(at: MovementLocalPosition) -> bool {
    at.floor == EXCAVATION.upper_floor
        && (EXCAVATION.upper_x.0..=EXCAVATION.upper_x.1).contains(&at.x)
        && (EXCAVATION.upper_y.0..=EXCAVATION.upper_y.1).contains(&at.y)
}

pub struct Attempt {
    pub boss: ExactActorRef,
    pub battery: Battery,
    roster_clock: u64,
    /// The time of the visit is over; it only waits for the loads that are still open.
    pub closing: bool,
    miners: Vec<ExactActorRef>,
    souls: super::mimar_souls::Roster,
}

impl Attempt {
    pub fn arm(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let [boss, left, right, first_soul, second_soul] = *actors else {
            return Err(crate::foundation::CarrierError::PlanConflict);
        };
        if !runtime.matches_live_creature_identity(boss, make_believe::MIMAR.as_bytes())
            || ![first_soul, second_soul].into_iter().all(|soul| {
                runtime.matches_live_creature_identity(soul, make_believe::TRAPPED_SOUL.as_bytes())
            })
        {
            return Err(crate::foundation::CarrierError::CreatureTargetMismatch);
        }
        runtime.set_mimar_cannon_charge(left, 0)?;
        runtime.set_mimar_cannon_charge(right, 0)?;
        gates::protect(runtime, &[boss])?;
        Ok(Self {
            boss,
            battery: Battery::new([left, right]),
            roster_clock: now,
            closing: false,
            miners: Vec::new(),
            souls: super::mimar_souls::Roster::new([first_soul, second_soul], now),
        })
    }

    /// A battery without the checks of [`Self::arm`]: the boss, both cannons, both souls.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unarmed(actors: [ExactActorRef; 5]) -> Self {
        let [boss, left, right, first_soul, second_soul] = actors;
        Self {
            boss,
            battery: Battery::new([left, right]),
            roster_clock: 0,
            closing: false,
            miners: Vec::new(),
            souls: super::mimar_souls::Roster::new([first_soul, second_soul], 0),
        }
    }

    /// Whether the visit of this battery must stay for a load whose answer is missing. After
    /// the first call nobody starts a new load.
    pub(super) fn waits_for_loads(&mut self, owes_load: impl Fn(ExactActorRef) -> bool) -> bool {
        self.closing = true;
        self.battery.cannons().into_iter().any(owes_load)
    }

    pub fn next_due_us(&self) -> Option<u64> {
        [
            self.battery.deadline(),
            Some(self.roster_clock),
            Some(self.souls.next_due()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn tick_souls(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        cells: &crate::content::NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        self.souls
            .tick(runtime, self.boss, creatures, cells, map, now);
    }

    pub fn refresh_miners(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        cells: &crate::content::NativeEntryMovementCells,
        map: &BundleMap,
        now: u64,
    ) {
        if self.roster_clock > now {
            return;
        }
        self.roster_clock = now.saturating_add(EXCAVATION.miner_wave_us);
        // Keep a miner's generation until its corpse settlement releases it.
        // The corpse projection outlives the actor slot, which the next wave can reuse.
        self.miners.retain(|&actor| {
            runtime.contains_live_creature(actor)
                || runtime.corpse_projection_pinned(actor)
                || (runtime.read_actor_position(actor).is_ok()
                    && runtime.remove_encounter_actor(actor).is_err())
        });
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        if !runtime.contains_live_creature(self.boss) {
            self.battery.reset();
            return;
        }
        let Ok(policy) = runtime.companion_policy(EXCAVATION.miner) else {
            return;
        };
        let health = policy.maximum_health;
        for (x, y) in EXCAVATION.miner_cells {
            if self.miners.len() == EXCAVATION.miner_cells.len() {
                break;
            }
            let at = MovementLocalPosition {
                x,
                y,
                floor: EXCAVATION.upper_floor,
            };
            if super::mimar_souls::arena_cell_free(at, runtime, cells, map)
                && let Ok(actor) = runtime.admit_encounter_actor(EXCAVATION.miner, health, at)
            {
                if runtime
                    .install_creature_policy(actor, EXCAVATION.miner)
                    .is_ok()
                {
                    self.miners.push(actor);
                    creatures.push(actor);
                } else {
                    let _ = runtime.remove_encounter_actor(actor);
                }
            }
        }
    }

    pub fn tick(&mut self, runtime: &mut ChannelRuntimeV1, now: u64) {
        if self.battery.reset_due(now)
            && gates::protect(runtime, &[self.boss]).is_ok()
            && self
                .battery
                .cannons()
                .into_iter()
                .all(|cannon| runtime.set_mimar_cannon_charge(cannon, 0).is_ok())
        {
            self.battery.reset();
        }
    }

    pub fn load(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cannon: ExactActorRef,
        command: CommandRef,
        now: u64,
    ) -> Result<Charge, crate::foundation::CarrierError> {
        let mut charged = self.battery.clone();
        let charge = charged
            .load(cannon, command, now)
            .ok_or(crate::foundation::CarrierError::PlanConflict)?;
        match charge {
            Charge::Loading(value) => runtime.set_mimar_cannon_charge(cannon, value)?,
            Charge::Firing => {
                runtime.set_mimar_cannon_charge(cannon, EXCAVATION.charge)?;
                gates::unprotect(runtime, &[self.boss])?;
                self.souls.open_custodian_gate();
            }
        }
        self.battery = charged;
        Ok(charge)
    }
}
