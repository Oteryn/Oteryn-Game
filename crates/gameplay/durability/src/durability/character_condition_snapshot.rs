//! Logout snapshots are written only under the current native character/session fence.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::item_use::ItemUseError;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::durability::db::commit_semantic_read;
use oteryn_gameplay_domain::domain::hireling::food::GourmetConditions;
use sqlx::Row;
use std::time::{Duration, Instant};

/// Remaining spell and group cooldowns, stored beside the condition codec
/// against the row's own `saved_at` clock like the PvE logout block.
const SPELL_COOLDOWNS_FIELD: &str = "spell_cooldowns_remaining_us";

#[derive(Debug, Clone)]
pub struct CharacterConditionSnapshot {
    pub lease_generation: u64,
    pub content_digest: [u8; 32],
    pub conditions: serde_json::Value,
    /// A live PvE logout deadline on this process's clock. The database
    /// persists the time remaining against its own `saved_at` clock.
    pub pve_logout_deadline: Option<Instant>,
    /// Active spell (`spell:<key>`) and group (`group:<key>`) cooldown
    /// deadlines on this process's clock, sorted by key.
    pub spell_cooldowns: Vec<(String, Instant)>,
}
impl CharacterConditionSnapshot {
    fn valid_cooldown_keys<'a>(mut keys: impl Iterator<Item = &'a str>) -> bool {
        let mut previous: Option<&str> = None;
        let mut count = 0usize;
        keys.all(|key| {
            count += 1;
            let ordered = previous.is_none_or(|previous| previous < key);
            previous = Some(key);
            ordered
                && count <= oteryn_protocol_oteryn::presentation::MAX_COOLDOWN_ENTRIES
                && key.split_once(':').is_some_and(|(family, key)| {
                    matches!(family, "spell" | "group") && !key.is_empty()
                })
        })
    }

    fn valid(&self) -> bool {
        self.lease_generation > 0
            && Self::valid_cooldown_keys(self.spell_cooldowns.iter().map(|(key, _)| key.as_str()))
            && self
                .conditions
                .get("schema")
                .and_then(serde_json::Value::as_u64)
                == Some(1)
            && self
                .conditions
                .get("conditions")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|conditions| conditions.len() <= 32)
            && oteryn_gameplay_foundation::foundation::condition::ConditionStore::from_persistent_snapshot(&self.conditions, 0).is_ok()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginConditionReadPhase {
    Conditions,
    Gourmet,
}

impl LoginConditionReadPhase {
    pub const fn phase(self) -> &'static str {
        match self {
            Self::Conditions => "conditions",
            Self::Gourmet => "gourmet",
        }
    }
}

async fn read_conditions_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: crate::domain::CharacterId,
) -> Result<Option<CharacterConditionSnapshot>, DurabilityError> {
    let sampled_at = Instant::now();
    let row = sqlx::query("SELECT character_lease_generation::text, content_digest, \
        snapshot - 'pve_logout_remaining_us' - 'spell_cooldowns_remaining_us' AS snapshot, \
        snapshot->'spell_cooldowns_remaining_us' AS spell_cooldowns, \
        GREATEST(0, (extract(epoch FROM (clock_timestamp() - saved_at)) * 1000000)::bigint) AS offline_us, \
        GREATEST(0, COALESCE((snapshot->>'pve_logout_remaining_us')::bigint, 0) \
            - GREATEST(0, (extract(epoch FROM (clock_timestamp() - saved_at)) * 1000000)::bigint)) AS pve_logout_remaining_us \
        FROM game_character_condition_snapshots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    row.map(|row| {
        let remaining = row.try_get::<i64, _>("pve_logout_remaining_us")?;
        let offline_us = u64::try_from(row.try_get::<i64, _>("offline_us")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let stored: Vec<(String, u64)> = row
            .try_get::<Option<serde_json::Value>, _>("spell_cooldowns")?
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| DurabilityError::InvalidStoredState)?
            .unwrap_or_default();
        if !CharacterConditionSnapshot::valid_cooldown_keys(
            stored.iter().map(|(key, _)| key.as_str()),
        ) {
            return Err(DurabilityError::InvalidStoredState);
        }
        let mut spell_cooldowns = Vec::with_capacity(stored.len());
        for (key, remaining) in stored {
            // The time spent offline counts against every cooldown.
            let left = remaining.saturating_sub(offline_us);
            if left > 0 {
                spell_cooldowns.push((
                    key,
                    sampled_at
                        .checked_add(Duration::from_micros(left))
                        .ok_or(DurabilityError::InvalidStoredState)?,
                ));
            }
        }
        Ok::<_, DurabilityError>(CharacterConditionSnapshot {
            lease_generation: row
                .try_get::<String, _>("character_lease_generation")?
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            content_digest: row
                .try_get::<Vec<u8>, _>("content_digest")?
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            conditions: row.try_get("snapshot")?,
            pve_logout_deadline: if remaining > 0 {
                Some(
                    sampled_at
                        .checked_add(Duration::from_micros(remaining as u64))
                        .ok_or(DurabilityError::InvalidStoredState)?,
                )
            } else {
                None
            },
            spell_cooldowns,
        })
    })
    .transpose()
}

impl DurabilityRoot {
    /// Fresh entry only: restore the two Character condition sources in order.
    /// This grants no runtime authority. The outer entry owner must independently
    /// revalidate the session, Character revision, assignment and transport.
    pub async fn read_login_condition_sources(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: crate::domain::CharacterId,
    ) -> Result<
        (Option<CharacterConditionSnapshot>, GourmetConditions),
        (LoginConditionReadPhase, ItemUseError),
    > {
        let conditions = LoginConditionReadPhase::Conditions;
        let recovery = authority
            .record_for(self)
            .map_err(|_| (conditions, ItemUseError::AuthorityRejected))?;
        let pass = self
            .try_issue_semantic_pass()
            .map_err(|error| (conditions, error.into()))?;
        let mut phase = conditions;
        let result = pass
            .run_with_context(&mut phase, move |holder, deadline, phase| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let conditions = read_conditions_in_transaction(&mut tx, character).await?;
                    *phase = LoginConditionReadPhase::Gourmet;
                    let gourmet = super::item_use::gourmet::read_conditions_in_transaction(
                        &mut tx, character,
                    )
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok((conditions, gourmet))
                })
            })
            .await;
        result.map_err(|error| (phase, error.into()))
    }

    /// Data only; the admission owner independently proves its new live authority.
    pub async fn read_character_conditions(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: crate::domain::CharacterId,
    ) -> Result<Option<CharacterConditionSnapshot>, ItemUseError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let saved = read_conditions_in_transaction(&mut tx, character).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(saved))
                })
            })
            .await?
    }

    pub async fn save_character_conditions(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        origin_channel: [u8; 16],
        saved: CharacterConditionSnapshot,
    ) -> Result<(), ItemUseError> {
        if !saved.valid() || saved.lease_generation != fence.character_lease_generation {
            return Err(ItemUseError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let current = match fence.runtime_scope {
                crate::foundation::RuntimeScopeRefV1::Instance { .. } => super::house_hireling::fence::assert_house_custody_fence(&mut tx, &node, &fence, origin_channel).await?.is_some(),
                _ => super::house_hireling::fence::assert_inventory_fence(&mut tx, &node, &fence, origin_channel).await?,
            };
            if !current { return Ok(Err(ItemUseError::AuthorityRejected)); }
            // Keep the optional wall-time metadata outside the condition codec. A
            // repeated checkout uses the original cutoff and saves less time.
            let mut snapshot = saved.conditions;
            if let Some(deadline) = saved.pve_logout_deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let micros = i64::try_from(remaining.as_micros()).map_err(|_| DurabilityError::InvalidStoredState)?;
                if micros > 0 {
                    snapshot["pve_logout_remaining_us"] = serde_json::Value::from(micros);
                }
            }
            let now = Instant::now();
            let cooldowns: Vec<(String, u64)> = saved.spell_cooldowns.into_iter().filter_map(|(key, deadline)| {
                let micros = u64::try_from(deadline.saturating_duration_since(now).as_micros()).ok()?;
                (micros > 0).then_some((key, micros))
            }).collect();
            if !cooldowns.is_empty() {
                snapshot[SPELL_COOLDOWNS_FIELD] = serde_json::to_value(cooldowns).map_err(|_| DurabilityError::InvalidStoredState)?;
            }
            sqlx::query("INSERT INTO game_character_condition_snapshots(character_id,character_lease_generation,content_digest,snapshot) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4) ON CONFLICT(character_id) DO UPDATE SET character_lease_generation=EXCLUDED.character_lease_generation,content_digest=EXCLUDED.content_digest,snapshot=EXCLUDED.snapshot,saved_at=EXCLUDED.saved_at")
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(saved.lease_generation.to_string())
                .bind(saved.content_digest.as_slice()).bind(snapshot).execute(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(()))
        })).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn character_condition_snapshot_refuses_unversioned_unbounded_or_unfenced_input() {
        let mut snapshot = CharacterConditionSnapshot {
            lease_generation: 1,
            content_digest: [7; 32],
            conditions: serde_json::json!({"schema":1,"conditions":[]}),
            pve_logout_deadline: None,
            spell_cooldowns: Vec::new(),
        };
        assert!(snapshot.valid());
        let later = Instant::now();
        snapshot.spell_cooldowns = vec![
            ("group:healing".into(), later),
            ("spell:exura".into(), later),
        ];
        assert!(snapshot.valid());
        for keys in [
            vec!["spell:exura", "group:healing"],
            vec!["spell:exura", "spell:exura"],
            vec!["spell:"],
            vec!["item:exura"],
        ] {
            snapshot.spell_cooldowns = keys.into_iter().map(|key| (key.into(), later)).collect();
            assert!(
                !snapshot.valid(),
                "unordered, duplicate or unknown cooldown keys are refused"
            );
        }
        snapshot.spell_cooldowns = Vec::new();
        snapshot.lease_generation = 0;
        assert!(!snapshot.valid());
        snapshot.lease_generation = 1;
        for conditions in [
            serde_json::Value::Null,
            serde_json::json!({"schema":2,"conditions":[]}),
            serde_json::json!({"schema":1,"conditions":[null]}),
            serde_json::json!({"schema":1,"conditions":vec![serde_json::Value::Null;33]}),
        ] {
            snapshot.conditions = conditions;
            assert!(!snapshot.valid());
        }
    }
}
