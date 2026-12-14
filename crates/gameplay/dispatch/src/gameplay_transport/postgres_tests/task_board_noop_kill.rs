use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use std::sync::Arc;

#[test]
fn task_board_noop_kill_preserves_deferred_wheel() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "noop_kill_wheel", true, false)
                    .await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let mut owner = deps.owner(&h, &authority);
                let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
                    .map_err(debug)?;
                owner.wheel_ruleset = Some(Arc::new(
                    crate::durability::character_wheel::WheelRuleset::from_catalogue(
                        data.revision(),
                        data.wheel(),
                    )
                    .map_err(debug)?,
                ));
                let session = deps.admitted.game_session_id;
                // Keep only Wheel storage unavailable so the kill can still commit.
                sqlx::query(
                    "ALTER TABLE game_character_wheel_state RENAME TO unavailable_wheel_state",
                )
                .execute(&h.pool)
                .await?;
                owner.admit_quest_session(&deps.admitted).await;
                let wheel_loaded = || -> Result<Option<bool>, String> {
                    Ok(owner
                        .states
                        .wheel_sessions
                        .lock()
                        .map_err(|e| e.to_string())?
                        .get(&session)
                        .map(Option::is_some))
                };
                assert_eq!(wheel_loaded()?, Some(false));
                let deadline = std::time::Instant::now();
                let mark = oteryn_protocol_oteryn::quest_log::QuestMapMark {
                    x: 30,
                    y: 40,
                    floor: 7,
                    text: "quest destination".into(),
                };
                let initial_version = {
                    let mut sessions = owner.states.quest_sessions.lock().map_err(debug)?;
                    let entry = sessions.get_mut(&session).ok_or("quest session")?;
                    assert!(entry.retry_at.is_some());
                    // Make the scheduled retry due without sleeping for the backoff.
                    entry.retry_at = Some(deadline);
                    entry.map_marks = vec![mark.clone()];
                    entry.version
                };
                maintain_ready(&h.root).await?;
                let fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|()| "quest fence read")?
                    .ok_or("current fence")?;
                let mut occurrence = [1; 16];
                occurrence[6] = 0x70;
                occurrence[8] = 0x80;
                assert!(
                    owner
                        .credit_task_board_kill(fence, "oteryn:creature.rat", occurrence)
                        .await
                );
                let (retry_at, marks, version) = {
                    let sessions = owner.states.quest_sessions.lock().map_err(debug)?;
                    let entry = sessions.get(&session).ok_or("quest session")?;
                    (entry.retry_at, entry.map_marks.clone(), entry.version)
                };
                sqlx::query(
                    "ALTER TABLE unavailable_wheel_state RENAME TO game_character_wheel_state",
                )
                .execute(&h.pool)
                .await?;
                owner.refresh_due_quest_sessions().await;
                let loaded = wheel_loaded()?;
                drop(owner);
                drop(seal);
                h.cleanup().await?;
                assert_eq!(
                    loaded,
                    Some(true),
                    "owner cadence must load Wheel after recovery"
                );
                assert_eq!(retry_at, Some(deadline));
                assert_eq!(marks, [mark]);
                assert_eq!(version, initial_version + 1);
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "wheel admission test thread panicked")??;
    Ok(())
}
