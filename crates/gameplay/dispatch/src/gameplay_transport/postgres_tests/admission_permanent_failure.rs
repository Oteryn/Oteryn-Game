//! A login whose stored World names another bundle is refused at once and named for the operator;
//! a busy holder on the same step still waits inside the admission window.
use super::cyclopedia_fixtures::support;
use super::fixture::{Harness, debug, id};
use super::fresh_fixture::fresh;
use super::house_transfer_fixtures::{RecoverySource, hold_holder};
use super::{Dependencies, TestResult, maintain_ready, reset};
use crate::durability::ROOT_RECOVERY_WINDOW;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::gameplay_transport::{AdmissionRetryBudget, FreshAdmissionAttempt};
use std::time::{Duration, Instant};

const EVENT: &str = "event=admission_permanent_failure";

#[test]
fn moved_world_bundle_refuses_a_login_at_once_and_a_busy_holder_is_retried_postgres() -> TestResult
{
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || -> Result<(), String> {
            reset();
            let runtime =
                crate::bestiary_postgres_harness::runtime().map_err(|error| error.to_string())?;
            let h = runtime
                .block_on(Harness::create_with_admission_seed(
                    admin,
                    "admission_permanent_failure",
                    true,
                    false,
                ))
                .map_err(|error| error.to_string())?;
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = runtime
                    .block_on(exercise(&h))
                    .map_err(|error| error.to_string());
            });
            runtime
                .block_on(h.cleanup())
                .map_err(|error| error.to_string())?;
            result?;
            let named: Vec<_> = lines.iter().filter(|line| line.contains(EVENT)).collect();
            let count = |step: &str, reason: &str| {
                named
                    .iter()
                    .filter(|line| {
                        line.contains(&format!("step={step}"))
                            && line.contains(&format!("reason={reason}"))
                    })
                    .count()
            };
            // The step itself and the whole login; the epoch step; the respawn loop only once.
            assert_eq!(
                (
                    count("cyclopedia_respawn", "cyclopedia_area_mismatch"),
                    count("cyclopedia_respawn", "world_epoch_mismatch"),
                    count("world_respawns", "world_epoch_mismatch"),
                ),
                (2, 1, 1),
                "{named:?}"
            );
            assert_eq!(named.len(), 4, "a retried failure is not named: {named:?}");
            eprintln!("PG_EXECUTED admission_permanent_failure");
            Ok(())
        })?
        .join()
        .map_err(|_| "admission permanent failure thread panicked")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    // Compiling the content outlasts the ten-second grant and the guard observations.
    let mut deps = Dependencies::new()?;
    let (controller, activation_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let world = support::world(&deps, generation)?;
    let cells = world
        .movement_cells(activation_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    deps.combat_room = activation_pin.qualified_room().bundle_view(
        cells.clone(),
        activation_pin.frame_binding().digest(),
        world.map_revision_digest(),
        crate::content::NativeEntryStart {
            x: 1,
            y: 0,
            floor: 7,
        },
    );
    let bundle = world.base().digest();
    seed_active_epoch(h, bundle).await?;

    let source = RecoverySource::start(h).await?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    let mut readiness = fresh::Source::new(now)?;
    readiness
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.active_generation = Some(generation);
    owner.evidence = &source.evidence;
    assert!(
        owner.cyclopedia_available(),
        "authored area must be admitted"
    );

    let session = GameSessionId::decode(&id(91)).map_err(debug)?;
    let budget = || AdmissionRetryBudget::for_root(&session, &h.root);
    maintain_ready(&h.root).await?;

    // 1. A busy holder can pass: the step waits for it and prepares the World.
    let busy = hold_holder(&h.root, Duration::from_millis(1_500))?;
    let prepared = owner.admit_cyclopedia_respawn(&budget()).await;
    busy.await??;
    assert_eq!(prepared, Ok(()), "a busy holder is retried, not refused");
    let areas: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_world_cyclopedia WHERE bundle_digest=$1")
            .bind(bundle.as_slice())
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(areas, 1);

    // 2. The stored areas belong to another file, as after a map release.
    replace_digest(
        h,
        "UPDATE game_world_cyclopedia SET bundle_digest=$1",
        [8; 32],
    )
    .await?;
    let started = Instant::now();
    assert_eq!(
        owner.admit_cyclopedia_respawn(&budget()).await,
        Err(AdmissionRefusal::Unavailable)
    );
    assert!(
        started.elapsed() < ROOT_RECOVERY_WINDOW / 2,
        "a permanent mismatch must not use the retry window: {:?}",
        started.elapsed()
    );
    maintain_ready(&h.root).await?;
    let token = RecoverySource::fresh_token(91)?;
    let refused = Box::pin(owner.admit(FreshAdmissionAttempt {
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: token.as_bytes(),
        game_session_id: session,
        transport: AuthenticatedTransportRefV1::decode(&[91; 16]).map_err(debug)?,
        supported_capabilities: &[],
    }))
    .await;
    assert_eq!(
        refused.err(),
        Some(AdmissionRefusal::Unavailable),
        "the client sees the refusal it saw before"
    );
    let sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(sessions, 0, "a refused login commits no session");

    // 3. The World epoch itself names another file.
    replace_digest(
        h,
        "UPDATE game_world_reset_epochs SET target_digest=$1",
        [8; 32],
    )
    .await?;
    maintain_ready(&h.root).await?;
    let started = Instant::now();
    assert_eq!(
        owner.admit_cyclopedia_respawn(&budget()).await,
        Err(AdmissionRefusal::Unavailable)
    );
    assert!(started.elapsed() < ROOT_RECOVERY_WINDOW / 2);

    // 4. The respawn loop keeps waiting for the repair, but names the reason once.
    maintain_ready(&h.root).await?;
    let shutdown = oteryn_foundation::CancellationToken::new();
    let stop = async {
        // The fixture has no node maintenance loop, so replace a retired holder here.
        for _ in 0..35 {
            let _ = maintain_ready(&h.root).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        shutdown.cancel();
    };
    let (exit, ()) = tokio::join!(Box::pin(owner.run_world_respawns(&shutdown)), stop);
    assert_eq!(
        exit.1,
        crate::monster_owner_cycle::respawn_job::RespawnExit::Shutdown
    );
    Ok(())
}

/// The active epoch 0 of the fixture World. Fixture seed only, never a product writer.
async fn seed_active_epoch(h: &Harness, bundle: [u8; 32]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'fixture-cyclopedia',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
        .bind(id(42).as_slice()).bind(bundle.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(id(42).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Moves one stored pin past its immutability trigger, as an unsupported hand edit would.
async fn replace_digest(h: &Harness, statement: &'static str, digest: [u8; 32]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(statement)
        .bind(digest.as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
