//! Core part of `gameplay_transport::monster_plan`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::ai_think::plans::CreatureAnswer;
use crate::ai_think::plans::CreaturePlanner;
use crate::ai_think::plans::CreatureQuestion;
use crate::content::ActiveGeneration;
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::planned_path::PathWorld;
use crate::world_runtime::LocalObjectRuntime;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

/// Creatures of one batch without a setting: some tens of microseconds of work between yields.
const DEFAULT_BATCH: usize = 16;

/// More tasks than this gain nothing for the at most 768 questions of one set.
/// After this long a set of questions is given up.
const GIVE_UP: Duration = Duration::from_secs(1);

/// How monster plans are spread over the worker pool. Fixed for the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterPlanning {
    /// Creatures one task plans before it lets others run.
    pub batch: usize,
    /// Tasks of one Channel that plan at once; 1 plans everything on one task.
    pub tasks: usize,
}

impl Default for MonsterPlanning {
    /// Half the cores plan; the others stay free for turns, connections and storage.
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            batch: DEFAULT_BATCH,
            tasks: (cores / 2).clamp(1, Self::MOST_TASKS),
        }
    }
}

impl MonsterPlanning {
    /// The largest batch a node may ask for.
    pub const MOST_BATCH: usize = 1024;
    /// The most tasks of one Channel that plan at once.
    pub const MOST_TASKS: usize = 16;

    pub fn bounded(self) -> Self {
        Self {
            batch: self.batch.clamp(1, Self::MOST_BATCH),
            tasks: self.tasks.clamp(1, Self::MOST_TASKS),
        }
    }
}

pub static PLANNING: OnceLock<MonsterPlanning> = OnceLock::new();

/// The setting in force; the default when nothing set one.
pub fn planning_in_force() -> MonsterPlanning {
    *PLANNING.get_or_init(MonsterPlanning::default)
}

pub struct Flight {
    planner: CreaturePlanner,
    batches: Mutex<Vec<Vec<CreatureQuestion>>>,
    answers: Mutex<Vec<CreatureAnswer>>,
    pub running: AtomicUsize,
}

/// Counts a task out however it ends.
pub struct Leaves(pub Arc<Flight>);

impl Drop for Leaves {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Flight {
    fn next_batch(&self) -> Option<Vec<CreatureQuestion>> {
        self.batches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
    }

    async fn work(leaves: Leaves) {
        let flight = &leaves.0;
        while let Some(batch) = flight.next_batch() {
            let answers = flight.planner.answer(batch);
            flight
                .answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(answers);
            tokio::task::yield_now().await;
        }
    }
}

/// One Channel's plans. Off until its owner loop runs: a turn that is driven by hand has nobody
/// to come back for an answer and works everything out itself.
#[derive(Default)]
pub struct MonsterPlans {
    pub live: bool,
    pub planning: Option<MonsterPlanning>,
    /// The Channel's room in a form tasks can hold, copied once per content.
    room: Option<Arc<QualifiedNativeEntryRoom>>,
    flight: Option<(Instant, Arc<Flight>)>,
}

impl MonsterPlans {
    pub fn go_live(&mut self) {
        self.live = true;
    }

    /// Whether the owner loop runs this Channel.
    pub const fn is_live(&self) -> bool {
        self.live
    }

    /// The shared map facts of a turn from memory; `None` keeps the turn's own work.
    pub fn world(
        &mut self,
        generation: Option<&ActiveGeneration>,
        runtime: &ChannelRuntimeV1,
        objects: &LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        facts: Option<&Arc<MonsterTurnFacts>>,
    ) -> Option<PathWorld> {
        if !self.live {
            return None;
        }
        let facts = Arc::clone(facts?);
        let content = generation?.shared_native_gameplay()?;
        let held = match self.room.take() {
            Some(held)
                if held.map_revision_digest() == room.map_revision_digest()
                    && held.movement_cells().scope() == room.movement_cells().scope() =>
            {
                held
            }
            _ => Arc::new(room.clone()),
        };
        self.room = Some(Arc::clone(&held));
        PathWorld::new(runtime, objects, facts, held, content)
    }

    /// The answers of a finished set. Gives up one that is overdue.
    pub fn take(&mut self) -> Option<Vec<CreatureAnswer>> {
        let (started, flight) = self.flight.as_ref()?;
        if flight.running.load(Ordering::Acquire) > 0 {
            if started.elapsed() >= GIVE_UP {
                flight
                    .batches
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
                self.flight = None;
            }
            return None;
        }
        let answers = std::mem::take(
            &mut *flight
                .answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.flight = None;
        Some(answers)
    }

    /// Whether a new set may be asked.
    pub fn idle(&self) -> bool {
        self.flight.is_none()
    }

    /// Hands one set to the worker pool. Does nothing while another is out.
    pub fn launch(&mut self, planner: CreaturePlanner, mut questions: Vec<CreatureQuestion>) {
        if !self.idle() || questions.is_empty() {
            return;
        }
        let planning = *self.planning.get_or_insert_with(planning_in_force);
        // Neighbours read the same tiles.
        questions.sort_by_key(CreatureQuestion::area);
        let mut batches = Vec::with_capacity(questions.len().div_ceil(planning.batch));
        let mut questions = questions.into_iter().peekable();
        while questions.peek().is_some() {
            batches.push(questions.by_ref().take(planning.batch).collect());
        }
        let tasks = planning.tasks.min(batches.len());
        let flight = Arc::new(Flight {
            planner,
            batches: Mutex::new(batches),
            answers: Mutex::default(),
            running: AtomicUsize::new(tasks),
        });
        for _ in 0..tasks {
            // The set, not the handle, tells when the task ended.
            drop(oteryn_task_supervisor::spawn_lifecycle_supervised(
                "monster_plan",
                None,
                Flight::work(Leaves(Arc::clone(&flight))),
            ));
        }
        self.flight = Some((Instant::now(), flight));
    }

    /// The set that is out, to wait for without the guard of this owner.
    #[cfg(any(test, feature = "test-support"))]
    pub fn out(&self) -> Option<PlansOut> {
        self.flight
            .as_ref()
            .map(|(_, flight)| PlansOut(Arc::clone(flight)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn plan_with(&mut self, planning: MonsterPlanning) {
        self.live = true;
        self.planning = Some(planning.bounded());
    }
}

impl std::fmt::Debug for MonsterPlans {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MonsterPlans")
            .field("live", &self.live)
            .field("out", &self.flight.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct PlansOut(pub Arc<Flight>);

#[cfg(any(test, feature = "test-support"))]
impl PlansOut {
    pub async fn answered(self) {
        while self.0.running.load(std::sync::atomic::Ordering::Acquire) > 0 {
            tokio::task::yield_now().await;
        }
    }
}
