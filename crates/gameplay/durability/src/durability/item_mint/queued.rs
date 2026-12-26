//! A monster's corpse with its loot that everybody sees before it is saved (channel memory save
//! design 8.3).
//!
//! [`DurabilityRoot::read_kill_corpse_room`] tells whether the stored Ground surely has room.
//! [`PlannedKillCorpse`] then makes the ids and the exact audit events of the corpse and of every
//! item in it, so the players can open and loot it at once. The queued write later reserves these
//! causes and mints them with the statements of the ordinary kill in one transaction. It refuses
//! when the result is not the one that was shown.
use crate::durability::item_mint::DEATH_ITEMS;
use super::super::ground_cell_limit::GROUND_CELL_ROOT_LIMIT;
use super::super::item_queue::{
    NewCorpse, QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::super::item_transfer::queued::CorpseCopy;
use super::super::item_transfer::{BackpackEntry, CurrentCharacterItemFence, InventoryItem};
use super::super::item_use::concoction::wealth_duplex_active_in;
use super::super::spell_item_transaction::{SpellItemError, scoped_tile_rows};
use super::super::spell_items_abi::SpellGroundTarget;
use super::super::spell_owner_commit::SpellLane;
use super::*;
use crate::domain::CharacterId;
use std::sync::Arc;
use std::time::Duration;

/// So many corpses of one scope, unsaved ones included, are shown before their save. The other
/// 1,024 of [`COMBAT01_CORPSES_PER_SCOPE_MAX`] are for the writers that commit by themselves
/// meanwhile: more than the kills of 500 players in some seconds.
const EARLY_CORPSES_PER_SCOPE: usize =
    crate::foundation::owner_timer::COMBAT01_CORPSES_PER_SCOPE - 1_024;
/// As [`EARLY_CORPSES_PER_SCOPE`] for the items on one cell.
const EARLY_CELL_ROOTS: usize = GROUND_CELL_ROOT_LIMIT / 2;
/// The time of a corpse that no source names, as in migration 1357.
const UNKNOWN_CORPSE_MS: i64 = 60_000;

/// Makes one UUIDv7.
pub type NewId = fn() -> Option<[u8; 16]>;

/// What waits unsaved in the memory of the Channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnsavedRoots {
    /// Corpses in the whole scope.
    pub corpses: usize,
    /// Corpses and dropped items on the cell of the new corpse.
    pub on_cell: usize,
}

/// How a corpse looks for a part of its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseStage {
    pub definition: TypedDefinitionRef,
    /// So long after the death it ends. With the last one the corpse is gone.
    pub ends: Duration,
}

/// The stored Ground under a new corpse, as one read found it.
#[derive(Debug, Clone)]
pub struct KillCorpseRoom {
    corpses: usize,
    on_cell: usize,
    occurred_at_unix_ms: i64,
    tuple: SelectedType2Tuple,
    /// `None`: it does not decay by the time alone, so only the store may know it.
    stages: Option<Arc<[CorpseStage]>>,
}

impl KillCorpseRoom {
    /// Whether the corpse fits beside what is unsaved, and still will when it is saved.
    #[must_use]
    pub const fn fits(&self, unsaved: UnsavedRoots) -> bool {
        self.corpses.saturating_add(unsaved.corpses) < EARLY_CORPSES_PER_SCOPE
            && self.on_cell.saturating_add(unsaved.on_cell) < EARLY_CELL_ROOTS
    }

    /// The stages of the corpse when it may lie in memory alone until somebody touches it. It
    /// takes its place in the scope only then, so only the cell is counted here. `on_cell` is
    /// what lies there in memory.
    #[must_use]
    pub fn from_memory(&self, on_cell: usize) -> Option<Arc<[CorpseStage]>> {
        self.stages
            .clone()
            .filter(|_| self.on_cell.saturating_add(on_cell) < EARLY_CELL_ROOTS)
    }

    /// The stored corpses of the scope, or a few more: the store counts them only now and then.
    #[must_use]
    pub const fn stored_corpses(&self) -> usize {
        self.corpses
    }
}

/// What the settle of one kill reads in one pass.
#[derive(Debug, Clone)]
pub struct KillCorpseFacts {
    /// The killer has a live Wealth Duplex.
    pub wealth_duplex: bool,
    /// `None` when only the MINT transaction can decide about this corpse.
    pub room: Option<KillCorpseRoom>,
}

impl DurabilityRoot {
    /// Before the loot of a kill is planned. The caller holds the spell lane of the scope until
    /// the corpse is recorded. Every save of a corpse takes that lane too, so a corpse is counted
    /// here or as an unsaved one, never as neither.
    pub async fn read_kill_corpse_room(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        killer: CharacterId,
        corpse: &ItemMintRequest,
    ) -> Result<KillCorpseFacts> {
        validate_request(corpse, None)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemMintError::AuthorityRejected)?;
        let (request, node) = (corpse.clone(), node.clone());
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let wealth_duplex = wealth_duplex_active_in(&mut tx, killer).await?;
                    let room = corpse_room(&mut tx, &request, &node).await?;
                    tx.commit_read(deadline).await?;
                    Ok(Ok(KillCorpseFacts {
                        wealth_duplex,
                        room,
                    }))
                })
            })
            .await?
    }
}

async fn corpse_room(
    tx: &mut Type2Transaction<'_>,
    request: &ItemMintRequest,
    node: &NodeIncarnationProof,
) -> std::result::Result<Option<KillCorpseRoom>, DurabilityError> {
    let death = &request.cause.death;
    // A death that reached its transaction before keeps the ids of its reservation. The remains
    // of Koshei have a limit of their own.
    if request.cause.loot_table.production_key == DEATH_ITEMS.koshei_corpse
        || load_reservation(tx, &request.cause).await?.is_some()
        || !fence_is_live(tx, death, node).await?
    {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT game_corpse_ground_admits(encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                  encode($3,'hex')::uuid, $4, $5) AS admits, \
                game_corpse_ground_taken(encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                  encode($3,'hex')::uuid) AS corpses, \
                floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS occurred_at, \
                game_summer_corpse_chain($5) AS chain, \
                game_source_corpse_durations_v1($4) AS durations",
    )
    .bind(death.world_id.as_bytes().as_slice())
    .bind(death.channel_bytes())
    .bind(death.instance_bytes())
    .bind(&request.cause.loot_table.production_key)
    .bind(&request.item.production_key)
    .fetch_one(&mut ***tx)
    .await?;
    if !row.try_get::<bool, _>("admits")? {
        return Ok(None);
    }
    let target = SpellGroundTarget {
        item_profile_source: None,
        spatial_position: request.ground.spatial_position.clone(),
        map_revision: request.ground.map_revision.clone(),
        content_revision: request.ground.content_revision.clone(),
        placement_context: request.ground.native_room_placement_context.clone(),
    };
    let lying = match scoped_tile_rows(
        tx,
        death.runtime_scope,
        death.scope_ownership_generation.get(),
        &target,
        false,
    )
    .await
    {
        Ok(lying) => lying.len(),
        Err(SpellItemError::Durability(error)) => return Err(error),
        Err(SpellItemError::Database(error)) => return Err(error.into()),
        // The MINT finds the same rows and has its own answer to them.
        Err(
            SpellItemError::Rejected(_)
            | SpellItemError::FieldCapabilityRefused
            | SpellItemError::Training(_),
        ) => return Ok(None),
    };
    Ok(Some(KillCorpseRoom {
        corpses: usize::try_from(row.try_get::<i64, _>("corpses")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        on_cell: lying,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        tuple: tx.tuple(),
        stages: corpse_stages(
            &request.item,
            row.try_get::<Option<Vec<i32>>, _>("chain")?.as_deref(),
            row.try_get::<Option<Vec<i64>>, _>("durations")?.as_deref(),
        ),
    }))
}

/// The stages that the store would give the corpse: those of migration 0266 with the times of
/// `game_corpse_retirement_deadline`. `None` for a corpse that never decays, or whose two sources
/// do not belong together.
fn corpse_stages(
    item: &TypedDefinitionRef,
    chain: Option<&[i32]>,
    durations: Option<&[i64]>,
) -> Option<Arc<[CorpseStage]>> {
    let durations = match (durations, chain) {
        (Some(durations), _) => durations,
        (None, None) => &[UNKNOWN_CORPSE_MS],
        (None, Some(_)) => return None,
    };
    if durations.last().is_none_or(|last| *last == 0) {
        return None;
    }
    let mut ends = Duration::ZERO;
    let mut times = Vec::with_capacity(durations.len());
    for duration in durations {
        ends = ends.checked_add(Duration::from_millis(u64::try_from(*duration).ok()?))?;
        times.push(ends);
    }
    let Some(chain) = chain else {
        // Without a chain it looks the same until its whole time is over.
        return Some(Arc::new([CorpseStage {
            definition: item.clone(),
            ends,
        }]));
    };
    let first = chain.first()?;
    if chain.len() != times.len() || item.production_key != source_item_key(*first) {
        return None;
    }
    Some(
        chain
            .iter()
            .zip(times)
            .map(|(stage, ends)| CorpseStage {
                definition: TypedDefinitionRef {
                    production_key: source_item_key(*stage),
                    ..item.clone()
                },
                ends,
            })
            .collect(),
    )
}

fn source_item_key(item: i32) -> String {
    format!("oteryn:item.tibia.i{item}")
}

/// A corpse and everything in it with their final ids. Nothing of it is stored yet.
#[derive(Debug)]
pub struct PlannedKillCorpse {
    owner: CharacterId,
    occurred_at_unix_ms: i64,
    tuple: SelectedType2Tuple,
    new_id: NewId,
    corpse: ItemMintCandidate,
    entries: Vec<ItemMintCandidate>,
    shown_from_memory: bool,
}

impl PlannedKillCorpse {
    /// `owner` did the most damage. The caller asked [`KillCorpseRoom::fits`] before.
    pub fn new(
        corpse: ItemMintRequest,
        owner: CharacterId,
        room: KillCorpseRoom,
        new_id: NewId,
    ) -> Result<Self> {
        audit::check_uuid_v7(owner.as_bytes())?;
        let KillCorpseRoom {
            occurred_at_unix_ms,
            tuple,
            ..
        } = room;
        Ok(Self {
            corpse: planned(corpse, None, new_id, occurred_at_unix_ms, tuple)?,
            owner,
            occurred_at_unix_ms,
            tuple,
            new_id,
            entries: Vec::new(),
            shown_from_memory: false,
        })
    }

    /// The corpse lies in memory from its death on and may be saved long after it. Its time runs
    /// from the death.
    #[must_use]
    pub const fn shown_from_memory(mut self) -> Self {
        self.shown_from_memory = true;
        self
    }

    /// Put one item into the corpse, or into an item that is in it already. Answers its id.
    pub fn add(&mut self, request: CorpseLootMintRequest) -> Result<[u8; 16]> {
        let (request, placement) = entry_request(request);
        let entry = planned(
            request,
            Some(placement),
            self.new_id,
            self.occurred_at_unix_ms,
            self.tuple,
        )?;
        let id = entry.item_instance_id;
        self.entries.push(entry);
        Ok(id)
    }

    /// The corpse as its MINT will answer it.
    #[must_use]
    pub fn corpse(&self) -> CommittedItemMint {
        shown(&self.corpse)
    }

    /// The items in the order they were added, as [`Self::corpse`].
    #[must_use]
    pub fn entries(&self) -> Vec<CommittedItemMint> {
        self.entries.iter().map(shown).collect()
    }

    /// This corpse as an entry of the list, in the session of its owner. The Ground is written
    /// under its owner lock, so the saver takes `lane` for it.
    pub fn into_queued(
        self,
        fence: &CurrentCharacterItemFence,
        lane: SpellLane,
    ) -> Result<QueuedItem> {
        let death = self.corpse.request.cause.death;
        if fence.character_id != self.owner
            || fence.runtime_scope != death.runtime_scope
            || fence.scope_ownership_generation != death.scope_ownership_generation
        {
            return Err(ItemMintError::InvalidInput);
        }
        let _ = frozen_corpse(&self.corpse, &self.entries)?;
        let shown = NewCorpse {
            copy: Arc::new(self.copy()),
            cell: self.corpse.request.ground.spatial_position.clone(),
        };
        let touches = std::iter::once(&self.corpse)
            .chain(&self.entries)
            .map(|mint| mint.item_instance_id)
            .collect();
        Ok(QueuedItem::new(
            self.corpse.transaction_id,
            fence,
            touches,
            Arc::new(QueuedKillCorpse(self)),
        )
        .under_lane(lane)
        .beside_the_carried()
        .with_corpse(shown))
    }

    /// The corpse as all players take from it.
    fn copy(&self) -> CorpseCopy {
        let corpse = self.corpse.item_instance_id;
        let (mut entries, mut special) = (Vec::new(), Vec::new());
        for entry in &self.entries {
            let Some(place) = &entry.corpse_entry else {
                continue;
            };
            if place.corpse_item_instance_id != corpse {
                // Whatever holds something is taken by its own transaction.
                special.push(place.corpse_item_instance_id);
                continue;
            }
            if place.fluid_subtype.is_some() {
                special.push(entry.item_instance_id);
            }
            entries.push(BackpackEntry {
                item: InventoryItem {
                    item_instance_id: entry.item_instance_id,
                    definition: entry.request.item.clone(),
                    quantity: entry.request.quantity,
                },
                placement_ordinal: u64::from(place.placement_ordinal),
            });
        }
        entries.sort_unstable_by_key(|entry| entry.placement_ordinal);
        CorpseCopy::minted(corpse, *self.owner.as_bytes(), entries, special)
    }
}

/// One MINT with new ids, exactly as the freeze of the ordinary route makes it.
fn planned(
    request: ItemMintRequest,
    corpse_entry: Option<CorpseContainerPlacement>,
    new_id: NewId,
    occurred_at_unix_ms: i64,
    tuple: SelectedType2Tuple,
) -> Result<ItemMintCandidate> {
    validate_request(&request, corpse_entry.as_ref())?;
    let request = canonical_native_request(request, corpse_entry.as_ref());
    let intent_binding = intent_binding(&request, corpse_entry.as_ref())?;
    let id = || new_id().ok_or(ItemMintError::Unavailable(DurabilityError::Unavailable));
    let identity = MintIdentity {
        transaction_id: id()?,
        event_id: id()?,
        item_instance_id: id()?,
    };
    let envelope = mint_envelope(
        &request,
        corpse_entry.as_ref(),
        identity,
        occurred_at_unix_ms,
        tuple,
    )?;
    Ok(ItemMintCandidate {
        request,
        corpse_entry,
        transaction_id: identity.transaction_id,
        event_id: identity.event_id,
        item_instance_id: identity.item_instance_id,
        occurred_at_unix_ms,
        envelope_sha256: Sha256::digest(&envelope).into(),
        envelope,
        intent_binding,
        work_units_used: 0,
        receipt: None,
    })
}

fn shown(candidate: &ItemMintCandidate) -> CommittedItemMint {
    CommittedItemMint {
        transaction_id: candidate.transaction_id,
        event_id: candidate.event_id,
        item_instance_id: candidate.item_instance_id,
        occurred_at_unix_ms: candidate.occurred_at_unix_ms,
        envelope_sha256: candidate.envelope_sha256,
    }
}

/// The corpse of one kill in the list.
struct QueuedKillCorpse(PlannedKillCorpse);

impl std::fmt::Debug for QueuedKillCorpse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedKillCorpse")
            .field("corpse", &self.0.corpse.item_instance_id)
            .field("entries", &self.0.entries.len())
            .finish_non_exhaustive()
    }
}

fn refused(error: ItemMintError) -> QueuedItemError {
    match error {
        ItemMintError::Unavailable(error) => QueuedItemError::Unavailable(error),
        _ => QueuedItemError::Refused,
    }
}

impl QueuedKillCorpse {
    /// The statements of `freeze_item_mint`, `freeze_kill_loot_entry` and `commit_kill_loot_mints`
    /// in one transaction. Nobody waits for the reservations, so they need no COMMIT of their own
    /// and no work unit is charged.
    async fn run(
        &self,
        tx: &mut Type2Transaction<'_>,
        context: &QueuedWriteContext,
    ) -> std::result::Result<(), QueuedItemError> {
        let PlannedKillCorpse {
            owner,
            corpse,
            entries,
            shown_from_memory,
            ..
        } = &self.0;
        let permit = context.lane.as_deref().ok_or(QueuedItemError::Refused)?;
        let cause = &corpse.request.cause;
        permit.check_scope(cause.death.runtime_scope)?;
        lock_cause(tx, cause).await?;
        // With a receipt an earlier send was committed, and the writer answers from the receipts.
        if load_receipt(tx, cause).await?.is_none() {
            if load_reservation(tx, cause).await?.is_some() {
                return Err(QueuedItemError::Refused);
            }
            for mint in std::iter::once(corpse).chain(entries) {
                reserve(tx, &context.node, mint).await?;
            }
        }
        let (mut frozen, children) = frozen_corpse(corpse, entries).map_err(refused)?;
        frozen.shown_from_memory = *shown_from_memory;
        let batch = CorpseBatch {
            corpse: frozen,
            children,
            top_damage_character_id: Some(*owner.as_bytes()),
            boss: None,
            tutorial_corruptor: None,
            bank_robbery: None,
            achievement: None,
            source: None,
        };
        let writer = CorpseBatchWriter {
            permit,
            recovery: &context.recovery,
            node: &context.node,
        };
        let minted = write_corpse_batch(tx, writer, batch)
            .await?
            .map_err(refused)?;
        let same = minted.len() == entries.len() + 1
            && minted
                .iter()
                .zip(std::iter::once(corpse).chain(entries))
                .all(|(outcome, planned)| {
                    let (ItemMintOutcome::Committed(minted)
                    | ItemMintOutcome::AlreadyCommitted(minted)) = outcome;
                    *minted == shown(planned)
                });
        if same {
            Ok(())
        } else {
            Err(QueuedItemError::Refused)
        }
    }
}

async fn reserve(
    tx: &mut Type2Transaction<'_>,
    node: &NodeIncarnationProof,
    mint: &ItemMintCandidate,
) -> std::result::Result<(), QueuedItemError> {
    let tuple = tx
        .frozen_tuple(&mint.envelope)
        .map_err(|_| QueuedItemError::Refused)?;
    let fact = node.fact();
    let reservation = Reservation {
        transaction_id: mint.transaction_id,
        event_id: mint.event_id,
        item_instance_id: mint.item_instance_id,
        occurred_at_unix_ms: mint.occurred_at_unix_ms,
        envelope: mint.envelope.clone(),
        fence_node_id: *fact.node_id().as_bytes(),
        fence_registration_revision: fact.registration_revision(),
        work_units_used: 0,
    };
    insert_reservation(tx, &mint.request, &mint.intent_binding, &reservation, tuple).await?;
    Ok(())
}

impl QueuedItemWrite for QueuedKillCorpse {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(self.run(tx, context))
    }
}

#[cfg(test)]
mod tests;
