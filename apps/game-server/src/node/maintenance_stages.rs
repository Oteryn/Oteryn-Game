//! Runs the authorized stages of admitted `world.maintenance.control` jobs (GPO-1). Off unless
//! `maintenance_stages_enabled` is set and the deployment granted the functions of migration 5247.
//!
//! Each stage commits its effect and its receipt in one transaction. A drain waits for the last
//! session and never ends one. A stage without an effect on this node is refused, and the job
//! stops at its last committed stage.
use super::world_admission::{AdmissionError, AdmissionFence, set_world_admission};
use crate::durability::{
    CheckoutOutcome, DurabilityRoot, runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::WorldId;
use oteryn_admin_contracts::{MaintenanceAction, WorldState, digest};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_durability::admin_effects::{
    EffectStageDecision, EffectStageExecution, begin_effect_stage, commit_effect_stage,
};
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, PgTransaction};
use std::time::Duration;

const PRECONDITION: &str = "ADM_PRECONDITION_FAILED";
const NO_EFFECT: &str = "ADM_UNKNOWN_OPERATION";
const INTERVAL: Duration = Duration::from_secs(5);

/// The node incarnation that runs the stages.
pub(crate) struct StageOwner<'a> {
    pub world: WorldId,
    pub node: &'a str,
    pub registration_revision: &'a str,
    pub build: &'a str,
}

#[derive(sqlx::FromRow)]
pub(crate) struct DueStage {
    stage_id: String,
    revision: i64,
    agent_id: String,
    owner_epoch: i64,
    operation: String,
    action: String,
    window_id: String,
    build_revision: String,
    readiness_ref: Option<String>,
    first_stage: bool,
    closed_revision: Option<String>,
    expired: bool,
    pub waiting: bool,
}

#[derive(sqlx::FromRow)]
struct Observed {
    window_open: bool,
    held: bool,
    ready: bool,
    readiness_current: bool,
    runtime_revision: Option<String>,
    owner_epoch: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StageStep {
    /// Nothing changed; a later pass tries again.
    Waiting,
    /// The transaction holds the stage's receipt. The caller commits it.
    Decided,
}

#[derive(Debug)]
pub(crate) enum StageError {
    Database(sqlx::Error),
    Admission(AdmissionError),
    /// A stored value or a digest this build does not understand.
    Invalid(&'static str),
}

impl From<sqlx::Error> for StageError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl StageError {
    /// What the log names.
    fn cause(&self) -> String {
        match self {
            Self::Invalid(what) => format!("invalid {what}"),
            Self::Database(_) | Self::Admission(_) => format!("{self:?}"),
        }
    }

    /// Another transaction holds a lock the stage needs.
    pub(crate) fn busy(&self) -> bool {
        let (Self::Database(error)
        | Self::Admission(AdmissionError::Read(error) | AdmissionError::Write(error))) = self
        else {
            return false;
        };
        error
            .as_database_error()
            .and_then(|error| error.code())
            .is_some_and(|code| code == "55P03")
    }
}

/// The World save of the `save` stage. A receipt needs proof that every position and every pending
/// durability write of the World reached the database, and the node has no save that proves it, so
/// there is no evidence to return. The save work replaces this one function.
const fn save_world() -> Option<Value> {
    None
}

pub(crate) async fn due_stages(
    connection: &mut PgConnection,
    world: &str,
    node: &str,
) -> Result<Vec<DueStage>, sqlx::Error> {
    sqlx::query_as(
        "SELECT * FROM public.game_maintenance_stages_due_v1($1::text::uuid,$2::text::uuid)",
    )
    .bind(world)
    .bind(node)
    .fetch_all(connection)
    .await
}

pub(crate) async fn run_stage(
    tx: &mut PgTransaction<'_>,
    owner: &StageOwner<'_>,
    due: &DueStage,
) -> Result<StageStep, StageError> {
    let kind = due
        .operation
        .strip_prefix("world.maintenance.")
        .ok_or(StageError::Invalid("stage operation"))?;
    let action: MaintenanceAction = serde_json::from_value(json!(due.action))
        .map_err(|_| StageError::Invalid("maintenance action"))?;
    let world = super::uuid_text(owner.world.as_bytes());
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut **tx)
        .await?;
    let mut fence = AdmissionFence::lock(tx).await?;
    let observed: Observed = sqlx::query_as(
        "SELECT * FROM public.game_maintenance_stage_observe_v1($1::text::uuid,$2::text::numeric)",
    )
    .bind(&due.stage_id)
    .bind(owner.registration_revision)
    .fetch_one(fence.connection())
    .await?;

    // An expired stage goes on to `begin`, which records that refusal itself.
    if !due.expired {
        let missing =
            if !observed.window_open || !observed.held || due.build_revision != owner.build {
                Some(PRECONDITION)
            } else {
                match kind {
                    "close_admission" => None,
                    "open_admission" | "verify_readiness" => {
                        let ready = observed.ready && observed.readiness_current;
                        (!ready).then_some(PRECONDITION)
                    }
                    "drain" => match population(fence.connection(), &world, due).await?.as_str() {
                        "empty" => None,
                        "sessions_pending" => return Ok(StageStep::Waiting),
                        _ => Some(PRECONDITION),
                    },
                    "save" if save_world().is_some() => None,
                    // The process transition belongs to the host supervisor, which has no
                    // delegation for a maintenance job.
                    _ => Some(NO_EFFECT),
                }
            };
        if let Some(code) = missing {
            return refuse(fence.connection(), due, code).await;
        }
    }

    let expected = if due.first_stage {
        digest(&[
            world.as_str(),
            due.window_id.as_str(),
            observed.runtime_revision.as_deref().unwrap_or_default(),
            observed.owner_epoch.as_deref().unwrap_or_default(),
            owner.build,
            due.operation.as_str(),
        ])
    } else {
        digest(&[
            world.as_str(),
            due.window_id.as_str(),
            owner.build,
            due.operation.as_str(),
        ])
    }
    .map_err(|_| StageError::Invalid("revision digest"))?;
    let execution = EffectStageExecution {
        stage_id: &due.stage_id,
        authorization_revision: due.revision,
        agent_id: &due.agent_id,
        owner_epoch: due.owner_epoch,
        operation: &due.operation,
        observed_revision_digest: &expected,
    };
    match begin_effect_stage(fence.connection(), &execution).await? {
        Some(EffectStageDecision::Authorized { .. }) => {}
        Some(EffectStageDecision::Refused { .. } | EffectStageDecision::Committed { .. }) => {
            return Ok(StageStep::Decided);
        }
        None => return Ok(StageStep::Waiting),
    }
    let result = match kind {
        "close_admission" => {
            let state = if action == MaintenanceAction::EnterMaintenance {
                WorldState::Maintenance
            } else {
                WorldState::Closed
            };
            move_admission(fence, owner.world, state, &due.stage_id).await?
        }
        "open_admission" => {
            move_admission(fence, owner.world, WorldState::Open, &due.stage_id).await?
        }
        "verify_readiness" => json!({"ready": true, "readiness_ref": due.readiness_ref}),
        "drain" => json!({"admission_revision": due.closed_revision, "sessions_remaining": 0}),
        "save" => save_world().ok_or(StageError::Invalid("save evidence"))?,
        _ => return Err(StageError::Invalid("stage effect")),
    };
    commit_effect_stage(tx, &execution, &result)
        .await?
        .ok_or(StageError::Invalid("stage authority ended"))?;
    Ok(StageStep::Decided)
}

/// Moves World admission and reports the revision that now holds. A World that already refuses
/// logins keeps its revision for a drain, so that earlier drain evidence stays current.
async fn move_admission(
    fence: AdmissionFence<'_, '_>,
    world: WorldId,
    state: WorldState,
    revision: &str,
) -> Result<Value, StageError> {
    let admission = fence
        .inspect(world, None, false)
        .await
        .map_err(StageError::Admission)?;
    let previous = admission.previous_state();
    let stays = previous == state || (state == WorldState::Closed && previous != WorldState::Open);
    if stays {
        let kept = admission.previous_revision().unwrap_or("0").to_owned();
        return Ok(json!({"state": previous, "admission_revision": kept}));
    }
    set_world_admission(admission, state, revision)
        .await
        .map_err(StageError::Admission)?;
    Ok(json!({"state": state, "admission_revision": revision}))
}

async fn population(
    connection: &mut PgConnection,
    world: &str,
    due: &DueStage,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT public.game_lock_world_drain_population_v1($1::text::uuid,$2::text::uuid)",
    )
    .bind(world)
    .bind(due.closed_revision.as_deref())
    .fetch_one(connection)
    .await
}

async fn refuse(
    connection: &mut PgConnection,
    due: &DueStage,
    code: &str,
) -> Result<StageStep, StageError> {
    let closed: bool = sqlx::query_scalar(
        "SELECT public.game_maintenance_refuse_stage_v1($1::text::uuid,$2,$3,$4,$5)",
    )
    .bind(&due.stage_id)
    .bind(due.revision)
    .bind(&due.agent_id)
    .bind(due.owner_epoch)
    .bind(code)
    .fetch_one(connection)
    .await?;
    Ok(if closed {
        StageStep::Decided
    } else {
        StageStep::Waiting
    })
}

/// One pass over the due stages, each in its own transaction. A failed one does not stop the rest.
async fn pass(root: &DurabilityRoot, owner: &StageOwner<'_>) -> Result<(), StageError> {
    let CheckoutOutcome::Acquired(mut holder) = root.checkout_ready().checkout_outcome() else {
        return Ok(());
    };
    let world = super::uuid_text(owner.world.as_bytes());
    let mut failed = Ok(());
    for due in due_stages(&mut holder, &world, owner.node).await? {
        if due.waiting {
            continue;
        }
        let mut tx = holder.begin().await?;
        match run_stage(&mut tx, owner, &due).await {
            Ok(StageStep::Decided) => {
                if let Err(error) = tx.commit().await {
                    failed = Err(error.into());
                }
            }
            Ok(StageStep::Waiting) => tx.rollback().await?,
            Err(error) => {
                tx.rollback().await?;
                if !error.busy() {
                    failed = Err(error);
                }
            }
        }
    }
    failed
}

pub(super) async fn run(
    enabled: bool,
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    world: WorldId,
    stop: &CancellationToken,
) {
    if !enabled {
        stop.cancelled().await;
        return;
    }
    let fact = node.fact();
    let node = super::uuid_text(fact.node_id().as_bytes());
    let registration_revision = fact.registration_revision().to_string();
    let build = oteryn_error_codes::build_id(env!("CARGO_PKG_VERSION"));
    let owner = StageOwner {
        world,
        node: &node,
        registration_revision: &registration_revision,
        build: &build,
    };
    loop {
        match super::cancellation::first(pass(root, &owner), stop.cancelled()).await {
            None => return,
            Some(Ok(())) => {}
            Some(Err(error)) => super::serve::emit(
                super::serve::PROCESS,
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Warn,
                    "node",
                    "maintenance_stage",
                )
                .field("state", oteryn_error_codes::FieldValue::Token("retry"))
                .field(
                    "error",
                    oteryn_error_codes::FieldValue::Owned(error.cause()),
                ),
            ),
        }
        if super::cancellation::first(tokio::time::sleep(INTERVAL), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}
