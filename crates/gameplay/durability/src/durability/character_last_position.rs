//! The durable last position of a Character (CHAR-POSITION-1, decision CHAR-POSITION-0,
//! `reviews/OTERYN_GAME_CHAR_POSITION0_LOGOUT_POSITION_DECISION_2026-09-30.md` §3, migration
//! 0080), with the Character's saved health and mana (CHAR-VITALS-1, owner decision 2026-10-13,
//! `reviews/OTERYN_GAME_CHAR_VITALS0_DURABLE_VITALS_DECISION_2026-10-13.md`, migration 0084).
//!
//! The row is a Character runtime-state projection (§3.2): it is outside the CharacterRevision
//! chain, with no cause, no receipt and no replay. Every write is one upsert under the
//! composition rule 2 session checks (the reconnect-session row, the runtime-scope assignment and
//! the admission guards). Channel writes keep their no-root-lock path; the explicit named-House
//! branch reuses its native custody lock order. It applies only when its order key
//! (Character lease generation, `write_sequence`) is greater than the stored key, and never while
//! a pending respawn exists. Three writers use it:
//!
//! - the periodic write of a live Channel actor ([`DurabilityRoot::write_character_last_position`],
//!   or a batch of them in one transaction, [`DurabilityRoot::write_character_last_positions`]);
//! - the final write inside the terminal release transaction, before `session_state` becomes 3
//!   (`FreshAdmissionStore::with_final_position`);
//! - the placement of a consumed pending respawn, in the transaction that consumes it: at
//!   admission (`DurabilityRoot::consume_pending_respawn_placed`) and for an in-session respawn
//!   (`DurabilityRoot::place_and_consume_pending_respawn_placed`).
//!
//! Generic activity Instances still write nothing. Q16 (PR2783 ANSWER6549584730)
//! adds an explicit named-House branch in the same ordered row: its actual cell
//! and vitals are separate from retained origin Channel metadata. Periodic/final
//! history writes prove current named custody; actual admission/recovery also
//! proves current locked ACL/content/collision. See `house` and the House-position
//! contract; no Channel scope is fabricated for a resident.
//!
//! The saved vitals ride in the same row and the same upsert as the cell, so every write above
//! stores the cell and the vitals of one capture together, under one key and one fence: a stale
//! session or a lower key overwrites neither. A row without vitals (`None`: a respawn placement,
//! an actor at its maxima, or a row written before migration 0084) restores the next actor at its
//! maxima (SPELL-D2).

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_session_fence, numeric_u64,
};
use super::db::pass_locks::PassKeys;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::CharacterId;
use crate::durability::db::commit_semantic_read;
use crate::foundation::{RuntimeScopeRefV1, WorldId};
use oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL;
use sqlx::Row;
mod house;
pub use house::{HouseLastPosition, ScopedLastPosition, ScopedPeriodicLastPosition};
pub(super) use house::{
    load_scoped_last_position, release_terminal_house_entry, upsert_scoped_last_position,
};

type Result<T> = std::result::Result<T, CharacterProgressionError>;

/// A native Channel or named-House movement cell: `x`, `y` and the legacy `floor` the Channel runtime and the pending
/// respawn record use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LastPositionCell {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}

/// The saved health and mana of a living actor (CHAR-VITALS-1): health in
/// `1..=MAX_VITAL_POOL`, mana in `0..=MAX_VITAL_POOL` (the SPELL-D8 wire bound). The next
/// admission caps each at the actor's current maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LastVitals {
    health: u32,
    mana: u32,
}

impl LastVitals {
    /// `None` for a zero health (a dead actor is never saved) or a value above the wire bound.
    #[must_use]
    pub const fn new(health: u32, mana: u32) -> Option<Self> {
        if health == 0 || health > MAX_VITAL_POOL || mana > MAX_VITAL_POOL {
            None
        } else {
            Some(Self { health, mana })
        }
    }

    #[must_use]
    pub const fn health(self) -> u32 {
        self.health
    }

    #[must_use]
    pub const fn mana(self) -> u32 {
        self.mana
    }
}

/// One last position as written (§3.1): the World, the cell, and the frame, map and server
/// artifact digests of the Channel content it was written under, with the actor's saved vitals
/// (`None`: the next actor starts at its maxima).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPositionRecord {
    pub world_id: WorldId,
    pub cell: LastPositionCell,
    pub coordinate_frame_digest: [u8; 32],
    pub map_revision_digest: [u8; 32],
    pub server_artifact_digest: [u8; 32],
    pub vitals: Option<LastVitals>,
    /// Soul, food milliseconds, health-period milliseconds, mana-period milliseconds.
    pub rest: Option<[u32; 4]>,
}

/// The §3.2 order key of one write: the writing session's Character lease generation and the
/// write's sequence within that lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LastPositionKey {
    pub character_lease_generation: u64,
    pub write_sequence: u64,
}

/// The stored row with its order key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredLastPosition {
    pub record: LastPositionRecord,
    pub key: LastPositionKey,
}

/// What one fenced upsert did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastPositionWrite {
    /// The row now holds this write.
    Written,
    /// The stored key is equal or greater: a later write is already durable, so this one is
    /// dropped (§3.2 "Order").
    Superseded,
    /// A pending respawn decides the next placement, so nothing is written (§3.2 "Not
    /// written").
    PendingObligation,
    /// A retained choice kept the locked row's vitals, with the same cell/rest or a new one.
    RetainedVitals(Option<LastVitals>),
}

/// The most periodic writes one batch carries ([`DurabilityRoot::write_character_last_positions`]).
/// A Channel's write pass needs at most `ceil(500 / LAST_POSITION_WRITE_BATCH)` batches (its
/// 500 reserved player slots bound its tracked sessions), each one fence read and one write
/// transaction, so its durability work is bounded whatever the number of sessions
/// (`CHARPOS0-RL-01`).
pub const LAST_POSITION_WRITE_BATCH: usize = 64;

/// One periodic write of a batch: the writing session's fence (its
/// `expected_character_revision` is not read), the write's sequence within the session's lease
/// and the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodicLastPosition {
    pub fence: CurrentCharacterGameplayFence,
    pub write_sequence: u64,
    pub record: LastPositionRecord,
}

/// The final write the terminal release commits (§3.2 "At logout"): the record and the write
/// sequence it was captured with. The lease generation is the released session's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalLastPosition {
    pub record: LastPositionRecord,
    pub write_sequence: u64,
}

impl DurabilityRoot {
    /// §3.2 periodic write of a live Channel actor's position, under the session fence of
    /// `fence` (its `expected_character_revision` is not read: the row takes no root lock).
    pub async fn write_character_last_position(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        write_sequence: u64,
        record: LastPositionRecord,
    ) -> Result<LastPositionWrite> {
        validate_fence(&fence, &record)?;
        if write_sequence == 0 {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Err(error) =
                        assert_session_fence(&mut tx, &fence.item_fence(), &node).await?
                    {
                        return Ok(Err(error));
                    }
                    let key = LastPositionKey {
                        character_lease_generation: fence.character_lease_generation,
                        write_sequence,
                    };
                    let outcome =
                        upsert_last_position(&mut tx, fence.character_id.as_bytes(), key, &record)
                            .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(outcome))
                })
            })
            .await?
    }

    /// §3.2 periodic writes of up to [`LAST_POSITION_WRITE_BATCH`] live Channel actors in one
    /// transaction, so a write pass costs one durability pass per batch rather than one per
    /// session (`CHARPOS0-RL-01`). Each write is checked exactly as
    /// [`Self::write_character_last_position`] checks it, under its own session fence, and has
    /// its own outcome, in the order of `writes`: a refused fence or an invalid input refuses
    /// that write only. A storage error, or the pass deadline, fails the whole batch and commits
    /// none of it, so every write of it stays due.
    pub async fn write_character_last_positions(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        writes: Vec<PeriodicLastPosition>,
    ) -> Result<Vec<Result<LastPositionWrite>>> {
        self.write_scoped_character_last_positions(
            authority,
            node,
            writes
                .into_iter()
                .map(|write| ScopedPeriodicLastPosition {
                    write,
                    house: None,
                    pending_vocation_refill: None,
                })
                .collect(),
        )
        .await
    }

    /// §3.3: the Character's last position, read under the session fence of `fence` when a new
    /// runtime actor is admitted. `None` when no row exists (a first login).
    pub async fn read_character_last_position(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<StoredLastPosition>> {
        if fence.character_lease_generation == 0
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Err(error) =
                        assert_session_fence(&mut tx, &fence.item_fence(), &node).await?
                    {
                        return Ok(Err(error));
                    }
                    let stored = load_last_position(&mut tx, fence.character_id).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(stored))
                })
            })
            .await?
    }
}

/// One write of a batch, inside its transaction (which holds the recovery fence and the
/// admission relation locks): the checks and upsert of
/// [`DurabilityRoot::write_character_last_position`]. `Ok(Err(_))` refuses this write only.
async fn write_periodic(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    mut write: PeriodicLastPosition,
    pending_vocation_refill: Option<super::character_build::BuildOccurrence>,
) -> std::result::Result<Result<LastPositionWrite>, DurabilityError> {
    if let Err(error) = validate_fence(&write.fence, &write.record) {
        return Ok(Err(error));
    }
    if write.write_sequence == 0 {
        return Ok(Err(CharacterProgressionError::InvalidInput));
    }
    if let Err(error) = assert_session_fence(tx, &write.fence.item_fence(), node).await? {
        return Ok(Err(error));
    }
    let preserve_vitals = match pending_vocation_refill {
        Some(occurrence) => {
            committed_vocation_refill(tx, write.fence.character_id, occurrence).await?
        }
        None => false,
    };
    if preserve_vitals {
        let Some(stored) = load_last_position_in(tx, write.fence.character_id, true).await? else {
            return Ok(Err(CharacterProgressionError::MissingProgressionState));
        };
        if stored.record.cell == write.record.cell && stored.record.rest == write.record.rest {
            return Ok(Ok(LastPositionWrite::RetainedVitals(stored.record.vitals)));
        }
        write.record.vitals = stored.record.vitals;
    }
    let key = LastPositionKey {
        character_lease_generation: write.fence.character_lease_generation,
        write_sequence: write.write_sequence,
    };
    let outcome =
        upsert_last_position(tx, write.fence.character_id.as_bytes(), key, &write.record).await?;
    let outcome = if preserve_vitals && outcome == LastPositionWrite::Written {
        LastPositionWrite::RetainedVitals(write.record.vitals)
    } else {
        outcome
    };
    Ok(Ok(outcome))
}

/// The build receipt and refill commit in the same transaction. An occurrence
/// retained after a refused build must not suppress a newer live health sample.
pub(super) async fn committed_vocation_refill(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    occurrence: super::character_build::BuildOccurrence,
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_build_receipts
         WHERE build_occurrence_id = encode($1,'hex')::uuid
           AND character_id = encode($2,'hex')::uuid
           AND cause IN ('vocation_choice', 'vocation_trial'))",
    )
    .bind(occurrence.as_bytes().as_slice())
    .bind(character.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

pub(super) fn validate_fence(
    fence: &CurrentCharacterGameplayFence,
    record: &LastPositionRecord,
) -> Result<()> {
    match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { world_id, .. }
            if fence.character_lease_generation != 0 && world_id == record.world_id =>
        {
            Ok(())
        }
        _ => Err(CharacterProgressionError::InvalidInput),
    }
}

/// The one §3.2 upsert, inside a transaction that already holds the session fence (or is the
/// terminal release). It applies only when `key` is greater than the stored key and no pending
/// respawn exists.
pub(super) async fn upsert_last_position(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: &[u8; 16],
    key: LastPositionKey,
    record: &LastPositionRecord,
) -> std::result::Result<LastPositionWrite, DurabilityError> {
    upsert_scoped_last_position(tx, character_id, key, record, None).await
}

pub(super) async fn load_last_position(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
) -> std::result::Result<Option<StoredLastPosition>, DurabilityError> {
    load_last_position_in(tx, character_id, false).await
}

async fn load_last_position_in(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
    lock: bool,
) -> std::result::Result<Option<StoredLastPosition>, DurabilityError> {
    const SQL: &str = "SELECT world_id::text, tile_x, tile_y, tile_floor, coordinate_frame_digest, \
                map_revision_digest, server_artifact_digest, \
                character_lease_generation::text, write_sequence::text, health, mana, rest \
           FROM game_character_last_positions \
          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE";
    let sql = if lock {
        SQL
    } else {
        SQL.trim_end_matches(" FOR UPDATE")
    };
    let row = sqlx::query(sql)
        .bind(character_id.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    row.as_ref().map(decode_row).transpose()
}

fn decode_row(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<StoredLastPosition, DurabilityError> {
    let digest = |column: &str| -> std::result::Result<[u8; 32], DurabilityError> {
        row.try_get::<Vec<u8>, _>(column)?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let world: String = row.try_get("world_id")?;
    let world_id = WorldId::decode(&super::character_progression::uuid_text(&world)?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let vitals = decode_vitals(row.try_get("health")?, row.try_get("mana")?)?;
    let rest = row
        .try_get::<Option<Vec<i32>>, _>("rest")?
        .map(|values| {
            let values = values
                .into_iter()
                .map(u32::try_from)
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            values
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)
        })
        .transpose()?;
    Ok(StoredLastPosition {
        record: LastPositionRecord {
            rest,
            world_id,
            cell: LastPositionCell {
                x: row.try_get("tile_x")?,
                y: row.try_get("tile_y")?,
                floor: row.try_get("tile_floor")?,
            },
            coordinate_frame_digest: digest("coordinate_frame_digest")?,
            map_revision_digest: digest("map_revision_digest")?,
            server_artifact_digest: digest("server_artifact_digest")?,
            vitals,
        },
        key: LastPositionKey {
            character_lease_generation: numeric_u64(row, "character_lease_generation")?,
            write_sequence: numeric_u64(row, "write_sequence")?,
        },
    })
}

/// The stored vitals: both absent (start at the maxima) or both a valid [`LastVitals`]. Anything
/// else is a corrupt row, which fails the read closed as a corrupt cell does.
fn decode_vitals(
    health: Option<i32>,
    mana: Option<i32>,
) -> std::result::Result<Option<LastVitals>, DurabilityError> {
    match (health, mana) {
        (None, None) => Ok(None),
        (Some(health), Some(mana)) => {
            let health = u32::try_from(health).map_err(|_| DurabilityError::InvalidStoredState)?;
            let mana = u32::try_from(mana).map_err(|_| DurabilityError::InvalidStoredState)?;
            LastVitals::new(health, mana)
                .map(Some)
                .ok_or(DurabilityError::InvalidStoredState)
        }
        _ => Err(DurabilityError::InvalidStoredState),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::{LastPositionKey, LastVitals, MAX_VITAL_POOL, decode_vitals};

    /// §3.2 "Order": a later lease always orders after an earlier one, whatever its sequence.
    #[test]
    fn key_orders_by_lease_then_sequence() {
        let key = |character_lease_generation, write_sequence| LastPositionKey {
            character_lease_generation,
            write_sequence,
        };
        assert!(key(2, 1) > key(1, u64::MAX));
        assert!(key(1, 2) > key(1, 1));
        assert!(key(1, 1) == key(1, 1));
    }

    /// CHAR-VITALS-1: a saved actor is alive and within the wire bound.
    #[test]
    fn vitals_are_alive_and_within_the_wire_bound() {
        assert_eq!(LastVitals::new(0, 5), None);
        assert_eq!(LastVitals::new(MAX_VITAL_POOL + 1, 5), None);
        assert_eq!(LastVitals::new(5, MAX_VITAL_POOL + 1), None);
        let vitals = LastVitals::new(1, 0).expect("alive");
        assert_eq!((vitals.health(), vitals.mana()), (1, 0));
        assert!(LastVitals::new(MAX_VITAL_POOL, MAX_VITAL_POOL).is_some());
    }

    /// CHAR-VITALS-1: a stored row holds both vitals or neither; anything else fails closed.
    #[test]
    fn stored_vitals_are_both_or_neither_and_valid() {
        assert_eq!(decode_vitals(None, None).ok(), Some(None));
        assert_eq!(
            decode_vitals(Some(7), Some(0)).ok(),
            Some(LastVitals::new(7, 0))
        );
        for (health, mana) in [
            (Some(7), None),
            (None, Some(7)),
            (Some(0), Some(7)),
            (Some(-1), Some(7)),
            (Some(7), Some(-1)),
            (Some(i32::MAX), Some(7)),
        ] {
            assert!(decode_vitals(health, mana).is_err(), "{health:?} {mana:?}");
        }
    }
}
