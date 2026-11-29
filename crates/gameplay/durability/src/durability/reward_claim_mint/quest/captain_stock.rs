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
) -> std::result::Result<bool, DurabilityError> {
    let world = fence.runtime_scope.world_id();
    let channel = fence
        .runtime_scope
        .channel_id()
        .ok_or(DurabilityError::InvalidStoredState)?;
    let stock: Option<(bool, bool)> = sqlx::query_as(
        "SELECT collected_at=0 OR letter_available, collected_at=0 OR salmon_available
         FROM game_captain_iglue_chest_stock
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let (letter, salmon) = stock.unwrap_or((true, true));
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
            return Ok(true);
        }
    }
    Ok(false)
}
