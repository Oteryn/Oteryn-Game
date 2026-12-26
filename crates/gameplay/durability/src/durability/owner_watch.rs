//! The once-per-second proof that a channel still owns its scope and that the copies in its
//! memory still match PostgreSQL.
//!
//! One bounded read answers for the whole channel: the scope assignment and its admission
//! guard, the World policy publication, and for each named session the current session row and
//! the revision of every row whose value the channel keeps. It is one READ ONLY transaction: it
//! locks nothing, writes nothing, and never uses the root holder. It runs on the
//! retained-receipt connection of the same verified endpoint.
use super::character_authority::{ReconciledCharacterAuthority, observe_recovery_fence};
use super::character_equipment::{EquippedItem, MovementEquipmentSnapshot};
use super::character_proficiency::StoredProficiencyTrack;
use super::db::{DB_PASS_DEADLINE, begin_observation_transaction};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::{
    NodeIncarnationProof, assignment_scope_key, observe_current_incarnation,
};
use super::{DurabilityError, DurabilityRoot};
use crate::domain::CharacterId;
use crate::foundation::{GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_quests::quest::task_board::TALISMAN_PATHS;
use sqlx::Row;
use sqlx::types::Uuid;

#[path = "owner_watch/enforcement.rs"]
mod enforcement;
#[path = "owner_watch/timer_facts.rs"]
mod timer_facts;
pub use enforcement::{EnforcementChange, enforcement_changes};
pub use timer_facts::{GuildStanding, OrdinarySession, TimerFacts};

/// What the assignment says about the node that asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerStanding {
    /// This node holds the scope at the asked ownership generation.
    Held,
    /// The scope is not ready or its history is not proven. Another owner is not named.
    Suspended,
    /// Another node, registration or ownership generation holds the scope.
    Replaced,
}

/// The session authority one copy was read under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerIdentity {
    pub character: [u8; 16],
    pub connection_generation: u64,
    pub character_lease_generation: u64,
    pub scope_ownership_generation: u64,
}

impl From<&CurrentCharacterItemFence> for OwnerIdentity {
    fn from(fence: &CurrentCharacterItemFence) -> Self {
        Self {
            character: *fence.character_id.as_bytes(),
            connection_generation: fence.connection_generation.get(),
            character_lease_generation: fence.character_lease_generation,
            scope_ownership_generation: fence.scope_ownership_generation.get(),
        }
    }
}

/// The current rows of one session the channel asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedSession {
    pub session: GameSessionId,
    /// The session row is absent or terminal.
    pub ended: bool,
    /// Present only for an active session of this scope whose character lease is current.
    pub identity: Option<OwnerIdentity>,
    /// [`MovementEquipmentSnapshot::watch_stamp`] of the stored rows.
    pub worn: Option<String>,
    /// [`EquippedItem::quiver_stamp`] of every direct entry of an item in the Extra or Shield
    /// slot, in the order of the quiver read.
    pub quiver: Vec<String>,
    /// [`proficiency_stamp`] of the stored tracks.
    pub proficiency: Option<String>,
    /// The Task Board and the talisman levels; absent without a board.
    pub talisman: Option<String>,
    pub pvp_revision: Option<u64>,
    /// The occurrence of the last Cyclopedia write; absent without a row.
    pub discovery: Option<String>,
    /// Whether the Character holds a stored promotion.
    pub promoted: bool,
    /// Raised by every writer outside the channel; zero while none has written.
    pub external_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerWatch {
    pub standing: OwnerStanding,
    /// The publication revision of the scope's admission guard, which names the World policy.
    pub publication: Option<String>,
    /// The city whose bank the World's current robbery closes or has just reopened.
    pub robbed_city: Option<String>,
    pub sessions: Vec<WatchedSession>,
}

fn total(values: impl Iterator<Item = u64>) -> u128 {
    values.map(u128::from).sum()
}

impl MovementEquipmentSnapshot {
    /// Every stored value of this snapshot that can change, in the text form the watch
    /// statement builds from the same rows.
    #[must_use]
    pub fn watch_stamp(&self) -> String {
        let equipment = self.equipment();
        let revisions = total(equipment.items.iter().map(|item| item.state_revision));
        let tiers = total(equipment.items.iter().map(|item| u64::from(item.tier)));
        let remaining = total(
            equipment
                .items
                .iter()
                .filter_map(|item| item.wear?.stored_remaining_ms?),
        );
        let imbued = total(
            self.imbuements()
                .iter()
                .map(|row| u64::from(row.remaining_ms)),
        );
        format!(
            "{}:{}:{revisions}:{tiers}:{remaining}:{}:{imbued}",
            equipment.revision,
            equipment.items.len(),
            self.imbuements().len(),
        )
    }
}

impl EquippedItem {
    /// One quiver entry in the text form the watch statement builds from the same rows.
    #[must_use]
    pub fn quiver_stamp(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}",
            self.slot,
            self.tier,
            Uuid::from_bytes(self.item_instance_id),
            self.state_revision,
            self.quantity,
        )
    }
}

/// The item and the state revision that an [`EquippedItem::quiver_stamp`] names.
#[must_use]
pub fn stamped_quiver_entry(stamp: &str) -> Option<([u8; 16], u64)> {
    let mut parts = stamp.split(':').skip(2);
    let item = Uuid::parse_str(parts.next()?).ok()?;
    Some((*item.as_bytes(), parts.next()?.parse().ok()?))
}

/// The revision of the equipment that a [`MovementEquipmentSnapshot::watch_stamp`] names.
#[must_use]
pub fn stamped_equipment_revision(stamp: &str) -> Option<u64> {
    stamp.split(':').next()?.parse().ok()
}

/// Every write of a track stores a later Character revision, and no track is deleted.
#[must_use]
pub fn proficiency_stamp(tracks: &[StoredProficiencyTrack]) -> String {
    let revisions = total(
        tracks
            .iter()
            .map(|track| track.committed_character_revision.get()),
    );
    format!("{}:{revisions}", tracks.len())
}

/// The board of one Character and its talisman levels. Every write of either stores a later
/// Character revision. The arguments are the SQL terms of the Character and the level tracks.
macro_rules! talisman_stamp {
    ($character:literal, $tracks:literal) => {
        concat!(
            "(SELECT tb.committed_character_revision::text || ':' || levels.stamp \
              FROM game_character_task_boards tb \
              CROSS JOIN LATERAL (SELECT count(*)::text \
                  || ':' || COALESCE(sum(qt.committed_character_revision),0)::text AS stamp \
                FROM game_character_quest_tracks qt \
                WHERE qt.character_id = tb.character_id AND qt.track_key = ANY(",
            $tracks,
            "::text[])) levels WHERE tb.character_id = ",
            $character,
            ")"
        )
    };
}

/// The stamp of the rows `read_talisman_in_item_transaction` reads. The caller holds the
/// Character root lock.
pub(super) async fn read_talisman_stamp(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
) -> Result<Option<String>, DurabilityError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT ",
        talisman_stamp!("encode($1,'hex')::uuid", "$2")
    ))
    .bind(character.as_bytes().as_slice())
    .bind(TALISMAN_PATHS.as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

/// One row per asked session, or one row without a session when none is asked.
/// Every value comes from one statement snapshot.
const WATCH: &str = concat!(
    "SELECT a.state = 1 AND g.ready \
        AND g.ownership_generation = a.ownership_generation AS published, \
      a.ownership_generation::text AS generation, \
      a.holder_node_id = encode($3,'hex')::uuid \
        AND a.holder_registration_revision = $4::text::numeric(20,0) AS holds, \
      a.holder_node_id IS NOT NULL AS assigned, \
      game_runtime_scope_assignment_observation_valid($1) AS history, \
      g.publication_revision::text AS publication, \
      (SELECT o.city FROM game_world_reset_active r \
        JOIN game_bank_robbery_occurrences o USING (world_id, reset_epoch) \
        WHERE r.world_id = encode($6,'hex')::uuid AND o.state BETWEEN 1 AND 3) AS robbed, \
      asked.id AS session, s.session_state, \
      s.character_id, s.current_generation::text AS connection, \
      s.character_lease_generation::text AS lease, \
      s.scope_ownership_generation::text AS scope, \
      COALESCE(s.runtime_scope_kind = 1 \
        AND s.runtime_scope_world_id = encode($6,'hex')::uuid \
        AND s.runtime_scope_channel_id = encode($7,'hex')::uuid, FALSE) \
        AND EXISTS (SELECT 1 FROM game_durability_admission_character_guards c \
          WHERE c.character_id = s.character_id AND c.eligible \
            AND c.lease_generation = s.character_lease_generation \
            AND c.holder_game_session_id = s.game_session_id) AS here, \
      worn.stamp AS worn, p.revision::text AS pvp, d.occurrence::text AS discovery, \
      x.external_revision::text AS external, \
      EXISTS (SELECT 1 FROM game_character_promotions pr \
        WHERE pr.character_id = s.character_id) AS promoted, \
      quiver.entries AS quiver, proficiency.stamp AS proficiency, ",
    talisman_stamp!("s.character_id", "$8"),
    " AS talisman \
    FROM (SELECT 1) one \
    LEFT JOIN game_runtime_scope_assignments a ON a.scope_key = $1 \
    LEFT JOIN game_durability_admission_runtime_guards g ON g.scope_key = $2 \
    LEFT JOIN unnest($5::uuid[]) AS asked(id) ON TRUE \
    LEFT JOIN game_durability_reconnect_sessions s ON s.game_session_id = asked.id \
    LEFT JOIN game_character_pvp_state p ON p.character_id = s.character_id \
    LEFT JOIN game_character_cyclopedia d ON d.character_id = s.character_id \
    LEFT JOIN game_character_external_revisions x ON x.character_id = s.character_id \
    LEFT JOIN LATERAL (SELECT e.revision::text \
        || ':' || slots.stamp || ':' || imbued.stamp AS stamp \
      FROM game_character_equipment_state e \
      CROSS JOIN LATERAL (SELECT count(*)::text \
          || ':' || COALESCE(sum(i.state_revision),0)::text \
          || ':' || COALESCE(sum(t.tier),0)::text \
          || ':' || COALESCE(sum(ts.remaining_ms),0)::text AS stamp \
        FROM game_character_equipment_slots es \
        JOIN game_item_instances i ON i.item_instance_id = es.item_instance_id \
        LEFT JOIN game_item_tiers t ON t.item_instance_id = i.item_instance_id \
        LEFT JOIN game_item_timed_states ts ON ts.item_instance_id = i.item_instance_id \
        WHERE es.character_id = s.character_id) slots \
      CROSS JOIN LATERAL (SELECT count(*)::text \
          || ':' || COALESCE(sum(b.remaining_ms),0)::text AS stamp \
        FROM (SELECT item_instance_id, world_id FROM game_character_equipment_slots \
              WHERE character_id = s.character_id \
              UNION ALL SELECT item_instance_id, world_id FROM game_item_container_slots \
              WHERE character_id = s.character_id) held \
        JOIN game_item_instances i ON i.item_instance_id = held.item_instance_id \
        JOIN game_item_imbuements b ON b.item_instance_id = i.item_instance_id \
        WHERE i.lifecycle = 1 AND i.world_id = encode($6,'hex')::uuid \
          AND held.world_id = i.world_id) imbued \
      WHERE e.character_id = s.character_id) worn ON TRUE \
    LEFT JOIN LATERAL (SELECT array_agg(qs.slot::text \
          || ':' || COALESCE(t.tier,0)::text \
          || ':' || i.item_instance_id::text \
          || ':' || i.state_revision::text \
          || ':' || i.quantity::text \
          ORDER BY qs.slot DESC, n.placement_ordinal DESC) AS entries \
      FROM game_character_equipment_slots qs \
      JOIN game_item_nested_entries n ON n.parent_item_instance_id = qs.item_instance_id \
      JOIN game_item_instances i ON i.item_instance_id = n.item_instance_id \
      LEFT JOIN game_item_tiers t ON t.item_instance_id = i.item_instance_id \
      WHERE qs.character_id = s.character_id AND qs.slot IN (6,10) \
        AND i.lifecycle = 1 AND i.world_id = encode($6,'hex')::uuid) quiver ON TRUE \
    LEFT JOIN LATERAL (SELECT count(*)::text \
          || ':' || COALESCE(sum(cp.committed_character_revision),0)::text AS stamp \
      FROM game_character_proficiency cp \
      WHERE cp.character_id = s.character_id) proficiency ON TRUE"
);

fn number(text: Option<String>) -> Result<Option<u64>, DurabilityError> {
    text.map(|text| {
        text.parse()
            .map_err(|_| DurabilityError::InvalidStoredState)
    })
    .transpose()
}

fn standing(
    row: &sqlx::postgres::PgRow,
    generation: ScopeOwnershipGeneration,
    incarnation: bool,
) -> Result<OwnerStanding, DurabilityError> {
    let flag =
        |name: &str| Ok::<_, DurabilityError>(row.try_get::<Option<bool>, _>(name)? == Some(true));
    let assigned = number(row.try_get("generation")?)?;
    // An assignment that names another holder, or a later generation of this one, is a
    // committed successor. An unassigned scope names nobody.
    if assigned.is_some_and(|assigned| assigned > generation.get())
        || (flag("assigned")? && !flag("holds")?)
    {
        return Ok(OwnerStanding::Replaced);
    }
    Ok(
        if incarnation
            && assigned == Some(generation.get())
            && flag("holds")?
            && flag("published")?
            && flag("history")?
        {
            OwnerStanding::Held
        } else {
            OwnerStanding::Suspended
        },
    )
}

fn watched(row: &sqlx::postgres::PgRow) -> Result<Option<WatchedSession>, DurabilityError> {
    let Some(asked) = row.try_get::<Option<Uuid>, _>("session")? else {
        return Ok(None);
    };
    let session =
        GameSessionId::decode(asked.as_bytes()).map_err(|_| DurabilityError::InvalidStoredState)?;
    let state = row.try_get::<Option<i16>, _>("session_state")?;
    // Stored states: 1 reconnectable, 2 active, 3 terminal.
    let identity = if state == Some(2) && row.try_get::<Option<bool>, _>("here")? == Some(true) {
        let missing = || DurabilityError::InvalidStoredState;
        Some(OwnerIdentity {
            character: *row
                .try_get::<Option<Uuid>, _>("character_id")?
                .ok_or_else(missing)?
                .as_bytes(),
            connection_generation: number(row.try_get("connection")?)?.ok_or_else(missing)?,
            character_lease_generation: number(row.try_get("lease")?)?.ok_or_else(missing)?,
            scope_ownership_generation: number(row.try_get("scope")?)?.ok_or_else(missing)?,
        })
    } else {
        None
    };
    Ok(Some(WatchedSession {
        session,
        ended: matches!(state, None | Some(3)),
        identity,
        worn: row.try_get("worn")?,
        quiver: row
            .try_get::<Option<Vec<String>>, _>("quiver")?
            .unwrap_or_default(),
        proficiency: row.try_get("proficiency")?,
        talisman: row.try_get("talisman")?,
        pvp_revision: number(row.try_get("pvp")?)?,
        discovery: row.try_get("discovery")?,
        promoted: row.try_get("promoted")?,
        external_revision: number(row.try_get("external")?)?.unwrap_or(0),
    }))
}

impl DurabilityRoot {
    /// Reads the current owner of a Channel scope and the row revisions of its sessions.
    ///
    /// Bounded by [`DB_PASS_DEADLINE`]. Any error says nothing about the owner: the caller's
    /// last successful read keeps its age.
    pub async fn read_owner_watch(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        sessions: &[GameSessionId],
    ) -> Result<OwnerWatch, DurabilityError> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = scope
        else {
            return Err(DurabilityError::Unavailable);
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let assignment = assignment_scope_key(scope);
        // Assignment and runtime guard keys have separate kind numbers; a Channel is 1 in both.
        let mut runtime = assignment;
        runtime[0] = 1;
        let asked: Vec<Uuid> = sessions
            .iter()
            .map(|session| Uuid::from_bytes(*session.as_bytes()))
            .collect();
        let deadline = tokio::time::Instant::now() + DB_PASS_DEADLINE;
        let pool = self.retained_receipt_publisher_pool()?;
        let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let read = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_observation_transaction(&mut holder, deadline).await?;
            observe_recovery_fence(&mut tx, &recovery).await?;
            let incarnation = observe_current_incarnation(&mut tx, node).await?;
            let rows = sqlx::query(WATCH)
                .bind(assignment.as_slice())
                .bind(runtime.as_slice())
                .bind(node.fact().node_id().as_bytes().as_slice())
                .bind(node.fact().registration_revision().to_string())
                .bind(asked)
                .bind(world_id.as_bytes().as_slice())
                .bind(channel_id.as_bytes().as_slice())
                .bind(TALISMAN_PATHS.as_slice())
                .fetch_all(&mut *tx)
                .await?;
            tx.rollback().await?;
            let first = rows.first().ok_or(DurabilityError::InvalidStoredState)?;
            Ok::<_, DurabilityError>(OwnerWatch {
                standing: standing(first, generation, incarnation)?,
                publication: first.try_get("publication")?,
                robbed_city: first.try_get("robbed")?,
                sessions: rows
                    .iter()
                    .filter_map(|row| watched(row).transpose())
                    .collect::<Result<_, DurabilityError>>()?,
            })
        })
        .await;
        match read {
            Ok(read) => read,
            Err(_) => {
                // Never reuse a session that may still be completing a timed-out read.
                holder.close_on_drop();
                Err(DurabilityError::RootPassDeadlineExceeded)
            }
        }
    }
}

#[cfg(test)]
#[path = "owner_watch/writers_tests.rs"]
mod writers_tests;
