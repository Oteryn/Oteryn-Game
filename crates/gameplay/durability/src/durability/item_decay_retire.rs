//! DUR-03 `DECAY_RETIRE` of a decayed corpse (child D3-6; decision
//! `D3-CORPSE-CONTAINER-LOOT-WINDOW-DECAY-V1` §4.6/§4.7, D135/D136; DUR-03
//! §39.1/§39.4).
//!
//! A rat corpse decays at the durable absolute deadline
//! `materialized_at + 60 s` of its own `CORPSE_MATERIALIZATION` MINT receipt
//! (never `occurred_at`). Summer corpses first transform through the existing
//! durable Item chain owner; their terminal deadline is materialization + 670 s.
//! Decay retires every live entry of its container and
//! then the corpse itself; nothing drops to Ground. It is N+1 separate
//! one-item logical transactions, never one multi-item transaction: one step
//! per live entry, then one step for the corpse, admitted only once no live
//! entry remains under it. Each step fits the default `DUR03-RL-01`/`-RL-06`
//! one-item shape and commits its own admitted `CorpseDecay` audit event.
//!
//! Lifecycle of one step, keyed by the retired `ItemInstanceId` (one retire
//! per item, forever — the corpse's step is thereby keyed by its unique
//! `CORPSE_MATERIALIZATION` receipt):
//! 1. [`DurabilityRoot::freeze_decay_retire`] checks the current owner fence
//!    and that the step is admissible now (deadline reached by the database
//!    clock, the item live in its corpse location, and for the corpse step
//!    no live entry left), then reserves TransactionId, EventId, the trusted
//!    timestamp, the exact event bytes and a zero DUR03-RL-08 budget under
//!    that fence's ownership generation, in its own transaction. A refusal
//!    writes nothing. A later generation (restart, handoff) reserves afresh:
//!    the former generation can no longer commit, so at most one receipt per
//!    item can ever exist.
//! 2. [`DurabilityRoot::commit_decay_retire`] re-checks the fence and the
//!    admission under the retired item's row lock and commits the item's
//!    retirement, its location removal, the receipt and the audit event
//!    together; the migration 0015 deferred guard re-proves the deadline with
//!    `clock_timestamp()` at commit, so the decay is never early.
//! 3. [`DurabilityRoot::reconcile_decay_retire`] reads the receipt after an
//!    unknown outcome.
//!
//! There is no in-memory progress state. [`DurabilityRoot::read_corpse_decay_schedule`]
//! is the Ground-only, `lifecycle = 1`-filtered recovery query: every live
//! corpse of a scope with its deadline, so a new owner reschedules exactly
//! the corpses still on Ground — a partly drained corpse looks like a fresh
//! one — and [`DurabilityRoot::retire_decayed_corpse`] issues the remaining
//! steps from durable state alone. An entry picked up before decay reaches it
//! is no longer in the corpse and is never retired a second time.

use super::character_authority::{
    ReconciledCharacterAuthority, SERVER_BUILD_ID, assert_recovery_fence,
};
use super::db::{
    begin_semantic_transaction, begin_type2_transaction, commit_semantic_transaction,
    lock_admission_relations,
};
use super::item_decay_retire_audit::{
    self as audit, DecayRetireEventIdentity, OneItemCorpseDecayV1, OneItemDecayRetireV1,
};
use super::item_mint::{CORPSE_MATERIALIZATION_PURPOSE_KEY, uuid_text};
use super::item_mint_audit::{
    self as mint_audit, AuditError, ITEM_LIFECYCLE_LIVE, OneItemGroundV1, OneItemStateV1,
    OneItemTypedDefinitionRevisionV1, RL08_RETRY_WORK_UNITS_MAX, SelectedType2Tuple, check_uuid_v7,
};
use super::item_transfer_audit::{ITEM_LIFECYCLE_RETIRED, OneItemCorpseSourceV1};
use super::runtime_scope_assignment::{
    NodeIncarnationProof, assignment_scope_key, prove_current_incarnation,
};
use super::spell_owner_commit::SpellLanePermit;
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::foundation::{ChannelId, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
use sha2::{Digest, Sha256};
use sqlx::Row;

mod activity_retirement;
pub use activity_retirement::ActivityGroundRetirement;
pub(super) mod arena_reset;
mod world_reset_cause;
use world_reset_cause::RetireCause;

type Result<T> = std::result::Result<T, DecayRetireError>;
type Pass<T> = std::result::Result<std::result::Result<T, DecayRetireError>, DurabilityError>;
const EVENT_TYPE_ID: i64 = mint_audit::EVENT_TYPE_ID as i64;

/// D135 (`decay_at = materialized_at + 60 s`) and `COMBAT01-CORPSES-PER-SCOPE`
/// (the recovery query never returns more live corpses than one scope may
/// hold) are the owner timer's own decay-family values.
pub use crate::foundation::owner_timer::{COMBAT01_CORPSES_PER_SCOPE, CORPSE_DECAY_AFTER_MS};
/// So many bodies of players the schedule of a scope reads beside the limits of the others. They
/// have none: 500 players would have to die twice within the hour that a body lies.
const PLAYER_CORPSES_ON_PAGE: i64 = 1_024;
/// A player's body (i4240) keeps its items through three source stages of 20 minutes each
/// (Crystal 201189f8 items.xml:13237,13243,13248; migration 5219).
pub const PLAYER_CORPSE_DECAY_AFTER_MS: i64 = 3 * 1_200_000;

/// The durable decay deadline of `materialized_at`, or `None` on overflow.
#[must_use]
pub const fn corpse_decay_at_unix_ms(materialized_at_unix_ms: i64) -> Option<i64> {
    materialized_at_unix_ms.checked_add(CORPSE_DECAY_AFTER_MS)
}

/// The current owner authority of the corpse's scope, supplied by the Channel
/// owner that drains the decay timer. It may be a later generation than the
/// corpse's own (a restart or handoff resumes decay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorpseDecayFence {
    pub runtime_scope: RuntimeScopeRefV1,
    pub scope_ownership_generation: ScopeOwnershipGeneration,
}

/// One of the N+1 steps: `item_instance_id` is a live entry of the corpse,
/// or the corpse itself for its final step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecayRetireStep {
    pub corpse_item_instance_id: [u8; 16],
    pub item_instance_id: [u8; 16],
    cause: RetireCause,
}

impl DecayRetireStep {
    /// The final step: the now-empty corpse itself.
    #[must_use]
    pub const fn corpse(corpse_item_instance_id: [u8; 16]) -> Self {
        Self {
            corpse_item_instance_id,
            item_instance_id: corpse_item_instance_id,
            cause: RetireCause::CorpseDecay,
        }
    }

    /// One live entry of the corpse's container.
    #[must_use]
    pub const fn entry(corpse_item_instance_id: [u8; 16], item_instance_id: [u8; 16]) -> Self {
        Self {
            corpse_item_instance_id,
            item_instance_id,
            cause: RetireCause::CorpseDecay,
        }
    }

    #[must_use]
    pub fn is_corpse_step(&self) -> bool {
        self.item_instance_id == self.corpse_item_instance_id
    }
}

/// One live corpse of a scope and its durable decay deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseDecayDeadline {
    pub corpse_item_instance_id: [u8; 16],
    pub definition: super::item_mint::TypedDefinitionRef,
    pub materialized_at_unix_ms: i64,
    /// None is a source chain without a terminal removal deadline.
    pub decay_at_unix_ms: Option<i64>,
    /// Ground relocation uses the Item loop's map coordinates.
    pub loop_ground_spatial_position: Option<Vec<u8>>,
    native_corpse_custody: bool,
}

impl CorpseDecayDeadline {
    /// Channel rat custody retains native coordinates. Ordinary drops store the loop floor.
    pub fn relocated_position(&self) -> Option<crate::foundation::MovementLocalPosition> {
        let cell = super::spell_items_abi::decode_ground_cell(
            self.loop_ground_spatial_position.as_deref()?,
        )
        .ok()?;
        let floor = i16::try_from(cell.z).ok()?;
        let floor = if self.native_corpse_custody
            && super::item_loop_move::rat_drag_stage(&self.definition.production_key)
        {
            floor
        } else {
            floor.checked_neg()?
        };
        Some(crate::foundation::MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor,
        })
    }
}

/// The recovery query's result: live Ground corpses and permanent remains,
/// oldest first, with the database clock from the same snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseDecaySchedule {
    /// False when more live roots exist outside this bounded page.
    pub complete: bool,
    pub database_now_unix_ms: i64,
    /// Those that have a place in the limit of the scope: neither permanent remains nor the bodies
    /// of players (`game_corpse_ground_cap_recount`).
    pub counted: usize,
    pub corpses: Vec<CorpseDecayDeadline>,
}

/// Frozen step of one logical `DECAY_RETIRE`, a process-local view of its
/// durable reservation. It is deliberately not `Clone`.
#[derive(Debug)]
pub struct DecayRetireCandidate {
    step: DecayRetireStep,
    fence_generation: u64,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    deadline_unix_ms: i64,
    envelope: Vec<u8>,
    work_units_used: u8,
    activity_node: Option<NodeIncarnationProof>,
}

impl DecayRetireCandidate {
    #[must_use]
    pub const fn step(&self) -> DecayRetireStep {
        self.step
    }
    #[must_use]
    pub const fn transaction_id(&self) -> &[u8; 16] {
        &self.transaction_id
    }
    #[must_use]
    pub const fn event_id(&self) -> &[u8; 16] {
        &self.event_id
    }
    #[must_use]
    pub const fn occurred_at_unix_ms(&self) -> i64 {
        self.occurred_at_unix_ms
    }
    #[must_use]
    pub const fn deadline_unix_ms(&self) -> i64 {
        self.deadline_unix_ms
    }
    /// Exact immutable EventEnvelope bytes (event type 2, operation tag 5).
    #[must_use]
    pub fn envelope(&self) -> &[u8] {
        &self.envelope
    }
    #[must_use]
    pub const fn work_units_used(&self) -> u8 {
        self.work_units_used
    }
}

/// Terminal committed result of one step. It never changes after commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedDecayRetire {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub item_instance_id: [u8; 16],
    pub corpse_item_instance_id: [u8; 16],
    pub deadline_unix_ms: i64,
    pub occurred_at_unix_ms: i64,
    pub envelope_sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecayRetireOutcome {
    Committed(CommittedDecayRetire),
    /// The item already retired; this is its original terminal result.
    AlreadyCommitted(CommittedDecayRetire),
}

impl DecayRetireOutcome {
    #[must_use]
    pub fn into_committed(self) -> CommittedDecayRetire {
        match self {
            Self::Committed(result) | Self::AlreadyCommitted(result) => result,
        }
    }
}

/// Typed refusals; each writes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecayRetireRefusal {
    /// The named corpse has no `CORPSE_MATERIALIZATION` receipt or is no
    /// longer live on Ground.
    NotACorpse,
    /// The database clock is still before `materialized_at + 60 s`.
    NotYetDue,
    /// The item is no longer a live entry of this corpse (for example it was
    /// legitimately picked up before decay reached it): never retired.
    NotInCorpse,
    /// The corpse's own step while a live entry still remains under it.
    EntriesRemain,
}

#[derive(Debug)]
pub enum DecayRetireError {
    /// Malformed input; registered `INVALID_INPUT`.
    InvalidInput,
    /// A registered DUR-03 ceiling (including RL-08) was exceeded.
    CapacityExceeded,
    /// The recovery, runtime-scope or node-incarnation fence rejected the
    /// step, or the corpse is not in the fenced scope.
    AuthorityRejected,
    Refused(DecayRetireRefusal),
    /// The item already retired for another corpse (integrity CONFLICT).
    ConflictingCause,
    /// A frozen identity is already bound elsewhere, or the reservation moved.
    ConflictingCandidate,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for DecayRetireError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<AuditError> for DecayRetireError {
    fn from(error: AuditError) -> Self {
        match error {
            AuditError::InvalidInput => Self::InvalidInput,
            AuditError::CapacityExceeded => Self::CapacityExceeded,
        }
    }
}

impl std::fmt::Display for DecayRetireError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid DECAY_RETIRE input"),
            Self::CapacityExceeded => formatter.write_str("DECAY_RETIRE ceiling exceeded"),
            Self::AuthorityRejected => formatter.write_str("DECAY_RETIRE authority rejected"),
            Self::Refused(refusal) => write!(formatter, "DECAY_RETIRE refused: {refusal:?}"),
            Self::ConflictingCause => formatter.write_str("DECAY_RETIRE cause conflict"),
            Self::ConflictingCandidate => formatter.write_str("DECAY_RETIRE identity conflict"),
            Self::Unavailable(error) => write!(formatter, "DECAY_RETIRE unavailable: {error}"),
        }
    }
}

impl std::error::Error for DecayRetireError {}

/// The corpse's N+1 committed steps, in commit order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseDecayReport {
    pub entries: Vec<CommittedDecayRetire>,
    pub corpse: CommittedDecayRetire,
}

/// The durable reservation row of one (item, fence generation).
struct Reservation {
    cause: RetireCause,
    corpse_item_instance_id: [u8; 16],
    fence_generation: u64,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    occurred_at_unix_ms: i64,
    deadline_unix_ms: i64,
    quantity_before: u32,
    placement_ordinal: Option<u64>,
    envelope: Vec<u8>,
    fence_node_id: [u8; 16],
    fence_registration_revision: u64,
    work_units_used: u8,
}

/// The authoritative before-state admitting one step now.
struct Admitted {
    world_id: [u8; 16],
    runtime_scope: RuntimeScopeRefV1,
    definition: OneItemTypedDefinitionRevisionV1,
    quantity_before: u32,
    key_number: u32,
    /// `None` for the corpse's own step.
    placement_ordinal: Option<u64>,
    death_entry: Option<super::world_reset::ground_step::DeathTreeEntry>,
    corpse_ground: OneItemGroundV1,
    deadline_unix_ms: i64,
    database_now_unix_ms: i64,
}

fn scope_kind(scope: RuntimeScopeRefV1) -> i16 {
    match scope {
        RuntimeScopeRefV1::Channel { .. } => 1,
        RuntimeScopeRefV1::Instance { .. } => 2,
    }
}

fn decode_ground_scope(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<RuntimeScopeRefV1, DurabilityError> {
    let world_id = WorldId::decode(&uuid_text(row.try_get("world_id")?)?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let channel = row.try_get::<Option<String>, _>("channel_id")?;
    let instance = row.try_get::<Option<String>, _>("instance_id")?;
    match (row.try_get::<i16, _>("scope_kind")?, channel, instance) {
        (1, Some(channel), None) => Ok(RuntimeScopeRefV1::channel(
            world_id,
            ChannelId::decode(&uuid_text(&channel)?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        )),
        (2, None, Some(instance)) => RuntimeScopeRefV1::instance(world_id, uuid_text(&instance)?)
            .map_err(|_| DurabilityError::InvalidStoredState),
        _ => Err(DurabilityError::InvalidStoredState),
    }
}

mod retirement_batch;
pub use retirement_batch::{DECAYED_CORPSES_PER_BATCH, DecayedCorpses};
mod retirement_workflow;

mod retirement_event;
use retirement_event::decay_message;

/// Serializes attempts and reconciliation of one item's retirement. The
/// receipt's primary key, not this lock, is the uniqueness authority.
async fn lock_cause(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:item-decay:' || encode($1, 'hex'), 0))",
    )
    .bind(item_instance_id.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The reservation's fence names exactly this node incarnation.
fn fence_matches(reservation: &Reservation, node: &NodeIncarnationProof) -> bool {
    let fact = node.fact();
    reservation.fence_node_id == *fact.node_id().as_bytes()
        && reservation.fence_registration_revision == fact.registration_revision()
}

/// The fenced generation is the current assignment of the fenced scope, held
/// by `node`, whose incarnation is current.
pub(crate) async fn fence_is_live(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CorpseDecayFence,
    node: &NodeIncarnationProof,
) -> std::result::Result<bool, DurabilityError> {
    let fact = node.fact();
    let assignment = sqlx::query(
        "SELECT 1 FROM game_runtime_scope_assignments \
         WHERE scope_key = $1 AND world_id = encode($2,'hex')::uuid \
           AND state = 1 \
           AND ownership_generation = $3::text::numeric(20,0) \
           AND holder_node_id = encode($4,'hex')::uuid \
           AND holder_registration_revision = $5::text::numeric(20,0) \
           AND ($6=1 OR game_runtime_scope_assignment_history_valid()) \
         FOR SHARE",
    )
    .bind(assignment_scope_key(fence.runtime_scope).as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(fact.node_id().as_bytes().as_slice())
    .bind(fact.registration_revision().to_string())
    .bind(scope_kind(fence.runtime_scope))
    .fetch_optional(&mut **tx)
    .await?;
    Ok(assignment.is_some() && prove_current_incarnation(tx, node).await?)
}

/// The authoritative before-state admitting `step` now: the retired item is
/// locked first in its own statement (so a concurrent pickup's committed
/// removal is seen by the reads after it), the corpse is live on Ground in
/// the fenced scope, the database clock has reached its deadline, the item
/// is a live entry of that corpse (an entry's step) or no live entry remains
/// (the corpse's step). Writes nothing.
async fn admit(
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CorpseDecayFence,
    step: DecayRetireStep,
) -> Pass<Admitted> {
    match step.cause {
        RetireCause::WorldReset(reset) => {
            return world_reset_cause::admit(root, node, tx, fence, step, reset).await;
        }
        RetireCause::ActivityRetirement(binding) => {
            if !activity_retirement::binding_current(tx, node, fence, binding).await? {
                return Ok(Err(DecayRetireError::AuthorityRejected));
            }
            return world_reset_cause::admit_ground(tx, fence, step).await;
        }
        RetireCause::ArenaReset(_) => return Ok(Err(DecayRetireError::AuthorityRejected)),
        RetireCause::CorpseDecay => {}
    }
    if !step.is_corpse_step() {
        // The child's frozen event also binds the root's Ground. Use the same
        // root Item lock as movement, before locking the child as Quick Loot does.
        sqlx::query(
            "SELECT 1 FROM game_item_instances \
             WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 FOR NO KEY UPDATE",
        )
        .bind(step.corpse_item_instance_id.as_slice())
        .execute(&mut **tx)
        .await?;
    }
    let item = sqlx::query(
        "SELECT world_id::text, definition_family, definition_production_key, \
                definition_revision_ref, quantity, (SELECT coalesce(max(key_number),0)::bigint FROM game_item_keys k WHERE k.item_instance_id=game_item_instances.item_instance_id) AS key_number \
           FROM game_item_instances \
          WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 FOR UPDATE",
    )
    .bind(step.item_instance_id.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(item) = item else {
        return Ok(Err(DecayRetireError::Refused(if step.is_corpse_step() {
            DecayRetireRefusal::NotACorpse
        } else {
            DecayRetireRefusal::NotInCorpse
        })));
    };
    let corpse = sqlx::query(
        "SELECT game_corpse_retirement_deadline(r.item_instance_id) AS deadline, game_corpse_terminal_stage_ready(r.item_instance_id) AS terminal_stage_ready, g.world_id::text, g.channel_id::text, g.scope_kind, g.instance_id::text, \
                g.runtime_scope_ownership_generation::text, g.spatial_position, g.corpse_ref, \
                g.map_revision, g.content_revision, g.native_room_placement_context, \
                floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS database_now \
           FROM game_item_mint_receipts r \
           JOIN game_item_ground_locations g ON g.item_instance_id = r.item_instance_id \
           JOIN game_item_instances ci ON ci.item_instance_id = r.item_instance_id \
          WHERE r.item_instance_id = encode($1,'hex')::uuid \
            AND r.loot_purpose_key = $2 AND r.draw_ordinal = 0 AND ci.lifecycle = 1",
    )
    .bind(step.corpse_item_instance_id.as_slice())
    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(corpse) = corpse else {
        return Ok(Err(DecayRetireError::Refused(
            DecayRetireRefusal::NotACorpse,
        )));
    };
    let world_id = uuid_text(corpse.try_get("world_id")?)?;
    let runtime_scope = decode_ground_scope(&corpse)?;
    if runtime_scope != fence.runtime_scope {
        return Ok(Err(DecayRetireError::AuthorityRejected));
    }
    if uuid_text(item.try_get("world_id")?)? != world_id {
        return Err(DurabilityError::InvalidStoredState);
    }
    let Some(deadline_unix_ms) = corpse.try_get::<Option<i64>, _>("deadline")? else {
        return Ok(Err(DecayRetireError::Refused(
            DecayRetireRefusal::NotYetDue,
        )));
    };
    let database_now_unix_ms: i64 = corpse.try_get("database_now")?;
    if database_now_unix_ms < deadline_unix_ms
        || !corpse.try_get::<bool, _>("terminal_stage_ready")?
    {
        return Ok(Err(DecayRetireError::Refused(
            DecayRetireRefusal::NotYetDue,
        )));
    }
    let mut death_entry = None;
    let placement_ordinal = if step.is_corpse_step() {
        let remaining: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_corpse_container_entries
                WHERE parent_item_instance_id=encode($1,'hex')::uuid)",
        )
        .bind(step.corpse_item_instance_id.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if remaining {
            return Ok(Err(DecayRetireError::Refused(
                DecayRetireRefusal::EntriesRemain,
            )));
        }
        None
    } else {
        let source: Option<(String, Option<String>, i32)> = sqlx::query_as(
            "SELECT ordinal::text, nested_parent::text, depth FROM (
                SELECT c.placement_ordinal AS ordinal, NULL::uuid AS nested_parent, 1 AS depth
                FROM game_item_corpse_container_entries c
                WHERE c.item_instance_id=encode($1,'hex')::uuid AND c.parent_item_instance_id=encode($2,'hex')::uuid
                UNION ALL
                SELECT n.placement_ordinal, n.parent_item_instance_id, origin.depth
                FROM game_item_nested_entries n
                JOIN LATERAL game_corpse_loot_origin(n.item_instance_id,n.world_id) origin
                    ON origin.corpse=encode($2,'hex')::uuid
                WHERE n.item_instance_id=encode($1,'hex')::uuid
             ) source",
        )
        .bind(step.item_instance_id.as_slice())
        .bind(step.corpse_item_instance_id.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
        let Some((ordinal, parent, depth)) = source else {
            return Ok(Err(DecayRetireError::Refused(
                DecayRetireRefusal::NotInCorpse,
            )));
        };
        let ordinal = ordinal
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if let Some(parent) = parent {
            use super::world_reset::ground_step::{DeathEntryKind, DeathTreeEntry};
            death_entry = Some(DeathTreeEntry {
                item: step.item_instance_id,
                parent: uuid_text(&parent)?,
                ordinal,
                kind: DeathEntryKind::Nested,
                depth,
            });
        }
        Some(ordinal)
    };
    let quantity = u32::try_from(item.try_get::<i64, _>("quantity")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(Ok(Admitted {
        world_id,
        runtime_scope,
        definition: OneItemTypedDefinitionRevisionV1 {
            family: item.try_get("definition_family")?,
            production_key: item.try_get("definition_production_key")?,
            revision_ref: item.try_get("definition_revision_ref")?,
        },
        quantity_before: quantity,
        key_number: u32::try_from(item.try_get::<i64, _>("key_number")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        placement_ordinal,
        death_entry,
        corpse_ground: OneItemGroundV1 {
            world_id: world_id.to_vec(),
            channel_id: runtime_scope
                .channel_id()
                .map_or_else(Vec::new, |id| id.as_bytes().to_vec()),
            instance_id: runtime_scope.instance_id().map(|id| id.to_vec()),
            spatial_position: corpse.try_get("spatial_position")?,
            corpse_ref: corpse.try_get("corpse_ref")?,
            map_revision: corpse.try_get("map_revision")?,
            content_revision: corpse.try_get("content_revision")?,
            native_room_placement_context: corpse.try_get("native_room_placement_context")?,
            runtime_scope_ownership_generation: corpse
                .try_get::<String, _>("runtime_scope_ownership_generation")?
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        },
        deadline_unix_ms,
        database_now_unix_ms,
    }))
}

fn corpse_entry(
    row: &sqlx::postgres::PgRow,
    item: [u8; 16],
) -> std::result::Result<
    (u64, Option<super::world_reset::ground_step::DeathTreeEntry>),
    DurabilityError,
> {
    use super::world_reset::ground_step::{DeathEntryKind, DeathTreeEntry};
    let ordinal = |field| -> std::result::Result<u64, DurabilityError> {
        row.try_get::<&str, _>(field)?
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let depth: i32 = row.try_get("depth")?;
    let nested = if depth > 0 {
        Some(DeathTreeEntry {
            item,
            parent: uuid_text(row.try_get("parent_item_instance_id")?)?,
            ordinal: ordinal("source_ordinal")?,
            kind: DeathEntryKind::Nested,
            depth,
        })
    } else {
        None
    };
    Ok((ordinal("corpse_ordinal")?, nested))
}

/// Remove the one location, retire the item, and write the receipt and the
/// audit event, all in the caller's transaction.
async fn apply_retire(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    permit: &SpellLanePermit,
    step: DecayRetireStep,
    admitted: &Admitted,
    reservation: &Reservation,
    tuple: SelectedType2Tuple,
) -> std::result::Result<CommittedDecayRetire, DurabilityError> {
    let item = step.item_instance_id.as_slice();
    // SPELL-LOCK-2 §1.2: the DELETE fires the key-33 owner lock of the corpse's Ground Channel.
    permit.check_scope(admitted.runtime_scope)?;
    let removed = match admitted.placement_ordinal {
        None => sqlx::query(
            "DELETE FROM game_item_ground_locations \
                  WHERE item_instance_id = encode($1,'hex')::uuid",
        )
        .bind(item)
        .execute(&mut **tx)
        .await?
        .rows_affected(),
        Some(ordinal) => {
            use super::world_reset::ground_step::DeathEntryKind;
            let (kind, parent) = admitted.death_entry.map_or(
                (DeathEntryKind::Corpse, step.corpse_item_instance_id),
                |entry| (entry.kind, entry.parent),
            );
            if kind == DeathEntryKind::Nested
                && matches!(
                    step.cause,
                    RetireCause::WorldReset(_) | RetireCause::ActivityRetirement(_)
                )
            {
                // Ground admission yields nested entries only for player-death corpses.
                let removed: bool = sqlx::query_scalar(
                    "SELECT game_player_corpse_remove_nested(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
                )
                .bind(reservation.transaction_id.as_slice())
                .bind(parent.as_slice())
                .fetch_one(&mut **tx)
                .await?;
                u64::from(removed)
            } else if kind == DeathEntryKind::Nested
                && matches!(step.cause, RetireCause::CorpseDecay)
            {
                let removed: i64 = sqlx::query_scalar(
                    "SELECT game_corpse_decay_remove_nested(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid)",
                )
                .bind(item)
                .bind(parent.as_slice())
                .bind(reservation.transaction_id.as_slice())
                .fetch_one(&mut **tx)
                .await?;
                u64::try_from(removed).map_err(|_| DurabilityError::InvalidStoredState)?
            } else {
                let query = match kind {
                    DeathEntryKind::Direct => {
                        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)"
                    }
                    DeathEntryKind::Nested => {
                        "DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)"
                    }
                    DeathEntryKind::Corpse => {
                        "DELETE FROM game_item_corpse_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)"
                    }
                };
                sqlx::query(query)
                    .bind(item)
                    .bind(parent.as_slice())
                    .bind(ordinal.to_string())
                    .execute(&mut **tx)
                    .await?
                    .rows_affected()
            }
        }
    };
    if removed != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let retired = sqlx::query(
        "UPDATE game_item_instances SET quantity = 0, lifecycle = $2, \
                last_transaction_id = encode($3,'hex')::uuid \
          WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 AND quantity = $4",
    )
    .bind(item)
    .bind(i16::try_from(ITEM_LIFECYCLE_RETIRED).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(reservation.transaction_id.as_slice())
    .bind(i64::from(admitted.quantity_before))
    .execute(&mut **tx)
    .await?;
    if retired.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let envelope_sha256: [u8; 32] = Sha256::digest(&reservation.envelope).into();
    sqlx::query(
        "INSERT INTO game_item_decay_retire_receipts(item_instance_id, corpse_item_instance_id, \
           world_id, channel_id, fence_scope_ownership_generation, transaction_id, event_id, \
           quantity_before, placement_ordinal, deadline, occurred_at, envelope_sha256, \
           committed_at, cause_kind, reset_epoch, retirement_binding, target_digest, ground_root_item_instance_id, scope_kind, instance_id, activity_handoff_id, activity_ownership_generation) \
         VALUES (encode($1,'hex')::uuid, CASE WHEN $13='CORPSE_DECAY' THEN encode($2,'hex')::uuid END, encode($3,'hex')::uuid, \
           encode($4,'hex')::uuid, $5::text::numeric(20,0), encode($6,'hex')::uuid, \
           encode($7,'hex')::uuid, $8, $9::text::numeric(20,0), CASE WHEN $13='CORPSE_DECAY' THEN $10 ELSE NULL END, $11, $12, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $13, $14::text::numeric, $15, $16, CASE WHEN $13<>'CORPSE_DECAY' THEN encode($2,'hex')::uuid END, $17, encode($18,'hex')::uuid, encode($19,'hex')::uuid, $20::text::numeric)",
    )
    .bind(item)
    .bind(step.corpse_item_instance_id.as_slice())
    .bind(admitted.world_id.as_slice())
    .bind(admitted.runtime_scope.channel_id().map(|id| id.as_bytes().to_vec()))
    .bind(reservation.fence_generation.to_string())
    .bind(reservation.transaction_id.as_slice())
    .bind(reservation.event_id.as_slice())
    .bind(i64::from(admitted.quantity_before))
    .bind(
        admitted
            .placement_ordinal
            .map(|ordinal| ordinal.to_string()),
    )
    .bind(admitted.deadline_unix_ms)
    .bind(reservation.occurred_at_unix_ms)
    .bind(envelope_sha256.as_slice())
    .bind(reservation.cause.tag())
    .bind(reservation.cause.epoch())
    .bind(reservation.cause.binding())
    .bind(reservation.cause.target())
    .bind(scope_kind(admitted.runtime_scope))
    .bind(admitted.runtime_scope.instance_id().map(|id| id.to_vec()))
    .bind(reservation.cause.handoff_id().map(|id| id.to_vec()))
    .bind(reservation.cause.activity_generation().map(|generation| generation.to_string()))
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id, transaction_id, transaction_ordinal, \
           transaction_count, event_type_id, schema_revision, retention_profile_id, \
           item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
           publication_state) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, 1, $3, $4, $5, \
           encode($6,'hex')::uuid, $7, $7 + $8, $9, sha256($9), 1)",
    )
    .bind(reservation.event_id.as_slice())
    .bind(reservation.transaction_id.as_slice())
    .bind(EVENT_TYPE_ID)
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(item)
    .bind(reservation.occurred_at_unix_ms)
    .bind(mint_audit::AUDIT_RETENTION_P90D_MS)
    .bind(reservation.envelope.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(CommittedDecayRetire {
        transaction_id: reservation.transaction_id,
        event_id: reservation.event_id,
        item_instance_id: step.item_instance_id,
        corpse_item_instance_id: step.corpse_item_instance_id,
        deadline_unix_ms: admitted.deadline_unix_ms,
        occurred_at_unix_ms: reservation.occurred_at_unix_ms,
        envelope_sha256,
    })
}

async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT item_instance_id::text, COALESCE(corpse_item_instance_id,ground_root_item_instance_id)::text AS corpse_item_instance_id, world_id::text, channel_id::text, scope_kind, instance_id::text, activity_handoff_id::text, activity_ownership_generation::text, cause_kind, reset_epoch::text, retirement_binding, target_digest, \
                fence_scope_ownership_generation::text, transaction_id::text, \
                event_id::text, COALESCE(deadline,0) AS deadline, occurred_at, envelope_sha256 \
           FROM game_item_decay_retire_receipts \
          WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(item_instance_id.as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedDecayRetire, DurabilityError> {
    let digest: Vec<u8> = row.try_get("envelope_sha256")?;
    Ok(CommittedDecayRetire {
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
        corpse_item_instance_id: uuid_text(row.try_get("corpse_item_instance_id")?)?,
        deadline_unix_ms: row.try_get("deadline")?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        envelope_sha256: digest
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    })
}

async fn load_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item_instance_id: [u8; 16],
    generation: &str,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT COALESCE(corpse_item_instance_id,ground_root_item_instance_id)::text AS corpse_item_instance_id, world_id::text, channel_id::text, scope_kind, instance_id::text, activity_handoff_id::text, activity_ownership_generation::text, cause_kind, reset_epoch::text, retirement_binding, target_digest, fence_scope_ownership_generation::text, \
                transaction_id::text, event_id::text, occurred_at, COALESCE(deadline,0) AS deadline, quantity_before, \
                placement_ordinal::text, envelope, fence_holder_node_id::text, \
                fence_holder_registration_revision::text, work_units_used \
           FROM game_item_decay_retire_reservations \
          WHERE item_instance_id = encode($1,'hex')::uuid \
            AND fence_scope_ownership_generation = $2::text::numeric(20,0)",
    )
    .bind(item_instance_id.as_slice())
    .bind(generation)
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_reservation(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<Reservation, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let ordinal: Option<String> = row.try_get("placement_ordinal")?;
    Ok(Reservation {
        cause: world_reset_cause::decode_cause(row)?,
        corpse_item_instance_id: uuid_text(row.try_get("corpse_item_instance_id")?)?,
        fence_generation: row
            .try_get::<String, _>("fence_scope_ownership_generation")?
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        deadline_unix_ms: row.try_get("deadline")?,
        quantity_before: u32::try_from(row.try_get::<i64, _>("quantity_before")?)
            .map_err(invalid)?,
        placement_ordinal: ordinal
            .map(|value| value.parse())
            .transpose()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        envelope: row.try_get("envelope")?,
        fence_node_id: uuid_text(row.try_get("fence_holder_node_id")?)?,
        fence_registration_revision: row
            .try_get::<String, _>("fence_holder_registration_revision")?
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        work_units_used: u8::try_from(row.try_get::<i16, _>("work_units_used")?)
            .map_err(invalid)?,
    })
}

/// The frozen identities already belong to a committed item transaction or
/// audit event: a different logical transaction must never reuse them.
async fn identity_reused(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_item_decay_retire_receipts \
                         WHERE transaction_id = encode($1,'hex')::uuid \
                            OR event_id = encode($2,'hex')::uuid) \
             OR EXISTS (SELECT 1 FROM game_item_mint_receipts \
                         WHERE transaction_id = encode($1,'hex')::uuid \
                            OR event_id = encode($2,'hex')::uuid) \
             OR EXISTS (SELECT 1 FROM game_item_transfer_receipts \
                         WHERE transaction_id = encode($1,'hex')::uuid \
                            OR event_id = encode($2,'hex')::uuid) \
             OR EXISTS (SELECT 1 FROM game_item_audit_outbox \
                         WHERE transaction_id = encode($1,'hex')::uuid \
                            OR event_id = encode($2,'hex')::uuid)",
    )
    .bind(transaction_id.as_slice())
    .bind(event_id.as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;

    fn id(seed: u8) -> [u8; 16] {
        let mut bytes = [0_u8; 16];
        bytes[5] = 1;
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = seed;
        bytes
    }

    fn admitted(ordinal: Option<u64>) -> Admitted {
        Admitted {
            world_id: id(1),
            runtime_scope: RuntimeScopeRefV1::channel(
                WorldId::decode(&id(1)).unwrap(),
                ChannelId::decode(&id(2)).unwrap(),
            ),
            definition: OneItemTypedDefinitionRevisionV1 {
                family: "ItemType".into(),
                production_key: "fixture:corpse-loot".into(),
                revision_ref: "rev-1".into(),
            },
            quantity_before: 3,
            key_number: 0,
            placement_ordinal: ordinal,
            death_entry: None,
            corpse_ground: OneItemGroundV1 {
                world_id: id(1).to_vec(),
                channel_id: id(2).to_vec(),
                instance_id: None,
                spatial_position: vec![9, 9, 0],
                corpse_ref: id(3).to_vec(),
                map_revision: "map-1".into(),
                content_revision: "content-1".into(),
                native_room_placement_context: id(6).to_vec(),
                runtime_scope_ownership_generation: 1,
            },
            deadline_unix_ms: 1_790_000_060_000,
            database_now_unix_ms: 1_790_000_060_000,
        }
    }

    fn fence() -> CorpseDecayFence {
        CorpseDecayFence {
            runtime_scope: RuntimeScopeRefV1::channel(
                WorldId::decode(&id(1)).unwrap(),
                ChannelId::decode(&id(2)).unwrap(),
            ),
            scope_ownership_generation: ScopeOwnershipGeneration::new(2).unwrap(),
        }
    }

    #[test]
    fn relocated_rat_uses_the_floor_encoding_of_its_custody() {
        for stage in [3994, 3995, 3996] {
            for (native_corpse_custody, stored_floor) in [(true, 7_i16), (false, -7)] {
                let mut position = vec![0; 8];
                position.extend_from_slice(&stored_floor.to_be_bytes());
                let corpse = CorpseDecayDeadline {
                    corpse_item_instance_id: id(1),
                    definition: super::super::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: format!("oteryn:item.tibia.i{stage}"),
                        revision_ref: "definition-r1".into(),
                    },
                    materialized_at_unix_ms: 0,
                    decay_at_unix_ms: None,
                    loop_ground_spatial_position: Some(position),
                    native_corpse_custody,
                };
                assert_eq!(corpse.relocated_position().unwrap().floor, 7);
            }
        }
    }

    #[test]
    fn the_deadline_is_materialized_at_plus_sixty_seconds() {
        assert_eq!(corpse_decay_at_unix_ms(0), Some(60_000));
        assert_eq!(
            corpse_decay_at_unix_ms(1_790_000_000_000),
            Some(1_790_000_060_000)
        );
        assert_eq!(corpse_decay_at_unix_ms(i64::MAX), None);
        assert_eq!(
            u64::try_from(CORPSE_DECAY_AFTER_MS).unwrap(),
            audit::CORPSE_DECAY_AFTER_MS
        );
    }

    #[test]
    fn step_kinds_are_the_corpse_itself_or_one_of_its_entries() {
        assert!(DecayRetireStep::corpse(id(60)).is_corpse_step());
        assert!(!DecayRetireStep::entry(id(60), id(9)).is_corpse_step());
    }

    #[test]
    fn each_step_message_is_one_admitted_item_with_its_own_location() {
        let entry = decay_message(
            DecayRetireStep::entry(id(60), id(9)),
            &fence(),
            &admitted(Some(4)),
        );
        assert_eq!(
            audit::check_decay_retire(&entry),
            Ok(audit::DecayRetireShape::Entry)
        );
        assert!(entry.ground.is_none());
        assert_eq!(entry.corpse_entry.as_ref().unwrap().placement_ordinal, 4);
        assert_eq!(entry.runtime_scope_ownership_generation, 2);
        let corpse = decay_message(DecayRetireStep::corpse(id(60)), &fence(), &admitted(None));
        assert_eq!(
            audit::check_decay_retire(&corpse),
            Ok(audit::DecayRetireShape::Corpse)
        );
        assert!(corpse.corpse_entry.is_none());
        for message in [entry, corpse] {
            let cause = message.cause.as_ref().unwrap();
            assert_eq!(cause.corpse_item_instance_id, id(60).to_vec());
            assert_eq!(cause.deadline_unix_ms, 1_790_000_060_000);
            assert_eq!(message.after.as_ref().unwrap().quantity, 0);
            assert_eq!(
                message.after.as_ref().unwrap().lifecycle,
                ITEM_LIFECYCLE_RETIRED
            );
        }
        // An entry step that claims to be the corpse's own is not admissible.
        let forged = decay_message(
            DecayRetireStep::entry(id(60), id(9)),
            &fence(),
            &admitted(None),
        );
        assert!(audit::check_decay_retire(&forged).is_err());
    }

    #[test]
    fn outcomes_expose_their_terminal_result() {
        let committed = CommittedDecayRetire {
            transaction_id: id(40),
            event_id: id(30),
            item_instance_id: id(9),
            corpse_item_instance_id: id(60),
            deadline_unix_ms: 60_000,
            occurred_at_unix_ms: 60_000,
            envelope_sha256: [0; 32],
        };
        assert_eq!(
            DecayRetireOutcome::AlreadyCommitted(committed.clone()).into_committed(),
            committed
        );
    }
}
