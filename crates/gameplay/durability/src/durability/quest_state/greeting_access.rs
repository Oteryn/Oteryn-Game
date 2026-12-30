//! A dated access grant may outlive a later increase in the entry level.
use super::super::db::commit_semantic_read;
use super::*;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    npc: String,
    portals: Vec<String>,
    quest: String,
    grant: String,
    access: String,
    value: i64,
    minimum_level: u32,
    before_ms: i64,
    #[serde(rename = "sources")]
    _sources: Vec<String>,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded gates are a build defect"
)]
static GATES: LazyLock<Vec<Gate>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/greeting-access.json"
    ))
    .expect("greeting access rules")
});

pub fn for_npc(npc: &str) -> Option<&'static Gate> {
    GATES.iter().find(|r| r.npc == npc)
}

pub(crate) async fn prior_access(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    portal: &str,
) -> StoredResult<bool> {
    let Some(rule) = GATES.iter().find(|r| r.portals.iter().any(|p| p == portal)) else {
        return Ok(false);
    };
    rule.earned(tx, character).await
}

impl Gate {
    async fn earned(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        character: CharacterId,
    ) -> StoredResult<bool> {
        // Portal uses can rewrite the track. Date the purchase, not its latest revision.
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
            SELECT 1 FROM game_character_quest_tracks t
            JOIN game_character_quest_receipts r USING(character_id,quest_key)
            WHERE t.character_id=encode($1,'hex')::uuid AND t.quest_key=$2
              AND t.track_key=$3 AND t.value=$4 AND r.transition_key=$5
              AND r.committed_at < $6 AND r.values_after[array_position(r.track_keys,$3)]=$4
        )",
        )
        .bind(character.as_bytes().as_slice())
        .bind(&self.quest)
        .bind(&self.access)
        .bind(self.value)
        .bind(&self.grant)
        .bind(self.before_ms)
        .fetch_one(&mut **tx)
        .await?)
    }
}

impl DurabilityRoot {
    pub async fn admits_quest_greeting(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        rule: &'static Gate,
    ) -> Result<bool> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            let level:Option<i64>=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(character.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let admitted=level.is_some_and(|n| n>=i64::from(rule.minimum_level)) || (level.is_some() && rule.earned(&mut tx,character).await?);
            commit_semantic_read(tx,deadline).await?;
            Ok(admitted)
        })).await.map_err(Into::into)
    }
}
