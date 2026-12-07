use crate::durability::admin_value::{
    CharacterAdminRecovery, CharacterTarget, Error, GrantRequest, Refusal,
};
use crate::item_transfer_postgres_cases as fixture;
use fixture::{
    CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use serde_json::json;
use sqlx::types::Uuid;

const ENVIRONMENT: &str = "test";
const PRINCIPAL: &str = "gm-elena";
const ISSUER: &str = "platform-admin";
const CASE: &str = "CASE-214";

#[test]
fn adm_g10_owner_stages_gm_grant_and_event_in_same_transaction() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let harness = Harness::create(admin, "adm_g10_grant").await?;
                    let result = grant_case(&harness).await;
                    harness.cleanup().await?;
                    result
                })
            })()
            .map_err(debug)
        })?
        .join()
        .map_err(|_| "ADM-G10 grant worker failed")??;
    Ok(())
}

async fn grant_case(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = CharacterAdminRecovery::capture(&h.root, &authority).map_err(debug)?;
    let target = fixture_target(h).await?;
    let roster = prepare_enrollment(h, target).await?;
    let expires_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint + 3600")
            .fetch_one(&h.pool)
            .await?;
    let request = GrantRequest {
        environment: ENVIRONMENT,
        principal: PRINCIPAL,
        expected_roster_revision: &roster,
        expires_at,
        maximum_lifetime_seconds: 7200,
    };
    let operation = Uuid::from_bytes(id(91));
    let mut tx = h.pool.begin().await?;
    let mut character = recovery.lock(&mut tx, target).await.map_err(debug)?;
    assert!(character.is_online());
    assert!(matches!(
        character.read_stats().await,
        Err(Error::Refused(Refusal::PreconditionFailed))
    ));
    let preview = character.preview_grant(&request).await.map_err(debug)?;
    assert_eq!(
        preview.session.as_ref().map(|session| session.0),
        Some(Uuid::from_bytes(id(SESSION)))
    );
    character
        .stage_grant(&request, Some(&preview), ISSUER, operation, CASE)
        .await
        .map_err(debug)?;
    tx.rollback().await?;
    assert_eq!(footprint(h, operation).await?, (0, 0));

    // A different enrollment revision invalidates a retained preview.
    sqlx::query("UPDATE game_adm_g10_staff_enrollment SET revision=revision+1 WHERE environment=$1 AND principal=$2")
        .bind(ENVIRONMENT).bind(PRINCIPAL).execute(&h.pool).await?;
    let mut tx = h.pool.begin().await?;
    let mut character = recovery.lock(&mut tx, target).await.map_err(debug)?;
    assert!(matches!(
        character
            .stage_grant(&request, Some(&preview), ISSUER, operation, CASE)
            .await,
        Err(Error::Refused(Refusal::PreviewStale))
    ));
    let refreshed = character.preview_grant(&request).await.map_err(debug)?;
    let pending = character
        .stage_grant(&request, Some(&refreshed), ISSUER, operation, CASE)
        .await
        .map_err(debug)?;
    tx.commit().await?;
    assert_eq!(footprint(h, operation).await?, (1, 1));
    assert_eq!(pending.revision, refreshed.grant_revision);
    let source: String = sqlx::query_scalar(
        "SELECT source FROM game_adm_g10_admin_outbox WHERE event_id=$1 AND reason_ref=$2",
    )
    .bind(pending.event_id)
    .bind(CASE)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(source, "ADMIN");

    let mut tx = h.pool.begin().await?;
    let mut character = recovery.lock(&mut tx, target).await.map_err(debug)?;
    assert!(matches!(
        character
            .stage_grant(&request, None, ISSUER, Uuid::from_bytes(id(92)), CASE)
            .await,
        Err(Error::Refused(Refusal::PreconditionFailed))
    ));
    tx.rollback().await?;
    assert_eq!(footprint(h, operation).await?, (1, 1));
    Ok(())
}

async fn fixture_target(h: &Harness) -> TestResult<CharacterTarget> {
    let character = Uuid::from_bytes(id(CHARACTER));
    let account =
        sqlx::query_scalar("SELECT account_id FROM game_character_roots WHERE character_id=$1")
            .bind(character)
            .fetch_one(&h.pool)
            .await?;
    Ok(CharacterTarget {
        account,
        character,
        world: Uuid::from_bytes(id(WORLD)),
    })
}

async fn prepare_enrollment(h: &Harness, target: CharacterTarget) -> TestResult<String> {
    let roster = "ab".repeat(32);
    let previous = "0".repeat(64);
    let canonical = serde_json::to_vec(&json!({
        "environment": ENVIRONMENT,
        "control_seq": "1",
        "previous_link_sha256": previous,
        "roster_sha256": roster,
    }))?;
    let activation: String = sqlx::query_scalar("SELECT encode(sha256($1::bytea), 'hex')")
        .bind(&canonical)
        .fetch_one(&h.pool)
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_staff_rosters VALUES($1,$2,$3,'roster-owner',$4,'ADMIN')")
        .bind(ENVIRONMENT)
        .bind(&activation)
        .bind(&roster)
        .bind("SHA256:QzbfBGU+TNH+1J5csYrDR+rwyzzuy56TZRA31s2a3NI")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_staff_control_links
            (environment,control_seq,kind,link_sha256,previous_link_sha256,activation_sha256,
             roster_sha256,principal,key_fingerprint,canonical,signature)
         VALUES($1,1,'ACTIVATION',$2,$3,$2,$4,'roster-owner',$5,$6,sha256($6))",
    )
    .bind(ENVIRONMENT)
    .bind(&activation)
    .bind(previous)
    .bind(&roster)
    .bind("SHA256:QzbfBGU+TNH+1J5csYrDR+rwyzzuy56TZRA31s2a3NI")
    .bind(&canonical)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_staff_control_heads VALUES($1,1,$2,$2,NULL)")
        .bind(ENVIRONMENT)
        .bind(&activation)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_adm_g10_staff_enrollment
            (environment, principal, key_fingerprint, account_id, character_id, world_id, revision, enabled)
         VALUES($1,$2,$3,$4,$5,$6,1,true)",
    )
    .bind(ENVIRONMENT).bind(PRINCIPAL)
    .bind("SHA256:Gi6zL+g1xbuqsO64GNwtzNgkMvqFVAtnlpBYW7LojjQ")
    .bind(target.account).bind(target.character).bind(target.world)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(roster)
}

async fn footprint(h: &Harness, operation: Uuid) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_adm_g10_pending_gm_grants WHERE operation_id=$1),
                (SELECT count(*) FROM game_adm_g10_admin_outbox WHERE operation_id=$1)",
    )
    .bind(operation)
    .fetch_one(&h.pool)
    .await?)
}
