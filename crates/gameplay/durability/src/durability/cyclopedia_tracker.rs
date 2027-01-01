//! P22: durable Cyclopedia Bestiary/Bosstiary tracker lists (migration 0586).
//!
//! Crystal keeps both sets on the player (player.cpp:820-865) and saves them as blobs
//! (iologindata_save_player.cpp:523, :1014); here each tracked creature is one row, so the
//! list survives logout and restart. A Bosstiary change needs a credited kill of that boss,
//! for add and remove alike (protocolgame.cpp:2790). The tracker is not progression: it moves
//! no CharacterRevision and uses the item-only fence, whose root lock serializes writers.
use super::character_authority::{
    ReconciledCharacterAuthority, assert_recovery_fence, observe_recovery_fence,
};
use super::character_progression::{assert_item_only_fence, observe_item_only_fence};
use super::db::{
    begin_observation_transaction, begin_semantic_transaction, commit_semantic_read,
    commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerAction, snapshot_fits};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackerKind {
    Bestiary = 1,
    Bosstiary = 2,
}

// TibiaWiki, Cyclopedia § Bestiary (revision 1150704).
const MAX_BESTIARY_TRACKED: i64 = 50;

fn accepts_add(kind: TrackerKind, inserted: bool, count: i64, key_bytes: i64) -> bool {
    if kind == TrackerKind::Bestiary && inserted && count > MAX_BESTIARY_TRACKED {
        return false;
    }
    usize::try_from(count)
        .ok()
        .zip(usize::try_from(key_bytes).ok())
        .is_some_and(|(count, key_bytes)| snapshot_fits(count, key_bytes))
}

/// One tracked creature and its stored kill count (0 before the first credited kill).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedCreature {
    pub creature_key: String,
    pub kill_count: u64,
}

const LIST: &str = "SELECT t.creature_key, COALESCE(b.kill_count, s.kill_count, 0) \
    FROM game_character_cyclopedia_tracker t \
    LEFT JOIN game_character_bestiary_progress b ON $2 = 1 AND b.character_id = t.character_id AND b.race_key = t.creature_key \
    LEFT JOIN game_character_bosstiary_progress s ON $2 = 2 AND s.character_id = t.character_id AND s.boss_key = t.creature_key \
    WHERE t.character_id = encode($1,'hex')::uuid AND t.tracker_kind = $2 \
    ORDER BY t.creature_key LIMIT $3";

async fn tracker_session_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    allow_house_observation: bool,
) -> Result<bool, DurabilityError> {
    if assert_item_only_fence(tx, fence, node).await?.is_ok() {
        return Ok(true);
    }
    if !allow_house_observation
        || !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        )
    {
        return Ok(false);
    }
    let origin: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(origin_channel_id) FROM game_durability_reconnect_sessions \
         WHERE game_session_id=encode($1,'hex')::uuid AND runtime_scope_house_key IS NOT NULL",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .flatten();
    let Some(origin) = origin.and_then(|bytes| bytes.try_into().ok()) else {
        return Ok(false);
    };
    // A named House read independently proves its session, lease, scope and origin.
    Ok(
        super::house_hireling::fence::assert_house_custody_fence(tx, node, fence, origin)
            .await?
            .is_some(),
    )
}

async fn load_tracker_rows(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    kind: TrackerKind,
    limit: i64,
) -> Result<Vec<TrackedCreature>, DurabilityError> {
    let rows: Vec<(String, i64)> = sqlx::query_as(LIST)
        .bind(character)
        .bind(kind as i16)
        .bind(limit)
        .fetch_all(&mut **tx)
        .await?;
    rows.into_iter()
        .map(|(creature_key, kill_count)| {
            let kill_count =
                u64::try_from(kill_count).map_err(|_| DurabilityError::InvalidStoredState)?;
            Ok(TrackedCreature {
                creature_key,
                kill_count,
            })
        })
        .collect()
}

fn tracker_row_limit() -> Result<i64, DurabilityError> {
    i64::try_from(oteryn_protocol_oteryn::cyclopedia_tracker::MAX_TRACKED)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

impl DurabilityRoot {
    /// Both lists in the first snapshot share one read and one current custody proof. A House
    /// proves its custody with locks, so only a Channel session reads from the pool.
    pub async fn read_cyclopedia_trackers(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<(Vec<TrackedCreature>, Vec<TrackedCreature>)>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let node = node.clone();
        let pooled = matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        );
        self.run_read(pooled, &mut (), move |holder, deadline, ()| {
            Box::pin(async move {
                let mut tx = if pooled {
                    begin_observation_transaction(holder, deadline).await?
                } else {
                    begin_semantic_transaction(holder, deadline).await?
                };
                let current = if pooled {
                    observe_recovery_fence(&mut tx, &recovery).await?;
                    observe_item_only_fence(&mut tx, &fence, &node)
                        .await?
                        .is_ok()
                } else {
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    tracker_session_current(&mut tx, &node, &fence, true).await?
                };
                if !current {
                    return Ok(None);
                }
                let character = fence.character_id.as_bytes().as_slice();
                let limit = tracker_row_limit()?;
                let bestiary =
                    load_tracker_rows(&mut tx, character, TrackerKind::Bestiary, limit).await?;
                let bosstiary =
                    load_tracker_rows(&mut tx, character, TrackerKind::Bosstiary, limit).await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(Some((bestiary, bosstiary)))
            })
        })
        .await
    }

    /// Applies `change` (or only reads, when `None`) and returns the resulting list. `Ok(None)`
    /// is a refusal: a stale fence, a Bosstiary change before the boss's first credited kill,
    /// an add past the wire bound, or a new Bestiary entry past its gameplay cap.
    /// A new Bestiary entry reconciles retired rows using `is_known` before counting slots.
    /// A refusal writes nothing.
    #[allow(clippy::too_many_arguments)]
    pub async fn cyclopedia_tracker(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        kind: TrackerKind,
        change: Option<(TrackerAction, &str)>,
        permit: super::spell_owner_commit::SpellLanePermit,
        mut is_known: impl Fn(&str) -> bool + Send,
    ) -> Result<Option<Vec<TrackedCreature>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let node = node.clone();
        let change = change.map(|(action, key)| (action, key.to_owned()));
        let mut execute = async |observe: bool| {
            let recovery = recovery.clone();
            let node = node.clone();
            let change = change.clone();
            self.issue_semantic_pass_in_turn().await?.run_with_context(&mut is_known, move |holder, deadline, is_known| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if !tracker_session_current(&mut tx, &node, &fence, change.is_none()).await? {
                return if observe { Err(DurabilityError::CommitOutcomeUnknown) } else { Ok(None) };
            }
            let character = fence.character_id.as_bytes().as_slice();
            let limit = tracker_row_limit()?;
            if !observe && let Some((action, key)) = &change {
                if kind == TrackerKind::Bosstiary {
                    let killed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2 AND kill_count>0)")
                        .bind(character).bind(key).fetch_one(&mut *tx).await?;
                    if !killed {
                        return Ok(None);
                    }
                }
                match action {
                    TrackerAction::Add => {
                        let inserted = sqlx::query("INSERT INTO game_character_cyclopedia_tracker(character_id,tracker_kind,creature_key) VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
                            .bind(character).bind(kind as i16).bind(key).execute(&mut *tx).await?.rows_affected() != 0;
                        if inserted && kind == TrackerKind::Bestiary {
                            // Stored lists fit the wire count, plus the row just inserted here.
                            let mut stale: Vec<String> = sqlx::query_scalar(
                                "SELECT creature_key FROM game_character_cyclopedia_tracker \
                                 WHERE character_id = encode($1,'hex')::uuid AND tracker_kind = $2 LIMIT $3",
                            )
                            .bind(character).bind(kind as i16).bind(limit + 1).fetch_all(&mut *tx).await?;
                            stale.retain(|key| !is_known(key));
                            if !stale.is_empty() {
                                sqlx::query(
                                    "DELETE FROM game_character_cyclopedia_tracker \
                                     WHERE character_id = encode($1,'hex')::uuid AND tracker_kind = $2 AND creature_key = ANY($3)",
                                )
                                .bind(character).bind(kind as i16).bind(stale).execute(&mut *tx).await?;
                            }
                        }
                        let (count, key_bytes): (i64, i64) = sqlx::query_as("SELECT count(*), COALESCE(sum(octet_length(creature_key)),0)::bigint FROM game_character_cyclopedia_tracker WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=$2")
                            .bind(character).bind(kind as i16).fetch_one(&mut *tx).await?;
                        if !accepts_add(kind, inserted, count, key_bytes) {
                            return Ok(None);
                        }
                    }
                    TrackerAction::Remove => {
                        sqlx::query("DELETE FROM game_character_cyclopedia_tracker WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=$2 AND creature_key=$3")
                            .bind(character).bind(kind as i16).bind(key).execute(&mut *tx).await?;
                    }
                }
            }
            let rows = load_tracker_rows(&mut tx, character, kind, limit).await?;
            if observe || change.is_none() {
                commit_semantic_read(tx, deadline).await?;
                if let Some((action, key)) = &change
                    && rows.iter().any(|row| &row.creature_key == key) != matches!(action, TrackerAction::Add)
                {
                    return Ok(None);
                }
            } else {
                commit_semantic_transaction(tx, deadline).await?;
            }
            Ok(Some(rows))
            })).await
        };
        let result = execute(false).await;
        // The write is over. A receipt probe may now wait for a replacement holder.
        drop(permit);
        match result {
            Err(
                error @ (DurabilityError::CommitOutcomeUnknown
                | DurabilityError::RootPassDeadlineExceeded),
            ) if change.is_some() => execute(true).await.map_err(|_| error),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TrackerKind, accepts_add};

    #[test]
    fn cyclopedia_tracker_add_applies_bestiary_cap_to_new_rows() {
        // TibiaWiki, Cyclopedia § Bestiary (revision 1150704).
        let cap = 50;
        assert!(accepts_add(TrackerKind::Bestiary, true, cap, cap * 20));
        let over = cap + 1;
        assert!(!accepts_add(TrackerKind::Bestiary, true, over, over * 20));
        assert!(accepts_add(TrackerKind::Bestiary, false, over, over * 20));
        assert!(accepts_add(TrackerKind::Bosstiary, true, over, over * 20));
    }
}
