//! Each visible portal reserves one place in the next wave, even after it is sealed.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Portal {
    #[default]
    Unused,
    Open,
    Sealed,
}

#[derive(Default)]
pub(super) struct Wave {
    cells: [Portal; 8],
}

fn project(map: &BundleMap, index: usize, visible: bool) -> bool {
    let (x, y) = FLOCK.flock_cells[index];
    native(MovementLocalPosition {
        x,
        y,
        floor: FLOCK.floor,
    })
    .is_some_and(|at| {
        map.facts
            .project_light_period_item(at, FLOCK.portal, visible, 0)
    })
}

impl Wave {
    pub(super) fn open(&mut self, map: &BundleMap, runtime: &ChannelRuntimeV1, capacity: usize) {
        let mut available = capacity.saturating_sub(
            self.cells
                .iter()
                .filter(|cell| **cell != Portal::Unused)
                .count(),
        );
        for (index, cell) in self.cells.iter_mut().enumerate() {
            if available == 0 {
                break;
            }
            let (x, y) = FLOCK.flock_cells[index];
            if *cell == Portal::Unused
                && runtime.native_summon_cell_free(MovementLocalPosition {
                    x,
                    y,
                    floor: FLOCK.floor,
                })
                && project(map, index, true)
            {
                *cell = Portal::Open;
                available -= 1;
            }
        }
    }

    pub(super) fn resolve(&mut self, map: &BundleMap) -> [bool; 8] {
        std::array::from_fn(|i| {
            let cell = &mut self.cells[i];
            if *cell == Portal::Open && !project(map, i, false) {
                return false;
            }
            std::mem::take(cell) == Portal::Open
        })
    }
}

impl EncounterVisits {
    pub fn sync_reinforcement_portals(&mut self, map: &BundleMap, active: bool) {
        if active {
            self.reinforcement_portals = true;
        } else if self.reinforcement_portals {
            // A visit can already be gone on timeout, logout or generation change.
            self.reinforcement_portals = false;
            for i in 0..FLOCK.flock_cells.len() {
                self.reinforcement_portals |= !project(map, i, false);
            }
        }
    }
}

impl PendingCallbacks {
    pub fn step_on_reinforcement_portal(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        at: MovementLocalPosition,
        now: u64,
    ) {
        if at.floor != FLOCK.floor {
            return;
        }
        let Some(i) = FLOCK
            .flock_cells
            .iter()
            .position(|cell| *cell == (at.x, at.y))
        else {
            return;
        };
        let Ok(mut visits) = self.encounters.lock() else {
            return;
        };
        for pending in visits.returns.iter_mut() {
            let visit = &mut pending.visit;
            if visit.abandonment_scope == Some(runtime.encounter_owner_scope())
                && visit.participants.as_slice() == [(actor, session)]
                && let Some(attempt) = &mut visit.moonsnow
                && now < attempt.birds_due
                && runtime.moonsnow_first_life(attempt.boss)
                && attempt.wave.cells[i] == Portal::Open
                && project(map, i, false)
            {
                attempt.wave.cells[i] = Portal::Sealed;
                break;
            }
        }
    }
}
