//! Generic sixteen-track receipt capacity, through the fenced quest writer.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestRefusal, QuestStateCatalogue, QuestTrack,
    QuestTransition,
};
use std::sync::Arc;

#[test]
fn engnpc_sixteen_tracks_commit_refuse_and_replay_atomically() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let started = std::time::Instant::now();
                    let h = fixture::Harness::create(admin, "engnpc_atomic_tracks", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result?;
                    assert!(started.elapsed().as_secs_f64() > 0.01);
                    eprintln!(
                        "ENGNPC_PG_EXECUTED sixteen_tracks duration={:?}",
                        started.elapsed()
                    );
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ENGNPC PG thread failed")?
        .map_err(Into::into)
}

pub(crate) async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let quest = "oteryn:quest.engnpc_atomic_tracks";
    let tracks: Vec<_> = (0..16)
        .map(|i| QuestTrack {
            key: format!("oteryn:quest-progress/engnpc-atomic/{i:02}"),
            quest: quest.into(),
            initial: 0,
            min: 0,
            max: 1,
        })
        .collect();
    let good = QuestTransition {
        key: "oteryn:quest-transition/engnpc-atomic/complete".into(),
        quest: quest.into(),
        effects: tracks
            .iter()
            .map(|t| QuestEffect {
                track: t.key.clone(),
                from: QuestComparison::Eq(0),
                effect: QuestEffectKind::Set(1),
            })
            .collect(),
        completes: true,
        experience: None,
        world_change: None,
    };
    let mut bad = good.clone();
    bad.key = "oteryn:quest-transition/engnpc-atomic/mismatch".into();
    bad.effects.last_mut().ok_or("last effect")?.from = QuestComparison::Eq(1);
    let catalogue = Arc::new(
        QuestStateCatalogue::new("content-1", tracks, vec![good.clone(), bad.clone()])
            .map_err(fixture::debug)?,
    );
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let session = GameSessionId::decode(&fixture::id(fixture::SESSION)).map_err(fixture::debug)?;
    let request = |key: &str, ordinal| -> fixture::TestResult<QuestTransitionRequest> {
        Ok(QuestTransitionRequest {
            transition_key: key.into(),
            cause: QuestCause::Command(CommandRef::new(
                session,
                CommandId::new(ordinal).map_err(fixture::debug)?,
            )),
        })
    };
    let fence = fixture::fence(1)?;
    let before = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(fixture::debug)?;
    let refused = h
        .root
        .commit_character_quest_transition(
            &authority,
            &h.node,
            fence,
            request(&bad.key, 9000)?,
            catalogue.clone(),
        )
        .await
        .map_err(fixture::debug)?;
    assert_eq!(
        refused,
        QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch)
    );
    assert_eq!(
        before,
        h.root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(fixture::debug)?
    );
    let command = request(&good.key, 9001)?;
    let committed = h
        .root
        .commit_character_quest_transition(
            &authority,
            &h.node,
            fence,
            command.clone(),
            catalogue.clone(),
        )
        .await
        .map_err(fixture::debug)?;
    let QuestTransitionOutcome::Committed(receipt) = committed else {
        return Err(format!("sixteen-track commit: {committed:?}").into());
    };
    let expected_keys: Vec<_> = (0..16)
        .map(|index| format!("oteryn:quest-progress/engnpc-atomic/{index:02}"))
        .collect();
    let expected_tracks: Vec<_> = expected_keys
        .iter()
        .cloned()
        .map(|key| (key, 1_i64))
        .collect();
    if receipt.changes.len() != expected_keys.len()
        || !receipt
            .changes
            .iter()
            .zip(&expected_keys)
            .all(|(change, key)| change.track == *key && (change.before, change.after) == (0, 1))
    {
        return Err(format!(
            "sixteen-track receipt has wrong effects: {:?}",
            receipt.changes
        )
        .into());
    }
    let persisted: Vec<(Vec<String>, Vec<i64>, Vec<i64>, i64, bool)> = sqlx::query_as(
        "SELECT track_keys, values_before, values_after,
                (committed_character_revision-original_character_revision)::bigint,
                cause_kind = 'command' AND cause_id = encode($2, 'hex')::uuid
                    AND cause_ordinal = 9001 AND completes
         FROM game_character_quest_receipts WHERE quest_key=$1",
    )
    .bind(quest)
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    if persisted != [(expected_keys, vec![0; 16], vec![1; 16], 1, true)] {
        return Err(format!("sixteen-track persisted receipt differs: {persisted:?}").into());
    }
    let stored: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key, value FROM game_character_quest_tracks WHERE quest_key=$1 ORDER BY track_key",
    )
    .bind(quest)
    .fetch_all(&h.pool)
    .await?;
    if stored != expected_tracks {
        return Err(format!("sixteen-track persisted state differs: {stored:?}").into());
    }
    let replay = h
        .root
        .commit_character_quest_transition(&authority, &h.node, fence, command, catalogue)
        .await
        .map_err(fixture::debug)?;
    assert_eq!(replay, QuestTransitionOutcome::AlreadyCommitted(receipt));
    Ok(())
}
