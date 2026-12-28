//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod bak_preparation;
pub mod footprints;
pub mod massive;
pub mod portals;
pub mod step;

use super::*;
use oteryn_gameplay_encounters::bosses::rotten_blood::bakragore_think as bak;
use oteryn_gameplay_encounters::bosses::rotten_blood::chagorz_think as chag;
use oteryn_gameplay_encounters::bosses::rotten_blood::vemiath_think as vem;
use oteryn_gameplay_entities::carrier::rotten_blood::RottenBloodIconSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueKind {
    Effects,
    Massive,
    PortalCycle,
    PortalItem,
    Footprint,
    BakFirstThink,
}

#[derive(Debug, Clone)]
pub enum Engine {
    Vemiath {
        think: vem::VemiathThinkOwner,
        agony: chag::AgonyStacks,
    },
    Chagorz(chag::ChagorzThinkOwner),
    Bakragore {
        think: bak::BakragoreThinkOwner,
        agony: chag::AgonyStacks,
    },
}

#[derive(Debug)]
pub struct AdvancedBoss {
    pub actor: ExactActorRef,
    pub key: String,
    pub source: Arc<RottenBloodSpawnSource>,
    pub last: Option<u64>,
    pub engine: Engine,
    pub players: Vec<(ExactActorRef, GameSessionId, u64)>,
    pub next_player: u64,
    pub teleport: chag::TeleportCycle,
    pub essence_count: Option<u8>,
    pub portal_source: Arc<crate::durability::creature_source_items::RottenPortalSource>,
    pub portal_ordinal: u64,
    pub paused: bool,
}

#[derive(Debug, Clone)]
pub enum AdvancedEffect {
    Spawn {
        source: Arc<RottenBloodSpawnSource>,
        parent: ExactActorRef,
        sequence: u64,
        ordinal: u64,
        key: &'static str,
        around: RoomPosition,
        offset: u8,
        close: bool,
    },
    Icon {
        source: Arc<RottenBloodIconSource>,
        actor: ExactActorRef,
        session: GameSessionId,
        count: u8,
    },
    Damage {
        source: Arc<RottenBloodIconSource>,
        boss: ExactActorRef,
        actor: ExactActorRef,
        session: GameSessionId,
        amount: u32,
    },
    Transform {
        at: RoomPosition,
        from: u16,
        to: u16,
    },
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
pub struct AgonyCommit {
    pub actor: ExactActorRef,
    pub before: u32,
    pub after: u32,
    pub amount: u32,
}

#[derive(Debug, Default)]
pub struct AdvancedCallbacks {
    pub bosses: Vec<AdvancedBoss>,
    pub pending: VecDeque<(u64, AdvancedEffect)>,
    pub pending_due: Option<u64>,
    pub portals: Vec<portals::Pending>,
    pub active_portals: Vec<Arc<crate::durability::creature_source_items::RottenPortalCallback>>,
    pub steps: Vec<step::PendingStep>,
    pub massive: Vec<massive::Pending>,
    pub paused_centres: Vec<RoomPosition>,
    pub footprints: Vec<footprints::Pending>,
    pub first_think: Option<bak_preparation::Pending>,
    #[cfg(any(test, feature = "test-support"))]
    pub commits: Vec<AgonyCommit>,
    #[cfg(any(test, feature = "test-support"))]
    pub massive_commits: Vec<(ExactActorRef, u8, u32, u32, u32)>,
}

impl AdvancedCallbacks {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn portal_clock_for_test(&self, actor: ExactActorRef) -> Option<PortalClockForTest> {
        let boss = self.bosses.iter().find(|boss| boss.actor == actor)?;
        Some(PortalClockForTest {
            cycle_due: boss
                .teleport
                .next_at_ms()
                .and_then(|due| due.checked_mul(1000)),
            think_sequence: boss.last,
            callbacks: self
                .portals
                .iter()
                .map(|pending| {
                    (
                        pending.original_due,
                        pending.callback.due_us(),
                        pending.callback.is_create(),
                    )
                })
                .collect(),
        })
    }
    pub fn next_source_due(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<(u64, DueKind)>, ()> {
        let movement = runtime.pending_rotten_movement(1).map_err(|_| ())?;
        Ok(self
            .pending
            .front()
            .map(|(due, _)| (*due, DueKind::Effects))
            .into_iter()
            .chain(
                self.massive
                    .iter()
                    .map(|pending| (pending.due_us, DueKind::Massive)),
            )
            .chain(
                self.portals
                    .iter()
                    .map(|pending| (pending.original_due, DueKind::PortalItem)),
            )
            .chain(
                self.footprints
                    .iter()
                    .map(|pending| (pending.due_us(), DueKind::Footprint)),
            )
            .chain(
                movement
                    .first()
                    .map(|pending| (pending.observed_us(), DueKind::Footprint)),
            )
            .chain(
                self.first_think
                    .as_ref()
                    .map(|pending| (pending.started_us, DueKind::BakFirstThink)),
            )
            .chain(self.bosses.iter().filter_map(|boss| {
                boss.teleport
                    .next_at_ms()
                    .and_then(|due| due.checked_mul(1000))
                    .map(|due| (due, DueKind::PortalCycle))
            }))
            .min_by_key(|(due, _)| *due))
    }
    pub(super) fn pending_for_player(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.first_think.is_some()
            || self.footprints.iter().any(footprints::Pending::blocking)
            || step::pending_for(&self.steps, actor, session)
    }
    pub fn critical_scope_pending(&self) -> bool {
        self.footprints.iter().any(footprints::Pending::blocking)
            || !self.steps.is_empty()
            || self
                .first_think
                .as_ref()
                .is_some_and(|pending| !pending.resolved)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn massive_commit_for_test(
        &self,
        actor: ExactActorRef,
        phase: u8,
    ) -> Option<(u32, u32, u32)> {
        self.massive_commits
            .iter()
            .rev()
            .find_map(|(target, stage, amount, before, after)| {
                (*target == actor && *stage == phase).then_some((*amount, *before, *after))
            })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn massive_state_for_test(
        &self,
        centre: RoomPosition,
        actor: ExactActorRef,
    ) -> super::MassiveStateForTest {
        let mut deadlines: Vec<_> = self
            .massive
            .iter()
            .filter(|pending| pending.centre == centre)
            .map(|pending| (pending.phase, pending.due_us))
            .collect();
        deadlines.sort_unstable();
        super::MassiveStateForTest {
            deadlines,
            paused: self.paused_centres.contains(&centre),
            commits: self
                .massive_commits
                .iter()
                .filter(|(target, ..)| *target == actor)
                .count(),
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn source_state_for_test(&self) -> Vec<(String, Option<u64>, Option<u8>)> {
        self.bosses
            .iter()
            .map(|b| (b.key.clone(), b.last, b.essence_count))
            .collect()
    }
    pub fn next_due_time(&self) -> Option<u64> {
        self.pending_due
            .into_iter()
            .chain(self.portals.iter().map(|p| p.callback.due_us()))
            .chain(self.footprints.iter().map(|p| p.due_us()))
            .chain(self.massive.iter().map(|pending| pending.due_us))
            .chain(self.first_think.as_ref().map(|pending| pending.started_us))
            .chain(
                self.bosses
                    .iter()
                    .filter_map(|b| b.teleport.next_at_ms().map(|t| t.saturating_mul(1000))),
            )
            .min()
    }
    pub(super) fn actual_bakragore_essence_count(&self, target: ExactActorRef) -> Result<u8, ()> {
        if self
            .first_think
            .as_ref()
            .is_some_and(|pending| pending.occurrence.actor == target)
        {
            return Err(());
        }
        let Some(boss) = self
            .bosses
            .iter()
            .find(|boss| boss.actor == target && boss.key == bak::BAKRAGORE_KEY)
        else {
            // No source FIRST Think ran: storage88888 is still unset. Entry or
            // a later global flame read must not invent a count for this death.
            return Ok(0);
        };
        boss.essence_count.filter(|count| *count <= 4).ok_or(())
    }

    pub(super) fn reset_mechanics_death_flags(&mut self, key: &str) -> Result<(), ()> {
        if !matches!(
            key,
            vem::VEMIATH_KEY | chag::CHAGORZ_KEY | bak::BAKRAGORE_KEY
        ) {
            return Err(());
        }
        // The source resets both named pause flags. Its GlobalRottenBloodStates
        // cleanup is distinct from each monster file's local bossStates timer:
        // preserve the local90s cycle, physical portals and retained callback tails.
        massive::set_paused(self, center(key), false);
        Ok(())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn agony_commit(&self, actor: ExactActorRef) -> Option<AgonyCommit> {
        self.commits
            .iter()
            .rev()
            .find(|c| c.actor == actor)
            .copied()
    }
}

pub fn center(key: &str) -> RoomPosition {
    match key {
        vem::VEMIATH_KEY => vem::VEMIATH_ROOM_CENTRE,
        chag::CHAGORZ_KEY => chag::CHAGORZ_ROOM_CENTRE,
        _ => bak::BAKRAGORE_ROOM_CENTRE,
    }
}

#[cfg(any(test, feature = "test-support"))]
impl super::RottenBloodCallbacks {
    pub fn portal_diagnostics_for_test(&self, runtime: &ChannelRuntimeV1) -> Vec<String> {
        let a = &self.advanced;
        let mut rows = vec![format!(
            "pending_effects={} pending_due={:?} portal_queue={} active_portals={} steps={} first_think={}",
            a.pending.len(),
            a.pending_due,
            a.portals.len(),
            a.active_portals.len(),
            a.steps.len(),
            a.first_think.is_some()
        )];
        for boss in &a.bosses {
            rows.push(format!(
                "boss={:?} key={} last={:?} deadline_ms={:?} paused={} current={:?}",
                boss.actor,
                boss.key,
                boss.last,
                boss.teleport.next_at_ms(),
                boss.paused,
                runtime
                    .companion_snapshot(boss.actor)
                    .map(|s| (s.health, s.position))
            ));
        }
        if let Ok(census) = runtime.positioned_actor_census() {
            for (actor, position, session) in census {
                if session.is_some() {
                    continue;
                }
                if let Ok(s) = runtime.companion_snapshot(actor) {
                    rows.push(format!(
                        "native={:?} key={} health={} at={:?}",
                        actor,
                        s.state.policy.definition_key,
                        s.health,
                        position.position()
                    ));
                }
            }
        }
        rows
    }
}
