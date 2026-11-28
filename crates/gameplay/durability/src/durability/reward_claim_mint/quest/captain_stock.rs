//! Reserve the channel chest and mint only entries the collector can carry.
use super::*;
use oteryn_gameplay_quests::quest::reward_callbacks::ItemReward;

#[allow(clippy::too_many_arguments)]
pub(crate) async fn collect(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    key: &str,
    reward: &ItemReward,
    admission: QuestRewardAdmission<'_>,
    epoch: u64,
    now: i64,
) -> std::result::Result<bool, DurabilityError> {
    let world = fence.runtime_scope.world_id();
    let channel = fence
        .runtime_scope
        .channel_id()
        .ok_or(DurabilityError::InvalidStoredState)?;
    let stock: Option<(bool, bool)> = sqlx::query_as(
        "INSERT INTO game_captain_iglue_chest_stock AS s
         (world_id,channel_id,reset_epoch,collected_at,letter_available,salmon_available)
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,true,true)
         ON CONFLICT(world_id,channel_id) DO UPDATE SET
           reset_epoch=excluded.reset_epoch, collected_at=excluded.collected_at,
           letter_available=(s.reset_epoch < excluded.reset_epoch OR s.letter_available),
           salmon_available=(s.reset_epoch < excluded.reset_epoch OR s.salmon_available)
         WHERE s.reset_epoch <= excluded.reset_epoch
         RETURNING letter_available,salmon_available",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .bind(epoch.to_string())
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((letter, salmon)) = stock else {
        return Ok(false);
    };
    let [fish] = reward.additional.as_slice() else {
        return Err(DurabilityError::InvalidStoredState);
    };
    // A full backpack can still admit one entry. A refused MINT has not
    // inserted a reservation. A successful one consumes exactly its stock.
    for take_letter in [true, false] {
        if (take_letter && !letter) || (!take_letter && !salmon) {
            continue;
        }
        let mut selected = reward.clone();
        if !take_letter {
            selected.item.clone_from(&fish.item);
            selected.count = fish.count;
            selected.text = None;
        }
        selected.additional.clear();
        if mint(
            tx,
            tuple,
            node,
            fence,
            command,
            key,
            QuestMintClaim::SourceUse,
            &selected,
            admission,
            None,
        )
        .await?
        .is_some()
        {
            sqlx::query(
                "UPDATE game_captain_iglue_chest_stock SET letter_available=$3,salmon_available=$4
                WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid",
            )
            .bind(world.as_bytes().as_slice())
            .bind(channel.as_bytes().as_slice())
            .bind(letter && !take_letter)
            .bind(salmon && take_letter)
            .execute(&mut **tx)
            .await?;
            return Ok(true);
        }
    }
    Ok(false)
}
