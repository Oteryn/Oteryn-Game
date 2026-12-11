//! Narrow observation adapter. No Character appearance write accepts this House proof.
use super::*;
use crate::durability::character_progression::FencedCharacterRoot;

pub(super) async fn observe_house_root(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
    node: &NodeIncarnationProof,
    origin_channel: [u8; 16],
) -> Result<Result<FencedCharacterRoot, AppearanceWriteError>, DurabilityError> {
    let Some(house) = crate::durability::house_hireling::fence::observe_house_custody_fence(
        tx,
        node,
        &fence.item_fence(),
        origin_channel,
    )
    .await?
    else {
        return Ok(Err(CharacterProgressionError::AuthorityRejected.into()));
    };
    // Use the native access owner for both personal Houses and guildhalls.
    let access: bool = match sqlx::query_scalar(
        "SELECT COALESCE(count(*) = 1 AND bool_and(content_fenced IS FALSE AND role IN ('OWNER','SUBOWNER','GUEST')), false) \
         FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(house.world_id().as_bytes().as_slice())
    .bind(house.house_key())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await
    {
        Ok(access) => access,
        // This view specifically reports a changing or locked ACL. Other
        // statement failures retain their original issued-SQL outcome.
        Err(error) if matches!(error.as_database_error().and_then(|error| error.code()).as_deref(), Some("40001" | "55P03")) => {
            return Ok(Err(AppearanceWriteError::HouseAccessChanged));
        }
        Err(error) => return Err(error.into()),
    };
    if !access {
        return Ok(Err(CharacterProgressionError::AuthorityRejected.into()));
    }
    let row = sqlx::query(
        "SELECT character_revision::text,profile_revision,ruleset_revision,content_revision \
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let revision = numeric_u64(&row, "character_revision")?;
    if revision != fence.expected_character_revision.get() {
        return Ok(Err(AppearanceWriteError::ProjectionChanged {
            current_revision: Some(revision),
        }));
    }
    Ok(Ok(FencedCharacterRoot {
        revision,
        profile_revision: row.try_get("profile_revision")?,
        ruleset_revision: row.try_get("ruleset_revision")?,
        content_revision: row.try_get("content_revision")?,
    }))
}
