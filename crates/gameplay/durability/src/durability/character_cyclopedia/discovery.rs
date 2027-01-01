//! Character-owned discovery facts for NPC reports.
use super::*;
use crate::domain::CharacterId;
use std::collections::BTreeMap;

macro_rules! progress_sql {
    () => {
        "SELECT catalogue_digest,progress::text FROM game_character_cyclopedia WHERE character_id=encode($1,'hex')::uuid"
    };
}

pub(in crate::durability) async fn completed_areas(
    tx: &mut Type2Transaction<'_>,
    character: CharacterId,
    membership: &[(u32, u32)],
) -> Result<BTreeSet<u32>, DurabilityError> {
    areas_from(
        tx,
        character,
        membership,
        concat!(progress_sql!(), " FOR SHARE"),
    )
    .await
}

async fn areas_from(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    membership: &[(u32, u32)],
    statement: &'static str,
) -> Result<BTreeSet<u32>, DurabilityError> {
    let row = sqlx::query(statement)
        .bind(character.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(row) = row else {
        return Ok(BTreeSet::new());
    };
    let text: String = row.try_get("progress")?;
    if text.len() > 262144
        || !BasicArea::reads_content_digest(&row.try_get::<Vec<u8>, _>("catalogue_digest")?)
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let progress = storage::CanonicalProgress::decode(&text)?;
    let mut completed = BTreeMap::new();
    for (area, subarea) in membership {
        let discovered = progress.subareas.get(subarea).is_some_and(|p| p.discovered);
        *completed.entry(*area).or_insert(true) &= discovered;
    }
    Ok(completed
        .into_iter()
        .filter_map(|(area, done)| done.then_some(area))
        .collect())
}

impl DurabilityRoot {
    /// Advisory snapshot for dialogue selection. The report reloads it under
    /// the same Character root lock as the quest and account grant transaction.
    pub async fn read_npc_cyclopedia_areas(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        membership: &[(u32, u32)],
    ) -> Result<BTreeSet<u32>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let membership = membership.to_vec();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if let Err(error) = observe_gameplay_fence(tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
                let areas =
                    areas_from(tx, fence.character_id, &membership, progress_sql!()).await?;
                Ok(Ok(areas))
            })
        })
        .await?
    }
}
