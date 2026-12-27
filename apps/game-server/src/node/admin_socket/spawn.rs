//! ADM-G13 creature placement on the Channel's active map and actor owner.
use super::{Scope, read_error, refused, write_error};
use crate::content::{
    CollisionClass, LogicalCell, NativeEntryMovementCells,
    native_cell_lookup::NativeMovementCollisionIndex,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::spell_item_transaction::{SpellItemError, empty_operator_spawn_tiles};
use crate::durability::{CheckoutOutcome, DurabilityError, DurabilityRoot};
use crate::foundation::CarrierError;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, RuntimeScopeRefV1};
use crate::map::{boot::BundleCollisionIndexExt, overlay::TilePos, view::MapFacts};
use crate::node::{config::AdminConfig, raid_scheduler::RaidScheduler, uuid_bytes, uuid_text};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{
    ErrorCode as E, NodeAdminReply as Reply, NodeReceipt, NodeResult, Operation, Preview, Request,
    adm_g13::{CreatureSpawnParams, CreatureSpawnResult, SpawnPosition},
};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_durability::admin_effects::{Attempt, AuthorityError, authorize_effect};
use oteryn_gameplay_entities::EncounterSpawnError;
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, PgTransaction};
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Clone, Copy)]
pub(in crate::node) struct Context<'a> {
    root: &'a DurabilityRoot,
    node: &'a NodeIncarnationProof,
    runtime: &'a Mutex<ChannelRuntimeV1>,
    movement: &'a NativeEntryMovementCells,
    scope: RuntimeScopeRefV1,
    generation: u64,
    reset_epoch: u64,
    bundle: [u8; 32],
    allowlist: &'a [String],
}

impl<'a> Context<'a> {
    pub(in crate::node) fn from_config(
        scheduler: &RaidScheduler<'a, '_, '_>,
        config: Option<&'a AdminConfig>,
    ) -> Option<Self> {
        let config = config.filter(|admin| !admin.creature_spawn_allowlist.is_empty())?;
        scheduler.map?;
        Some(Self {
            root: scheduler.root,
            node: scheduler.node,
            runtime: scheduler.runtime,
            movement: scheduler.movement_cells,
            scope: RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel),
            generation: scheduler.generation,
            reset_epoch: scheduler.reset_epoch,
            bundle: scheduler.bundle_digest?,
            allowlist: &config.creature_spawn_allowlist,
        })
    }
}

pub(super) async fn place(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: CreatureSpawnParams,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if attempt == Attempt::ConflictRecorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    let context = scope
        .spawn
        .as_ref()
        .ok_or_else(|| refused(E::AdmForbidden))?;
    let key = params.creature_key.as_str();
    if attempt != Attempt::Registered
        || request.actor.permission != Operation::WorldSpawnCreature.permission()
        || !context.allowlist.iter().any(|allowed| allowed == key)
    {
        return Err(refused(E::AdmForbidden));
    }
    if request
        .reason
        .as_ref()
        .and_then(|reason| reason.ticket_ref.as_deref())
        .is_none_or(|ticket| ticket.trim().is_empty())
    {
        return Err(refused(E::AdmControlMissing));
    }
    if params.channel_id.as_str() != scope.channel {
        let present: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments
              WHERE scope_kind=1 AND world_id=$1::text::uuid AND channel_id=$2::text::uuid)",
        )
        .bind(&scope.world)
        .bind(params.channel_id.as_str())
        .fetch_one(&mut **tx)
        .await
        .map_err(read_error)?;
        return Err(refused(if present {
            E::AdmTargetUnavailable
        } else {
            E::AdmTargetNotFound
        }));
    }
    if URL_SAFE_NO_PAD.encode(context.bundle) != params.expected_bundle_digest.as_str() {
        return Err(refused(E::AdmPreconditionFailed));
    }
    current_bundle(tx, context, &scope.world).await?;
    authorize_effect(
        tx,
        request_json,
        &[json!({
            "world_id": scope.world, "channel_id": scope.channel,
            "node_id":null, "character_id":null, "account_ref":null,
        })],
    )
    .await
    .map_err(|error| match error {
        AuthorityError::Forbidden => refused(E::AdmForbidden),
        AuthorityError::Expired => refused(E::AdmExpired),
        AuthorityError::Database(error) => read_error(error),
    })?;
    let candidates: Vec<_> = positions(params.position)
        .filter(|at| admits(context.movement, *at))
        .collect();
    let addresses = candidates.iter().copied().map(address).collect::<Vec<_>>();
    let unoccupied = empty_operator_spawn_tiles(
        tx,
        context.node,
        context.scope,
        context.generation,
        &addresses,
    )
    .await
    .map_err(|error| match error {
        SpellItemError::Database(error) => read_error(error),
        SpellItemError::Rejected(_) => refused(E::AdmTargetUnavailable),
        _ => Reply::ReadFailed,
    })?;
    let id = uuid_bytes(&request.admin_operation_id).ok_or_else(|| refused(E::AdmInvalidParams))?;
    let placed = {
        let mut runtime = context
            .runtime
            .try_lock()
            .map_err(|_| refused(E::AdmBusy))?;
        if runtime.binding().runtime_scope() != context.scope
            || runtime.binding().scope_generation().get() != context.generation
            || runtime.owner_fence().is_err()
        {
            return Err(refused(E::AdmTargetUnavailable));
        }
        let count = usize::from(params.count.get());
        let positions = candidates
            .into_iter()
            .filter(|at| {
                unoccupied.contains(&address(*at))
                    && runtime.native_summon_cell_free(*at)
                    && admits(context.movement, *at)
            })
            .take(count)
            .collect::<Vec<_>>();
        if positions.len() != count {
            return Err(refused(E::AdmPreconditionFailed));
        }
        runtime
            .reserve_operator_spawn(id, key, &positions)
            .map_err(spawn_error)?
    };
    let placed = placed.iter().map(|member| json!({
        "x":member.at.x, "y":member.at.y, "z":member.at.floor,
        "actor_id":member.actor.actor_local_id(), "actor_generation":member.actor.actor_local_generation().to_string(),
    })).collect::<Vec<_>>();
    sqlx::query(
        "INSERT INTO game_adm_creature_placements
         (spawn_id,world_id,channel_id,generation,creature_key,positions)
         VALUES ($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::numeric,$5,$6)",
    )
    .bind(&request.admin_operation_id)
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(context.generation.to_string())
    .bind(key)
    .bind(sqlx::types::Json(placed))
    .execute(&mut **tx)
    .await
    .map_err(write_error)?;
    Ok((
        NodeResult::WorldSpawnCreature(CreatureSpawnResult {
            spawn_id: request
                .admin_operation_id
                .clone()
                .try_into()
                .map_err(|_| refused(E::AdmInvalidParams))?,
            count: params.count,
        }),
        None,
    ))
}

async fn current_bundle(
    tx: &mut PgConnection,
    context: &Context<'_>,
    world: &str,
) -> Result<(), Reply> {
    let current: bool = sqlx::query_scalar(
        "SELECT game_world_reset_map_epoch_current($1::text::uuid,$2::text::numeric)
         AND EXISTS (SELECT 1 FROM game_world_reset_active a JOIN game_world_reset_epochs e
            USING (world_id,reset_epoch) WHERE a.world_id=$1::text::uuid
            AND a.reset_epoch=$2::text::numeric AND e.target_digest=$3)",
    )
    .bind(world)
    .bind(context.reset_epoch.to_string())
    .bind(context.bundle.as_slice())
    .fetch_one(tx)
    .await
    .map_err(read_error)?;
    if !current {
        return Err(refused(E::AdmPreconditionFailed));
    }
    Ok(())
}

fn spawn_error(error: EncounterSpawnError) -> Reply {
    match error {
        EncounterSpawnError::Native(CarrierError::PlanConflict) => refused(E::AdmBusy),
        EncounterSpawnError::Native(CarrierError::CapacityExceeded) => refused(E::AdmLimitExceeded),
        EncounterSpawnError::Native(CarrierError::InvalidCreatureTarget) => {
            refused(E::AdmTargetNotFound)
        }
        _ => refused(E::AdmPreconditionFailed),
    }
}

fn positions(anchor: SpawnPosition) -> impl Iterator<Item = MovementLocalPosition> {
    (0_i32..=2).flat_map(move |radius| {
        (-radius..=radius).flat_map(move |dy| {
            (-radius..=radius).filter_map(move |dx| {
                (dx.abs().max(dy.abs()) == radius).then_some(())?;
                Some(MovementLocalPosition {
                    x: anchor.x.checked_add(dx)?,
                    y: anchor.y.checked_add(dy)?,
                    floor: anchor.z,
                })
            })
        })
    })
}

fn admits(movement: &NativeEntryMovementCells, at: MovementLocalPosition) -> bool {
    let NativeMovementCollisionIndex::Bundle(index) = movement.index() else {
        return false;
    };
    let (Ok(x), Ok(y), Ok(z)) = (
        u16::try_from(at.x),
        u16::try_from(at.y),
        i8::try_from(at.floor),
    ) else {
        return false;
    };
    let Some(floor) = z.checked_neg() else {
        return false;
    };
    if index.map().facts.house_tile(TilePos { x, y, floor }) {
        return false;
    }
    let cell = LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    };
    let Ok(tile) = movement.spell_tiles().lookup(movement.scope(), cell) else {
        return false;
    };
    let flags = tile.flags();
    tile.ground_present()
        && !flags.block_solid
        && !flags.floor_change
        && !flags.protection_zone
        && !crate::map::floor::is_teleport(movement, cell)
        && matches!(
            movement.index().lookup(movement.scope(), cell),
            Ok(CollisionClass::Walkable)
        )
}

fn address(at: MovementLocalPosition) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(10);
    bytes.extend_from_slice(&at.x.to_be_bytes());
    bytes.extend_from_slice(&at.y.to_be_bytes());
    bytes.extend_from_slice(&at.floor.to_be_bytes());
    bytes
}

pub(super) async fn publish(
    holder: &mut PgConnection,
    scope: &Scope<'_>,
    receipt: Box<NodeReceipt>,
) -> Reply {
    if let (NodeResult::WorldSpawnCreature(result), Some(context)) = (&receipt.result, &scope.spawn)
    {
        let Some(id) = uuid_bytes(result.spawn_id.as_str()) else {
            return Reply::ReadFailed;
        };
        // A Channel turn that does not come within the bound counts as pending.
        let pending = async || {
            tokio::time::timeout(RUNTIME_WAIT, context.runtime.lock())
                .await
                .map_or(true, |runtime| runtime.pending_operator_spawn() == Some(id))
        };
        if pending().await
            && !matches!(
                reconcile_on_connection(holder, context, id, RUNTIME_WAIT).await,
                Ok(true)
            )
            && pending().await
        {
            return Reply::IssuedUnknown;
        }
    }
    Reply::Completed { receipt }
}

/// Resolve a lost COMMIT or cancelled socket future. The shared ADM World
/// transaction lock separates a read proving rollback from an in-flight write.
async fn reconcile(context: &Context<'_>, id: [u8; 16]) -> Result<bool, Reply> {
    let mut holder = match context.root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Ok(false),
        // Without a holder nothing proves rollback or commit: every cause is an
        // ambiguous read. Exhaustive so a new cause is classified here.
        CheckoutOutcome::Failed(
            DurabilityError::AdmissionGameSessionLedgerExhausted
            | DurabilityError::SessionUseAuthorization(_)
            | DurabilityError::Unavailable
            | DurabilityError::Database(_)
            | DurabilityError::Migration(_)
            | DurabilityError::SchemaIncompatible(_)
            | DurabilityError::InvalidConfiguration
            | DurabilityError::RootNotReady
            | DurabilityError::HolderBusy(_)
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::CommitRejected
            | DurabilityError::CommitTransactionTimeout
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::RootTaskFailed
            | DurabilityError::InvalidStoredState,
        ) => return Err(Reply::ReadFailed),
    };
    reconcile_on_connection(&mut holder, context, id, RUNTIME_WAIT).await
}

async fn reconcile_on_connection(
    holder: &mut PgConnection,
    context: &Context<'_>,
    id: [u8; 16],
    wait: Duration,
) -> Result<bool, Reply> {
    let mut tx = holder.begin().await.map_err(read_error)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    let world = uuid_text(context.scope.world_id().as_bytes());
    let channel = context
        .scope
        .channel_id()
        .ok_or_else(|| refused(E::AdmTargetUnavailable))?;
    let scope = Scope {
        spawn: None,
        raid: None,
        world: world.clone(),
        channel: uuid_text(channel.as_bytes()),
        registration: context.node.fact(),
        generation: context.generation,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: None,
    };
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("admin-world:{world}"))
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
    if !locked {
        return Ok(false);
    }
    super::check_custody(&mut tx, &scope).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_adm_creature_placements p
            JOIN admin_node_receipts r ON r.operation_id=p.spawn_id
            WHERE p.spawn_id=$1::text::uuid AND p.world_id=$2::text::uuid AND
                  p.channel_id=$3::text::uuid AND p.generation=$4::text::numeric)",
    )
    .bind(uuid_text(&id))
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(context.generation.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    let outcome = finish_under_fence(&mut tx, context, &scope, id, exists, wait).await;
    // End the read-only transaction now rather than when a dropped one is
    // rolled back later; a failed rollback changes no runtime decision.
    drop(tx.rollback().await);
    outcome
}

/// Publication or release happens while this transaction still holds the
/// Channel custody fence and the World lock. The wait for the Channel turn is
/// bounded; the run loop retries a busy reconcile.
async fn finish_under_fence(
    tx: &mut PgConnection,
    context: &Context<'_>,
    scope: &Scope<'_>,
    id: [u8; 16],
    exists: bool,
    wait: Duration,
) -> Result<bool, Reply> {
    let mut runtime = tokio::time::timeout(wait, context.runtime.lock())
        .await
        .map_err(|_| refused(E::AdmBusy))?;
    // The fence must still be live under the Channel turn: a transaction the
    // server ended during the wait, or a moved assignment, decides nothing.
    super::check_custody(tx, scope).await?;
    runtime
        .finish_operator_spawn(id, exists)
        .map_err(|_| refused(E::AdmTargetUnavailable))?;
    Ok(exists)
}

const RUNTIME_WAIT: Duration = Duration::from_millis(500);

pub(in crate::node) async fn run(context: Option<Context<'_>>, stop: &CancellationToken) {
    let Some(context) = context else {
        stop.cancelled().await;
        return;
    };
    loop {
        let pending = context.runtime.lock().await.pending_operator_spawn();
        if let Some(id) = pending
            && let Err(error) = reconcile(&context, id).await
        {
            crate::node::serve::emit(
                crate::node::serve::PROCESS,
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Warn,
                    "node",
                    "adm_creature_spawn",
                )
                .field("state", oteryn_error_codes::FieldValue::Token("reconcile"))
                .field(
                    "error",
                    oteryn_error_codes::FieldValue::Owned(format!("{error:?}")),
                ),
            );
        }
        if crate::node::cancellation::first(
            tokio::time::sleep(Duration::from_millis(250)),
            stop.cancelled(),
        )
        .await
        .is_none()
        {
            return;
        }
    }
}

#[cfg(test)]
pub(crate) async fn dispatch_spawn_fixture(
    h: &crate::bestiary_postgres_harness::Harness,
    runtime: &Mutex<ChannelRuntimeV1>,
    movement: &NativeEntryMovementCells,
    bundle: [u8; 32],
    envelope: oteryn_admin_contracts::NodeAdminRequest,
) -> crate::bestiary_postgres_harness::TestResult<Reply> {
    let assignment = crate::bestiary_postgres_harness::scope()?;
    let channel = assignment.channel_id().ok_or("test channel missing")?;
    let allowlist = ["oteryn:creature.rat".into()];
    let scope = Scope {
        raid: None,
        spawn: Some(Context {
            root: &h.root,
            node: &h.node,
            runtime,
            movement,
            scope: assignment,
            generation: 1,
            reset_epoch: 1,
            bundle,
            allowlist: &allowlist,
        }),
        world: uuid_text(assignment.world_id().as_bytes()),
        channel: uuid_text(channel.as_bytes()),
        registration: h.node.fact(),
        generation: 1,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: None,
    };
    h.root.await_ready().await?;
    Ok(super::execute(&h.root, &scope, envelope).await)
}

/// Reserve one more actor under an already committed placement id, so a test
/// can hold a committed spawn pending in the runtime.
#[cfg(test)]
pub(crate) fn reserve_pending_spawn_fixture(
    runtime: &mut ChannelRuntimeV1,
    movement: &NativeEntryMovementCells,
    id: [u8; 16],
    creature: &str,
    anchor: SpawnPosition,
) -> Result<usize, EncounterSpawnError> {
    let at = positions(anchor)
        .filter(|at| runtime.native_summon_cell_free(*at) && admits(movement, *at))
        .take(1)
        .collect::<Vec<_>>();
    Ok(runtime.reserve_operator_spawn(id, creature, &at)?.len())
}

/// Run one reconcile pass of the spawn loop for `id`.
#[cfg(test)]
pub(crate) async fn reconcile_spawn_fixture(
    h: &crate::bestiary_postgres_harness::Harness,
    runtime: &Mutex<ChannelRuntimeV1>,
    movement: &NativeEntryMovementCells,
    bundle: [u8; 32],
    id: [u8; 16],
    wait: Duration,
) -> crate::bestiary_postgres_harness::TestResult<Result<bool, Reply>> {
    let allowlist = ["oteryn:creature.rat".into()];
    let context = Context {
        root: &h.root,
        node: &h.node,
        runtime,
        movement,
        scope: crate::bestiary_postgres_harness::scope()?,
        generation: 1,
        reset_epoch: 1,
        bundle,
        allowlist: &allowlist,
    };
    h.root.await_ready().await?;
    let mut holder = match h.root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        _ => return Err("spawn reconcile holder unavailable".into()),
    };
    Ok(reconcile_on_connection(&mut holder, &context, id, wait).await)
}
