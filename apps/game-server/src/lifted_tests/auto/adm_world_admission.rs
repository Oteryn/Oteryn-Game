use crate::bestiary_postgres_harness::{
    Harness, SESSION, TestResult, WORLD, configured_admin, id, runtime,
};
use crate::foundation::WorldId;
use crate::node::{
    uuid_text,
    world_admission::{AdmissionError, AdmissionFence, set_world_admission},
};
use oteryn_admin_contracts::WorldState;

#[test]
fn world_admission_change_and_session_fence_follow_the_caller_transaction() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_world_admission", false)
                        .await
                        .map_err(|error| error.to_string())?;
                    let result = admission(&harness).await.map_err(|error| error.to_string());
                    harness.cleanup().await.map_err(|error| error.to_string())?;
                    result
                })
        })?
        .join()
        .map_err(|_| "World admission test thread failed")??;
    Ok(())
}

async fn admission(harness: &Harness) -> TestResult {
    let world = WorldId::decode(&id(WORLD))?;
    let world_text = uuid_text(world.as_bytes());
    let session_id = uuid_text(&id(SESSION));
    let revision = uuid_text(&id(52));

    let mut tx = harness.pool.begin().await?;
    assert!(matches!(
        AdmissionFence::lock(&mut tx)
            .await?
            .inspect(world, Some(&revision), true)
            .await,
        Err(AdmissionError::RevisionMismatch)
    ));
    tx.rollback().await?;

    for commit in [false, true] {
        let mut tx = harness.pool.begin().await?;
        let snapshot = AdmissionFence::lock(&mut tx)
            .await?
            .inspect(world, Some("0"), true)
            .await
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(snapshot.previous_state(), WorldState::Open);
        assert_eq!(snapshot.previous_revision(), None);
        assert_eq!(snapshot.sessions(), &[(session_id.clone(), "1".to_owned())]);
        set_world_admission(snapshot, WorldState::Maintenance, &revision)
            .await
            .map_err(|error| format!("{error:?}"))?;
        if commit {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }

        let admission: Option<(String, String)> = sqlx::query_as(
            "SELECT state,revision::text FROM admin_world_admission WHERE world_id = $1::text::uuid",
        )
        .bind(&world_text)
        .fetch_optional(&harness.pool)
        .await?;
        let revoked: bool = sqlx::query_scalar(
            "SELECT security_revoked FROM game_durability_reconnect_sessions
             WHERE game_session_id = $1::text::uuid",
        )
        .bind(&session_id)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            admission,
            commit.then(|| ("maintenance".to_owned(), revision.clone()))
        );
        assert_eq!(revoked, commit);
    }
    Ok(())
}
