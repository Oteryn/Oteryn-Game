//! A deposit in either October window qualifies the character for that year.
//! The caller has locked the character and appended this action in the same transaction.
use super::*;

pub(super) async fn credit(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
) -> Result<(), DurabilityError> {
    let years: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
           SELECT DISTINCT cycle / 10 FROM game_world_production_actions
           WHERE world_id=encode($1,'hex')::uuid AND event_key=$2
             AND character_id=encode($3,'hex')::uuid AND action='deposit'
           LIMIT $4
         ) years",
    )
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(EVENT)
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(i64::from(VINTAGE.participation_years))
    .fetch_one(&mut **tx)
    .await?;
    if years == i64::from(VINTAGE.participation_years) {
        let occurrence = Sha256::new()
            .chain_update(EVENT)
            .chain_update(command.game_session_id().as_bytes())
            .chain_update(command.command_id().get().to_be_bytes())
            .finalize();
        crate::durability::account_achievement::grant_missing(
            tx,
            fence.character_id,
            &[VINTAGE.participation_achievement.as_str()],
            "oteryn:quest-world-reward",
            &occurrence,
        )
        .await?;
    }
    Ok(())
}
