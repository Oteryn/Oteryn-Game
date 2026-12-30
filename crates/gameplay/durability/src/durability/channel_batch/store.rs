//! Where the saves of a scope go: PostgreSQL in the server, a map in the tests of the owner.
//!
//! # Lock order
//!
//! A save, with or without item actions, takes its locks in this order:
//!
//! 0. the spell lane of the Channel, in memory, and only for item actions that asked for it
//!    ([`QueuedItem::under_lane`]). Then a connection that is free at once, never a wait for one
//!    (`DurabilityRoot::run_channel_item_save`). A group of such actions takes the lane once, and
//!    nothing that moves a revision of a Character stands in it. The ordinary writers of the
//!    Ground and of corpses begin the same way;
//! 1. the shared advisory lock of the audit activation, with item actions only
//!    (`begin_type2_transaction`);
//! 2. the recovery gate: a shared advisory lock, then its row `FOR SHARE`;
//! 3. the admission relations: 17 tables in lexical order, `ROW EXCLUSIVE`, in one statement, and
//!    then the locks of all Characters of the save in one order (`db/pass_locks.rs`);
//! 4. the row of its stream of save numbers;
//! 5. the scope assignment, the node and the runtime guard, `FOR SHARE`;
//! 6. each item action in list order: its session, then what its ordinary writer locks. That
//!    writer takes 2, 3 and 5 again, which this transaction holds already;
//! 7. the batch: sessions, Character roots, progression, then its other tables, each in Character
//!    order. It comes last because only then is it known how many item actions, and so which plain
//!    entries, the save holds. No item writer reads what a batch changes.
//!
//! 0 stands before all others for everybody, because a transaction that is open only tries the
//! lane and never waits for it. The owner of a list takes no `RevisionSlot` for a save under the
//! lane, since commands ask for a slot while they hold it. Nothing that holds the lane waits for a
//! save: who must see one waits before he takes the lane, or stands back.
//!
//! The ordinary item writers, admission and logout take 1, 2, 3 and 5 in the same order and never
//! 4, which belongs to the saver of the scope alone. An exclusive recovery successor takes 2 and
//! none of the later locks before it. So up to 3 no two of them can wait for each other in a ring.
//!
//! # Who runs beside a save
//!
//! An ordinary writer locks the relations `EXCLUSIVE`, which conflicts with 3. It never runs beside
//! a save, in this process or in another one, and holds no row that the save goes on to ask for.
//! That is why 7 after 6 is harmless although a group then goes from the rows of the last Character
//! back to those of an earlier one.
//!
//! Beside a save run only the passes that name their owners: other saves, of this Channel or of
//! another process, logins and reconnects, and melee hits and shots between players. None of them has a Character in common with it,
//! because each holds the locks of its own ones. What a save writes is a row of one of its
//! Characters, of an item that such a Character has, of its own stream, or of the Ground and the
//! corpses of its Channel. The last ones have the owner lock 33 of the Channel, and a list has one
//! save under the spell lane on its way at most. Everything else that it locks is shared: the
//! assignment, the node, the runtime guard, the content activation.
//!
//! # The order of what depends on each other
//!
//! Two saves of one list are on their way at once only when no entry of the one has a Character, an
//! item or a container in common with an entry of the other, and when no entry that waits stands
//! between them: the list skips every entry that shares anything with a save on its way or with an
//! entry that was skipped before it (`List::pick`). An entry can only depend on an earlier one with
//! which it shares one of these. So everything that a save depends on is committed before it is
//! sent, or is in it. With a COMMIT that does not wait for the disk the log of PostgreSQL keeps the
//! same order: the later COMMIT is never durable without the earlier one.
//!
//! What stays possible is a ring with a writer without a session, or through a foreign key to a row
//! of another owner. PostgreSQL ends it with an error. Nothing is written then, and the list
//! repeats the save before it draws a conclusion from a refusal.
//!
//! The price: while a group is written, no ordinary writer of the whole database can begin. So a
//! group starts no other item action once it held 3 for [`super::GROUP_TIME`], and has at most
//! [`super::MAX_GROUP_ITEMS`]. The node may be configured with less ([`super::GroupLimits`]).
use super::super::character_authority::{ReconciledCharacterAuthority, recovery_fence_is_current};
use super::super::character_progression::{assert_runtime_scope_fence, numeric_u64};
use super::super::db::{ChannelSaveKeys, ChannelSaveOutcome, lock_admission_relations};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{QueuedItem, QueuedItemError, QueuedWriteContext};
use super::super::item_transfer::CurrentCharacterItemFence;
use super::super::runtime_scope_assignment::{NodeIncarnationProof, assignment_scope_key};
use super::super::spell_owner_commit::SpellLanePermit;
use super::super::{DurabilityError, DurabilityRoot, SqlxFailureClass};
use super::write::{Stop, Stopped, uuid, write_batch};
use super::{
    ChannelBatch, ChannelBatchId, ChannelSave, SAVE_STREAMS, SaveRefusal, SaveRefusalReason,
    SavedBatch,
};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::domain::ItemInstanceId;
use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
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

/// The number of the last save in each stream of a scope. A stream that is not used has 0.
pub type LastSaves = [u64; SAVE_STREAMS];

/// How long a refused save may ask whether the database serves this owner at all.
const PROBE: Duration = Duration::from_secs(2);

/// The calls the owner of a list makes.
pub trait ChannelStore {
    /// How many saves may be on their way at once. They have different streams below this number
    /// and no owner in common.
    fn streams(&self) -> usize {
        1
    }

    /// The check that answered the last `LostRight`, as a closed word for the log.
    fn lost_at(&self) -> &'static str {
        "unknown"
    }

    /// Begin saving `scope`. The answer has the number of its last save in each stream.
    fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> impl Future<Output = Result<LastSaves, OpenFailure>>;

    /// Write one save completely or not at all, or one of its [`super::ShorterSaves`] in its
    /// place; the answer has the number of item actions that are saved. After `Unknown` the same
    /// `save` must be sent again unchanged: it finds out whether the earlier send was committed,
    /// and how much of it.
    fn save(&self, save: &ChannelSave, deadline: Instant) -> impl Future<Output = SaveOutcome>;
}

/// The saves of the scopes that this node owns, in PostgreSQL.
pub struct DurableChannelStore<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    node: &'a NodeIncarnationProof,
    /// See [`ChannelStore::lost_at`].
    lost_at: Mutex<Option<&'static str>>,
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
            lost_at: Mutex::new(None),
        }
    }

    /// Keep the name of the check that found another owner.
    fn lost(&self, site: &'static str) {
        *self.lost_at.lock().unwrap_or_else(PoisonError::into_inner) = Some(site);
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
        item: Option<[u8; 16]>,
    ) -> SaveOutcome {
        match stopped {
            Some(Stopped::LostRight(site)) => {
                self.lost(site);
                SaveOutcome::LostRight
            }
            Some(Stopped::Refused(refusal)) => SaveOutcome::Refused(refusal),
            None if !may_pass_later(error) && self.answers(scope, generation).await => {
                SaveOutcome::Refused(SaveRefusal {
                    characters: Vec::new(),
                    item,
                    reason: SaveRefusalReason::Database,
                })
            }
            None => SaveOutcome::Retry,
        }
    }
}

/// The owners that a save writes: every Character of its batch and of its item actions, and every
/// item that these change.
fn owners(save: &ChannelSave) -> Result<ChannelSaveKeys, DurabilityError> {
    let batch = save.batch.iter().flat_map(|batch| &batch.characters);
    let characters: BTreeSet<_> = batch
        .map(|saved| saved.session.character)
        .chain(save.items.iter().map(|item| item.session.character))
        .collect();
    let items: BTreeSet<_> = save
        .items
        .iter()
        .flat_map(|item| &item.keys)
        .filter_map(|item| ItemInstanceId::from_bytes(*item).ok())
        .collect();
    let (characters, items) = (characters.into_iter(), items.into_iter());
    ChannelSaveKeys::new(save.scope, characters.collect(), items.collect())
        .map(|keys| keys.in_stream(save.stream))
}

impl ChannelStore for DurableChannelStore<'_, '_, '_> {
    fn streams(&self) -> usize {
        self.root.save_streams().min(SAVE_STREAMS)
    }

    fn lost_at(&self) -> &'static str {
        self.lost_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or("unknown")
    }

    async fn open(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        deadline: Instant,
    ) -> Result<LastSaves, OpenFailure> {
        let recovery = self.authority.record_for(self.root).map_err(|_| {
            self.lost("open_authority_record");
            OpenFailure::LostRight
        })?;
        let (node, stop) = (self.node.clone(), Stop::default());
        let stopped = stop.clone();
        let streams = i32::try_from(self.streams()).unwrap_or(1);
        let keys =
            ChannelSaveKeys::new(scope, Vec::new(), Vec::new()).map_err(|_| OpenFailure::Later)?;
        let opened = self
            .root
            .run_channel_save(&keys, deadline, move |tx| {
                Box::pin(async move {
                    if !recovery_fence_is_current(tx, &recovery, true).await? {
                        return Err(stop.set(Stopped::LostRight("open_recovery_fence")));
                    }
                    lock_admission_relations(tx).await?;
                    if !assert_runtime_scope_fence(tx, scope, generation, &node).await? {
                        return Err(stop.set(Stopped::LostRight("open_scope_fence")));
                    }
                    let last: Vec<i64> = sqlx::query_scalar(
                        "SELECT game_channel_batch_open_streams($1, $2::text::numeric(20,0), $3)",
                    )
                    .bind(assignment_scope_key(scope).as_slice())
                    .bind(generation.get().to_string())
                    .bind(streams)
                    .fetch_one(&mut **tx)
                    .await?;
                    let mut saves = [0; SAVE_STREAMS];
                    for (save, last) in saves.iter_mut().zip(last) {
                        *save =
                            u64::try_from(last).map_err(|_| DurabilityError::InvalidStoredState)?;
                    }
                    Ok(saves)
                })
            })
            .await;
        match opened {
            ChannelSaveOutcome::Committed(last) => Ok(last),
            // A second open of the same generation keeps the number, so the caller repeats it.
            ChannelSaveOutcome::Refused(_) => Err(match stopped.take() {
                Some(Stopped::LostRight(site)) => {
                    self.lost(site);
                    OpenFailure::LostRight
                }
                Some(Stopped::Refused(_)) | None => OpenFailure::Later,
            }),
            ChannelSaveOutcome::Unknown => Err(OpenFailure::Later),
        }
    }

    async fn save(&self, save: &ChannelSave, deadline: Instant) -> SaveOutcome {
        if !save.valid() {
            return SaveOutcome::Refused(SaveRefusal {
                characters: Vec::new(),
                item: None,
                reason: SaveRefusalReason::Malformed,
            });
        }
        let Ok(recovery) = self.authority.record_for(self.root) else {
            self.lost("authority_record");
            return SaveOutcome::LostRight;
        };
        let (stopped, writing) = (Stop::default(), Arc::new(AtomicUsize::new(LOCKING)));
        let begun = Arc::new(OnceLock::new());
        let sending = Sending {
            recovery,
            node: self.node.clone(),
            save: save.clone(),
            stop: stopped.clone(),
            writing: Arc::clone(&writing),
            group_time: self.root.group_limits().time,
            begun: Arc::clone(&begun),
        };
        let outcome = match owners(save) {
            Ok(keys) if save.items.is_empty() => {
                self.root
                    .run_channel_save(&keys, deadline, move |tx| {
                        Box::pin(async move { sending.plain(tx).await })
                    })
                    .await
            }
            Ok(keys) => {
                let lane = save.items.iter().find_map(|item| item.lane.as_ref());
                self.root
                    .run_channel_item_save(&keys, lane, deadline, move |tx, lane| {
                        Box::pin(async move { sending.group(tx, lane.as_ref()).await })
                    })
                    .await
            }
            Err(error) => ChannelSaveOutcome::Refused(error),
        };
        match outcome {
            ChannelSaveOutcome::Committed((already, saved)) => {
                let took = begun.get().map_or(Duration::ZERO, Instant::elapsed);
                let saved = SavedBatch { took, ..saved };
                if already {
                    SaveOutcome::AlreadySaved(saved)
                } else {
                    SaveOutcome::Saved(saved)
                }
            }
            ChannelSaveOutcome::Unknown => SaveOutcome::Unknown,
            ChannelSaveOutcome::Refused(error) => {
                let (writing, stopped) = (writing.load(Ordering::Relaxed), stopped.take());
                // Before the row of its stream was locked nothing of this save was looked at, and
                // an earlier send of it may still be on its way to the end.
                if writing == LOCKING && stopped.is_none() {
                    return SaveOutcome::Retry;
                }
                let item = writing
                    .checked_sub(FIRST_ITEM)
                    .and_then(|index| save.items.get(index))
                    .map(|item| item.id);
                let owner = (save.scope, save.generation);
                self.not_saved(owner, &error, stopped, item).await
            }
        }
    }
}

/// How far a send has come: it waits for its locks, it writes what belongs to no single item
/// action, or it writes the item action with this index above [`FIRST_ITEM`].
const LOCKING: usize = 0;
const WHOLE: usize = 1;
const FIRST_ITEM: usize = 2;

/// One send of a save, with everything its transaction needs.
struct Sending {
    recovery: CharacterRecoveryFenceV1,
    node: NodeIncarnationProof,
    save: ChannelSave,
    stop: Stop,
    /// See [`LOCKING`]. An error then says what it is about.
    writing: Arc<AtomicUsize>,
    /// It starts no other item action so long after it has its locks.
    group_time: Duration,
    /// When its first statement was sent.
    begun: Arc<OnceLock<Instant>>,
}

/// What was saved, and whether an earlier send had done it.
type Written = Result<(bool, SavedBatch), DurabilityError>;

/// Where a send stands after its locks.
enum Begun {
    /// An earlier send of the same save was committed.
    Already(SavedBatch),
    /// Nothing of it is known to be saved. It has the admission relations since this moment.
    Locked(Instant),
}

impl Sending {
    /// The locks of every save, and whether its number is taken already.
    async fn begin(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<Begun, DurabilityError> {
        let (scope, generation) = (self.save.scope, self.save.generation);
        self.begun.get_or_init(Instant::now);
        if !recovery_fence_is_current(tx, &self.recovery, true).await? {
            return Err(self.stop.set(Stopped::LostRight("recovery_fence")));
        }
        lock_admission_relations(tx).await?;
        let locked = Instant::now();
        let last = last_batch(tx, &self.save, &self.stop).await?;
        self.writing.store(WHOLE, Ordering::Relaxed);
        if let Some(saved) = self.saved_before(tx, last).await? {
            return Ok(Begun::Already(saved));
        }
        if !assert_runtime_scope_fence(tx, scope, generation, &self.node).await? {
            return Err(self.stop.set(Stopped::LostRight("scope_fence")));
        }
        Ok(Begun::Locked(locked))
    }

    /// What an earlier send of this save committed under its number. The stored id is that of the
    /// save, or of the shorter one that was committed in its place.
    async fn saved_before(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        (number, id): (u64, Option<ChannelBatchId>),
    ) -> Result<Option<SavedBatch>, DurabilityError> {
        let Some(batch) = &self.save.batch else {
            return Ok(None);
        };
        if number == batch.number {
            let items = match id {
                Some(id) if id == batch.id => Some(self.save.items.len()),
                Some(id) => batch
                    .id
                    .items_of(id)
                    .filter(|items| *items < self.save.items.len()),
                None => None,
            };
            if let Some(items) = items {
                let save = self
                    .save
                    .up_to(items)
                    .ok_or(DurabilityError::InvalidStoredState)?;
                let batch = save.batch.ok_or(DurabilityError::InvalidStoredState)?;
                let saved = super::write::saved_training(tx, &batch).await?;
                return Ok(Some(SavedBatch { items, ..saved }));
            }
        }
        if number.checked_add(1) == Some(batch.number) {
            Ok(None)
        } else {
            Err(self.stop.set(Stopped::LostRight("batch_number")))
        }
    }

    /// A save without item actions.
    async fn plain(&self, tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Written {
        match self.begin(tx).await? {
            Begun::Already(saved) => Ok((true, saved)),
            Begun::Locked(_) => Ok((false, self.batch(tx, &self.save).await?)),
        }
    }

    /// The item actions, each with its own proofs, and then the batch of what stands beside them.
    /// Every action that is written is complete, so the save may end behind any of them.
    async fn group(
        &self,
        tx: &mut Type2Transaction<'_>,
        lane: Option<&Arc<SpellLanePermit>>,
    ) -> Written {
        let locked = match self.begin(tx).await? {
            Begun::Already(saved) => return Ok((true, saved)),
            Begun::Locked(locked) => locked,
        };
        let mut shorter = None;
        for (index, item) in self.save.items.iter().enumerate() {
            self.writing.store(FIRST_ITEM + index, Ordering::Relaxed);
            self.item(tx, item, lane).await?;
            prove(tx).await?;
            let written = index + 1;
            if written < self.save.items.len() && locked.elapsed() >= self.group_time {
                shorter = self.save.up_to(written);
                if shorter.is_some() {
                    break;
                }
            }
        }
        self.writing.store(WHOLE, Ordering::Relaxed);
        let save = shorter.as_ref().unwrap_or(&self.save);
        Ok((false, self.batch(tx, save).await?))
    }

    /// The batch of `save`, if it has one, under its number. The COMMIT checks its guards.
    async fn batch(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        save: &ChannelSave,
    ) -> Result<SavedBatch, DurabilityError> {
        let saved = match &save.batch {
            Some(batch) => {
                take_number(tx, batch, save.stream).await?;
                write_batch(tx, batch, &self.stop).await?
            }
            None => SavedBatch::default(),
        };
        Ok(SavedBatch {
            items: save.items.len(),
            ..saved
        })
    }

    async fn item(
        &self,
        tx: &mut Type2Transaction<'_>,
        item: &QueuedItem,
        lane: Option<&Arc<SpellLanePermit>>,
    ) -> Result<(), DurabilityError> {
        let refuse = |reason| {
            self.stop.set(Stopped::Refused(SaveRefusal {
                characters: vec![item.session.character],
                item: Some(item.id),
                reason,
            }))
        };
        let Some(fence) = current_fence(tx, item).await? else {
            return Err(refuse(SaveRefusalReason::SessionEnded));
        };
        let context = QueuedWriteContext {
            recovery: self.recovery.clone(),
            node: self.node.clone(),
            fence,
            lane: lane.cloned(),
        };
        match item.write.write(tx, &context).await {
            Ok(()) => Ok(()),
            Err(QueuedItemError::Unavailable(error)) => Err(error),
            Err(QueuedItemError::Refused) => {
                log_refused_item(item, QueuedItemError::last_reason());
                Err(refuse(SaveRefusalReason::ItemChanged))
            }
        }
    }
}

/// The player already saw this action, so the operator gets to know which one it was.
fn log_refused_item(item: &QueuedItem, reason: Option<String>) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let write = format!("{:?}", item.write);
    let action = write
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default();
    let definition = item
        .ground
        .as_ref()
        .or(item.lifted.as_ref())
        .map_or("none", |lying| {
            lying.item.definition.production_key.as_str()
        });
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(Level::Warn, "durability", "queued_item_refused")
            .field("action", FieldValue::Owned(action.to_owned()))
            .field("definition", FieldValue::Owned(definition.to_owned()))
            .field(
                "reason",
                FieldValue::Owned(reason.unwrap_or_else(|| "unknown".to_owned())),
            ),
    );
}

/// Run every deferred guard now, on the rows as the last member of the group left them. A later
/// member can then neither change what a guard compares nor lend it a proof, and a violation is
/// found while its member still has a name.
///
/// Deferred again afterwards, because the next member relies on it as every item writer does.
async fn prove(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), DurabilityError> {
    sqlx::raw_sql("SET CONSTRAINTS ALL IMMEDIATE; SET CONSTRAINTS ALL DEFERRED")
        .execute(&mut **tx)
        .await?;
    Ok(())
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

/// The number and the id of the last save, read from the row of its stream under its lock.
///
/// The server process of an unanswered COMMIT holds this row until it ends. So whatever the
/// earlier send of a save did is final and visible to every statement after this one: the number
/// proves a batch, and the receipts prove the item actions.
async fn last_batch(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    save: &ChannelSave,
    stop: &Stop,
) -> Result<(u64, Option<ChannelBatchId>), DurabilityError> {
    let row = if save.stream == 0 {
        sqlx::query(
            "SELECT ownership_generation::text, batch_seq::text, decode(replace(batch_id::text,'-',''),'hex') AS batch_id \
               FROM game_channel_batch_read($1)",
        )
        .bind(assignment_scope_key(save.scope).as_slice())
        .fetch_optional(&mut **tx)
        .await?
    } else {
        sqlx::query(
            "SELECT ownership_generation::text, batch_seq::text, decode(replace(batch_id::text,'-',''),'hex') AS batch_id \
               FROM game_channel_batch_stream_read($1, $2)",
        )
        .bind(assignment_scope_key(save.scope).as_slice())
        .bind(i16::from(save.stream))
        .fetch_optional(&mut **tx)
        .await?
    };
    let Some(row) = row else {
        return Err(stop.set(Stopped::LostRight("batch_row_absent")));
    };
    if numeric_u64(&row, "ownership_generation")? != save.generation.get() {
        return Err(stop.set(Stopped::LostRight("batch_generation")));
    }
    let id: Option<Vec<u8>> = sqlx::Row::try_get(&row, "batch_id")?;
    let id = id
        .map(|id| {
            <[u8; 16]>::try_from(id)
                .ok()
                .and_then(|id| ChannelBatchId::from_bytes(id).ok())
                .ok_or(DurabilityError::InvalidStoredState)
        })
        .transpose()?;
    Ok((numeric_u64(&row, "batch_seq")?, id))
}

/// Take the number of `batch`. The caller has compared it with [`last_batch`].
async fn take_number(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    batch: &ChannelBatch,
    stream: u8,
) -> Result<(), DurabilityError> {
    let scope = assignment_scope_key(batch.scope);
    let advance = if stream == 0 {
        sqlx::query(
            "SELECT game_channel_batch_advance($1, $2::text::numeric(20,0), $3::text::bigint, $4::text::uuid)",
        )
    } else {
        sqlx::query(
            "SELECT game_channel_batch_stream_advance($1, $5, $2::text::numeric(20,0), $3::text::bigint, $4::text::uuid)",
        )
    };
    let advance = advance
        .bind(scope.as_slice())
        .bind(batch.generation.get().to_string())
        .bind(batch.number.to_string())
        .bind(uuid(batch.id.as_bytes()));
    let advance = if stream == 0 {
        advance
    } else {
        advance.bind(i16::from(stream))
    };
    advance.execute(&mut **tx).await?;
    Ok(())
}

/// A failure that has nothing to do with what the save contains. The same save with the same ids is
/// sent again.
///
/// The one 40001 that a repeat can never cure is that of a stale loyalty revision
/// (`game_account_loyalty_project_premium_days`). Migration 0925 lets only the control role call it
/// and no writer here does, so no save meets it (`no_save_meets_a_stale_loyalty_revision`).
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
                        | SqlxFailureClass::Deadlock
                        | SqlxFailureClass::ServerCondition
                        | SqlxFailureClass::Transport
                        | SqlxFailureClass::Tls
                        | SqlxFailureClass::Protocol
                        | SqlxFailureClass::Pool
                        | SqlxFailureClass::Runtime
                        | SqlxFailureClass::Transaction
                )
        )
}
