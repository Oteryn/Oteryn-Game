//! Where the saves of a scope go: PostgreSQL in the server, a map in the tests of the owner.
use super::super::character_authority::{ReconciledCharacterAuthority, recovery_fence_is_current};
use super::super::character_progression::{assert_runtime_scope_fence, numeric_u64};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{QueuedItem, QueuedItemError, QueuedWriteContext};
use super::super::item_transfer::CurrentCharacterItemFence;
use super::super::runtime_scope_assignment::{NodeIncarnationProof, assignment_scope_key};
use super::super::{DurabilityError, DurabilityRoot, SqlxFailureClass};
use super::pass::{self, PassOutcome};
use super::write::{Stop, Stopped, uuid, write_batch};
use super::{ChannelBatch, SaveRefusal, SaveRefusalReason, SavedBatch};
use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// How one send of a save ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved(SavedBatch),
    /// An earlier send of this same save was committed. This one wrote nothing.
    AlreadySaved(SavedBatch),
    /// Not written, and a repeat may work: no connection, a lock, a timeout.
    Retry,
    /// Not written, and a repeat of the same save is refused again.
    Refused(SaveRefusal),
    /// The answer of the COMMIT is missing. Send the same save again; it finds out.
    Unknown,
    /// Another owner has this scope. Nothing of this list may ever be written.
    LostRight,
}

/// Why a scope is not open for saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailure {
    /// The database did not answer, or not in time. Ask again.
    Later,
    /// The scope, the node or the recovery fence belongs to somebody else. Asking again cannot
    /// help, and nothing may be written.
    LostRight,
}

/// How long a refused save may ask whether the database serves this owner at all.
const PROBE: Duration = Duration::from_secs(2);

/// The calls the owner of a list makes.
pub trait ChannelStore {
    /// Begin saving `scope`. The answer is the number of its last save.
    fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> impl Future<Output = Result<u64, OpenFailure>>;

    /// Write one save. The same `batch` may be sent again after `Retry` and `Unknown`.
    fn save(
        &self,
        batch: &Arc<ChannelBatch>,
        deadline: Instant,
    ) -> impl Future<Output = SaveOutcome>;

    /// Commit one item action in a transaction of its own. The same `item` may be sent again after
    /// every answer: its receipt tells whether an earlier send was committed.
    fn save_item(
        &self,
        item: &Arc<QueuedItem>,
        deadline: Instant,
    ) -> impl Future<Output = SaveOutcome>;
}

/// The saves of the scopes that this node owns, in PostgreSQL.
pub struct DurableChannelStore<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    node: &'a NodeIncarnationProof,
}

impl<'a, 'f, 's> DurableChannelStore<'a, 'f, 's> {
    #[must_use]
    pub const fn new(
        root: &'a DurabilityRoot,
        authority: &'a ReconciledCharacterAuthority<'f, 's>,
        node: &'a NodeIncarnationProof,
    ) -> Self {
        Self {
            root,
            authority,
            node,
        }
    }

    /// Whether the database serves this owner right now. A server that restarts, or that ends
    /// this connection, also answers with a database error, and that says nothing about the save:
    /// play is dropped for a refusal only while another write of the same owner succeeds. Opening
    /// the same generation again keeps the number of the last save.
    async fn answers(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
    ) -> bool {
        self.open(scope, generation, Instant::now() + PROBE)
            .await
            .is_ok()
    }

    /// What a transaction that was not committed means for its save.
    async fn not_saved(
        &self,
        (scope, generation): (RuntimeScopeRefV1, ScopeOwnershipGeneration),
        error: &DurabilityError,
        stopped: Option<Stopped>,
    ) -> SaveOutcome {
        match stopped {
            Some(Stopped::LostRight) => SaveOutcome::LostRight,
            Some(Stopped::Refused(refusal)) => SaveOutcome::Refused(refusal),
            None if !may_pass_later(error) && self.answers(scope, generation).await => {
                SaveOutcome::Refused(SaveRefusal {
                    characters: Vec::new(),
                    reason: SaveRefusalReason::Database,
                })
            }
            None => SaveOutcome::Retry,
        }
    }
}

impl ChannelStore for DurableChannelStore<'_, '_, '_> {
    async fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> Result<u64, OpenFailure> {
        let recovery = self
            .authority
            .record_for(self.root)
            .map_err(|_| OpenFailure::LostRight)?;
        let (node, stop) = (self.node.clone(), Stop::default());
        let stopped = stop.clone();
        let opened = pass::run(self.root, deadline, move |tx| {
            Box::pin(async move {
                if !recovery_fence_is_current(tx, &recovery, true).await?
                    || !assert_runtime_scope_fence(tx, scope, generation, &node).await?
                {
                    return Err(stop.set(Stopped::LostRight));
                }
                let last: i64 = sqlx::query_scalar(
                    "SELECT game_channel_batch_open($1, $2::text::numeric(20,0))",
                )
                .bind(assignment_scope_key(scope).as_slice())
                .bind(generation.get().to_string())
                .fetch_one(&mut **tx)
                .await?;
                u64::try_from(last).map_err(|_| DurabilityError::InvalidStoredState)
            })
        })
        .await;
        match opened {
            PassOutcome::Committed(last) => Ok(last),
            PassOutcome::Refused(_) if stopped.take().is_some() => Err(OpenFailure::LostRight),
            // A second open of the same generation keeps the number, so the caller repeats it.
            PassOutcome::Refused(_) | PassOutcome::Unknown => Err(OpenFailure::Later),
        }
    }

    async fn save(&self, batch: &Arc<ChannelBatch>, deadline: Instant) -> SaveOutcome {
        if !batch.valid() {
            return SaveOutcome::Refused(SaveRefusal {
                characters: Vec::new(),
                reason: SaveRefusalReason::Malformed,
            });
        }
        let Ok(recovery) = self.authority.record_for(self.root) else {
            return SaveOutcome::LostRight;
        };
        let (node, sent, stop) = (self.node.clone(), Arc::clone(batch), Stop::default());
        let stopped = stop.clone();
        let outcome = pass::run(self.root, deadline, move |tx| {
            Box::pin(async move {
                if !recovery_fence_is_current(tx, &recovery, true).await? {
                    return Err(stop.set(Stopped::LostRight));
                }
                if let Some(saved) = find_batch(tx, &sent, &stop).await? {
                    return Ok((true, saved));
                }
                if !assert_runtime_scope_fence(tx, sent.scope, sent.generation, &node).await? {
                    return Err(stop.set(Stopped::LostRight));
                }
                write_batch(tx, &sent, &stop)
                    .await
                    .map(|saved| (false, saved))
            })
        })
        .await;
        match outcome {
            PassOutcome::Committed((true, saved)) => SaveOutcome::AlreadySaved(saved),
            PassOutcome::Committed((false, saved)) => SaveOutcome::Saved(saved),
            PassOutcome::Unknown => SaveOutcome::Unknown,
            PassOutcome::Refused(error) => {
                self.not_saved((batch.scope, batch.generation), &error, stopped.take())
                    .await
            }
        }
    }

    async fn save_item(&self, item: &Arc<QueuedItem>, deadline: Instant) -> SaveOutcome {
        let Ok(recovery) = self.authority.record_for(self.root) else {
            return SaveOutcome::LostRight;
        };
        let (node, sent, stop) = (self.node.clone(), Arc::clone(item), Stop::default());
        let stopped = stop.clone();
        let outcome = pass::run_item(self.root, deadline, move |tx| {
            Box::pin(async move {
                if !recovery_fence_is_current(tx, &recovery, true).await? {
                    return Err(stop.set(Stopped::LostRight));
                }
                let refuse = |reason| {
                    stop.set(Stopped::Refused(SaveRefusal {
                        characters: vec![sent.session.character],
                        reason,
                    }))
                };
                let Some(fence) = current_fence(tx, &sent).await? else {
                    return Err(refuse(SaveRefusalReason::SessionEnded));
                };
                if !assert_runtime_scope_fence(tx, sent.scope, sent.generation, &node).await? {
                    return Err(stop.set(Stopped::LostRight));
                }
                let context = QueuedWriteContext {
                    recovery,
                    node,
                    fence,
                };
                match sent.write.write(tx, &context).await {
                    Ok(()) => Ok(()),
                    Err(QueuedItemError::Unavailable(error)) => Err(error),
                    Err(QueuedItemError::Refused) => Err(refuse(SaveRefusalReason::ItemChanged)),
                }
            })
        })
        .await;
        match outcome {
            PassOutcome::Committed(()) => SaveOutcome::Saved(SavedBatch::default()),
            PassOutcome::Unknown => SaveOutcome::Unknown,
            PassOutcome::Refused(error) => {
                self.not_saved((item.scope, item.generation), &error, stopped.take())
                    .await
            }
        }
    }
}

/// The fence of the session of this action as it stands now, with its row locked.
///
/// The writers compare the connection generation as well. It moves with every short reconnect, and
/// the session, its lease and the owner of the scope stay the same, so what was done before the
/// reconnect is still the play of this session. A session that ended, or that another lease or
/// owner took over, has no row here.
async fn current_fence(
    tx: &mut Type2Transaction<'_>,
    item: &QueuedItem,
) -> Result<Option<CurrentCharacterItemFence>, DurabilityError> {
    let session = item.session;
    let generation: Option<String> = sqlx::query_scalar(
        "SELECT current_generation::text FROM game_durability_reconnect_sessions \
          WHERE game_session_id = encode($1,'hex')::uuid \
            AND character_id = encode($2,'hex')::uuid \
            AND character_lease_generation = $3::text::numeric(20,0) \
            AND scope_ownership_generation = $4::text::numeric(20,0) \
            AND session_state IN (1,2) FOR SHARE",
    )
    .bind(session.game_session.as_bytes().as_slice())
    .bind(session.character.as_bytes().as_slice())
    .bind(session.lease_generation.to_string())
    .bind(item.generation.get().to_string())
    .fetch_optional(&mut ***tx)
    .await?;
    let Some(generation) = generation else {
        return Ok(None);
    };
    let connection_generation = generation
        .parse()
        .ok()
        .and_then(|generation| ConnectionGeneration::new(generation).ok())
        .ok_or(DurabilityError::InvalidStoredState)?;
    Ok(Some(CurrentCharacterItemFence {
        character_id: session.character,
        game_session_id: session.game_session,
        connection_generation,
        character_lease_generation: session.lease_generation,
        runtime_scope: item.scope,
        scope_ownership_generation: item.generation,
    }))
}

/// The first statements of every save: the row of the scope under its lock, then its number.
///
/// The server process of an unanswered COMMIT holds this row until it ends, so the row read here
/// is final. `Some` means that this save is committed already.
async fn find_batch(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    batch: &ChannelBatch,
    stop: &Stop,
) -> Result<Option<SavedBatch>, DurabilityError> {
    let key = assignment_scope_key(batch.scope);
    let row = sqlx::query(
        "SELECT ownership_generation::text, batch_seq::text, replace(batch_id::text,'-','') AS batch_id \
           FROM game_channel_batch_read($1)",
    )
    .bind(key.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Err(stop.set(Stopped::LostRight));
    };
    let saved = numeric_u64(&row, "batch_seq")?;
    let same_id = sqlx::Row::try_get::<Option<String>, _>(&row, "batch_id")?
        .is_some_and(|id| id == uuid(batch.id.as_bytes()));
    if numeric_u64(&row, "ownership_generation")? != batch.generation.get() {
        return Err(stop.set(Stopped::LostRight));
    }
    if saved == batch.number && same_id {
        return super::write::saved_training(tx, batch).await.map(Some);
    }
    if saved.checked_add(1) != Some(batch.number) {
        return Err(stop.set(Stopped::LostRight));
    }
    sqlx::query(
        "SELECT game_channel_batch_advance($1, $2::text::numeric(20,0), $3::text::bigint, $4::text::uuid)",
    )
    .bind(key.as_slice())
    .bind(batch.generation.get().to_string())
    .bind(batch.number.to_string())
    .bind(uuid(batch.id.as_bytes()))
    .execute(&mut **tx)
    .await?;
    Ok(None)
}

/// A failure that has nothing to do with what the save contains.
fn may_pass_later(error: &DurabilityError) -> bool {
    error.is_holder_unavailable()
        || matches!(
            error,
            DurabilityError::Unavailable
                | DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::RootTaskFailed
                | DurabilityError::CommitTransactionTimeout
                | DurabilityError::Database(
                    SqlxFailureClass::RetryableStatement
                        | SqlxFailureClass::Transport
                        | SqlxFailureClass::Tls
                        | SqlxFailureClass::Protocol
                        | SqlxFailureClass::Pool
                        | SqlxFailureClass::Runtime
                        | SqlxFailureClass::Transaction
                )
        )
}
