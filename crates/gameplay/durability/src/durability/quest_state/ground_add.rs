//! The Ground move transaction owns both item retirement and journal progress.
use super::*;
use oteryn_gameplay_quests::quest::{QuestTransition, world_callbacks::ground_add::GroundAdd};

/// The answer is `None` when this Character cannot take the progress now, else whether the
/// notice of the rule is due.
pub(in crate::durability) async fn apply(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    catalogue: &QuestStateCatalogue,
    rule: &GroundAdd,
    transaction: [u8; 16],
) -> StoredResult<Option<bool>> {
    let Ok(root) = crate::durability::character_progression::assert_item_only_fence(
        tx,
        &fence.item_fence(),
        node,
    )
    .await?
    else {
        return Ok(None);
    };
    if root.content_revision != catalogue.content_revision() {
        return Ok(None);
    }
    let character = fence.character_id;
    let id = character.as_bytes().as_slice();
    let Some(hash) = catalogue.definition_hash(&rule.quest) else {
        return Ok(None);
    };
    let state = sqlx::query(
        "SELECT definition_hash, pinned_content_revision FROM game_character_quest_states
          WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 FOR UPDATE",
    )
    .bind(id)
    .bind(&rule.quest)
    .fetch_optional(&mut **tx)
    .await?;
    let pin = if let Some(state) = &state {
        let stored_hash: Vec<u8> = state.try_get("definition_hash")?;
        if stored_hash != hash {
            return Ok(None);
        }
        state.try_get("pinned_content_revision")?
    } else {
        if !capacity::new_state_fits(tx, character).await? {
            return Ok(None);
        }
        catalogue.content_revision().to_owned()
    };

    let keys: Vec<_> = rule.tracks().into_iter().collect();
    let rows = sqlx::query(
        "SELECT track_key, quest_key, value FROM game_character_quest_tracks
          WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[])
          ORDER BY track_key FOR UPDATE",
    )
    .bind(id)
    .bind(&keys)
    .fetch_all(&mut **tx)
    .await?;
    let mut stored = BTreeMap::new();
    for row in rows {
        if row.try_get::<String, _>("quest_key")? != rule.quest {
            return Err(DurabilityError::InvalidStoredState);
        }
        stored.insert(
            row.try_get::<String, _>("track_key")?,
            row.try_get("value")?,
        );
    }

    let mut current = BTreeMap::new();
    for key in &keys {
        let track = catalogue
            .track(key)
            .ok_or(DurabilityError::InvalidStoredState)?;
        current.insert(*key, stored.get(*key).copied().unwrap_or(track.initial));
    }
    let mut values = current.clone();
    let notice = rule.apply(&mut values);
    let mut changes = Vec::new();
    for ((key, before), after) in current.into_iter().zip(values.into_values()) {
        let track = catalogue
            .track(key)
            .ok_or(DurabilityError::InvalidStoredState)?;
        if track.quest != rule.quest || !(track.min..=track.max).contains(&after) {
            return Err(DurabilityError::InvalidStoredState);
        }
        if before != after {
            changes.push(QuestTrackChange {
                track: key.to_owned(),
                before,
                after,
            });
        }
    }
    if changes.is_empty() {
        return Ok(Some(notice));
    }
    let changed_keys: Vec<_> = changes.iter().map(|change| change.track.as_str()).collect();
    let present = changes
        .iter()
        .filter(|change| stored.contains_key(&change.track))
        .count();
    if !capacity::tracks_fit(tx, character, &changed_keys, present).await? {
        return Ok(None);
    }
    let request = QuestTransitionRequest {
        transition_key: rule.key.clone(),
        cause: QuestCause::GroundAdd(transaction),
    };
    let transition = QuestTransition {
        key: rule.key.clone(),
        quest: rule.quest.clone(),
        effects: Vec::new(),
        completes: false,
        experience: None,
        world_change: None,
    };
    persist::persist(
        tx,
        persist::QuestWrite {
            character,
            root_revision: root.revision,
            request: &request,
            transition: &transition,
            pin: &pin,
            hash: &hash,
            changes: &changes,
            binding: &request_binding(character, &request),
            state_exists: state.is_some(),
        },
    )
    .await?;
    Ok(Some(notice))
}
