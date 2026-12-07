use super::*;
use oteryn_game_server::domain::CharacterRevision;
use std::time::Duration;

#[test]
fn adm_g18_character_restore_fence_refuses_wrong_world_revision_and_session_generation()
-> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result = (|| -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(run(admin))
            })();
            let _ = send.send(result.map_err(|error| error.to_string()));
        })?;
    receive.recv_timeout(Duration::from_secs(120))??;
    Ok(())
}

async fn run(admin: String) -> TestResult {
    let database = Database::create(admin, "adm_g18_char_fence").await?;
    let directory = fence_parent().join(&database.name);
    let result = exercise(&database.url, &directory).await;
    let cleanup_directory = std::fs::remove_dir_all(&directory);
    let cleanup_database = database.cleanup().await;
    result?;
    cleanup_directory?;
    cleanup_database
}

async fn exercise(url: &str, directory: &std::path::Path) -> TestResult {
    std::fs::create_dir(directory)?;
    let pool = sqlx::PgPool::connect(url).await?;
    let root = DurabilityRoot::connect_test_runtime(url)?;
    assert!(root.maintain_ready_once().await?);
    let recovery = CharacterRecoveryStore::open(directory, "character-primary", "game-ops")
        .map_err(|error| format!("{error:?}"))?;
    let fresh = recovery
        .authorize_fresh_store(id(11), 100)
        .map_err(|error| format!("{error:?}"))?;
    root.admit_fresh_character_recovery(&fresh)
        .await
        .map_err(|error| format!("{error:?}"))?;
    drop(fresh);
    let seal = recovery
        .seal_current()
        .map_err(|error| format!("{error:?}"))?;
    let authority = root
        .open_character_authority(&seal)
        .await
        .map_err(|error| format!("{error:?}"))?;
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    assign_world(&pool, &root, &node, 90, 95).await?;
    configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"]).await?;
    allow(&root, &node, 31).await?;
    let created = root
        .bootstrap_character(&authority, &node, &intent(21, 31, 1)?)
        .await
        .map_err(|error| format!("{error:?}"))?;

    let world = created.world_id;
    let character = created.character_id;
    let revision = created.revision;
    let valid = root
        .preview_character_restore_fence(&authority, world, character, revision)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(valid.recovery_generation, 1);
    assert_eq!(valid.account, created.account_id);

    let other_world = WorldId::from_bytes(id(91)).map_err(|error| format!("{error:?}"))?;
    assert!(matches!(
        root.preview_character_restore_fence(&authority, other_world, character, revision)
            .await,
        Err(CharacterAuthorityError::Rejected)
    ));
    let later = CharacterRevision::new(revision.get() + 1).map_err(|error| format!("{error:?}"))?;
    assert!(matches!(
        root.preview_character_restore_fence(&authority, world, character, later)
            .await,
        Err(CharacterAuthorityError::Conflict)
    ));

    let mut stale = valid.clone();
    stale.session_generation = Some(valid.session_generation.unwrap_or_default() + 1);
    let mut tx = pool.begin().await?;
    assert!(matches!(
        root.lock_character_restore_fence(&authority, &mut tx, &stale)
            .await,
        Err(CharacterAuthorityError::Conflict)
    ));
    tx.rollback().await?;
    let mut tx = pool.begin().await?;
    root.lock_character_restore_fence(&authority, &mut tx, &valid)
        .await
        .map_err(|error| format!("{error:?}"))?;
    tx.rollback().await?;
    pool.close().await;
    Ok(())
}
