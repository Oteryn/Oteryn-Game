use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::{DurabilityError, character_title, tibiadrome};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::reward_callbacks::ProgressRequirements;

pub(super) async fn hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    requirements: &ProgressRequirements,
    native: &NativeGameplayState,
) -> Result<bool, DurabilityError> {
    if let Some(minimum) = requirements.minimum_drome_points {
        let mut record = tibiadrome::load(tx, fence).await?;
        let rotation = tibiadrome::now(tx, None).await? / tibiadrome::ROTATION_SECONDS;
        // Compute the current balance with the Drome owner's rollover rules.
        // The predicate itself does not modify the Drome record.
        tibiadrome::settle_rotation(tx, fence.character_id, &mut record.progress, rotation).await?;
        if record.progress.points < minimum {
            return Ok(false);
        }
    }
    if !requirements.titles.is_empty()
        && !character_title::holds_required_titles(
            tx,
            fence.character_id,
            &requirements.titles,
            native.cosmetics(),
        )
        .await?
    {
        return Ok(false);
    }
    if !requirements.achievements.is_empty() {
        let all_earned: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (SELECT 1 FROM unnest($2::text[]) AS required(key) \
             WHERE NOT EXISTS (SELECT 1 FROM game_account_achievements a \
                 JOIN game_character_roots r USING (account_id) \
                 WHERE r.character_id=encode($1,'hex')::uuid AND a.achievement_key=required.key))",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&requirements.achievements)
        .fetch_one(&mut **tx)
        .await?;
        return Ok(all_earned);
    }
    Ok(true)
}
