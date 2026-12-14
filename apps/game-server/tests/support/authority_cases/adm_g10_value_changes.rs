use crate::durability::admin_value::{
    CharacterAdminRecovery, CharacterTarget, Error, GrantRequest, Refusal,
};
use crate::item_transfer_postgres_cases as fixture;
use fixture::{
    CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, authorize_effect, register_effect_attempt,
};
use serde_json::{Value, json};
use sqlx::types::Uuid;

const ENVIRONMENT: &str = "test";
const PRINCIPAL: &str = "gm-elena";
const ISSUER: &str = "platform/test";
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
    let authorization =
        installed_authorization(h, target, operation, "player.gm.grant", "game.staff.admin")
            .await?;
    let mut tx = h.pool.begin().await?;
    authorize_effect(&mut tx, &authorization, &[authorization["target"].clone()])
        .await
        .map_err(debug)?;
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
    authorize_effect(&mut tx, &authorization, &[authorization["target"].clone()])
        .await
        .map_err(debug)?;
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

    let (activation, roster): (String, String) = sqlx::query_as(
        "SELECT h.activation_sha256,l.roster_sha256 FROM game_staff_control_heads h
         JOIN game_staff_control_links l USING(environment,control_seq)
         WHERE h.environment=$1",
    )
    .bind(ENVIRONMENT)
    .fetch_one(&h.pool)
    .await?;
    assert!(!native_allowed(h, target.character, &activation, &roster).await?);
    let (activation, roster) = advance_roster(h, &activation, &refreshed.key_fingerprint).await?;
    assert!(native_allowed(h, target.character, &activation, &roster).await?);
    assert!(!native_allowed(h, Uuid::from_bytes(id(94)), &activation, &roster).await?);
    sqlx::query("UPDATE game_adm_g10_staff_enrollment SET enabled=false,revision=revision+1 WHERE environment=$1 AND principal=$2")
         .bind(ENVIRONMENT).bind(PRINCIPAL).execute(&h.pool).await?;
    assert!(!native_allowed(h, target.character, &activation, &roster).await?);
    Ok(())
}

pub(super) async fn fixture_target(h: &Harness) -> TestResult<CharacterTarget> {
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

pub(super) async fn prepare_enrollment(h: &Harness, target: CharacterTarget) -> TestResult<String> {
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

async fn installed_authorization(
    h: &Harness,
    target: CharacterTarget,
    operation: Uuid,
    kind: &str,
    permission: &str,
) -> TestResult<Value> {
    let actor = "case-reviewer";
    let target = json!({
        "character_id": target.character.to_string(),
        "account_ref": target.account.to_string(),
        "world_id": target.world.to_string(),
        "node_id": null,
    });
    let installed: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority($1,1,$2)")
        .bind(ENVIRONMENT)
        .bind(json!([{ "admin_id": actor, "operation": kind, "version": 1, "permission": permission, "target": target }]))
        .fetch_one(&h.pool)
        .await?;
    assert!(installed);
    let owner: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,'agent',1)")
        .bind(format!(
            "world/{}",
            target["world_id"].as_str().ok_or("fixture world")?
        ))
        .fetch_one(&h.pool)
        .await?;
    assert!(owner);
    let (issued_at, expires_at): (String, String) = sqlx::query_as(
        r#"SELECT
          to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
          to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '1 minute','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    )
    .fetch_one(&h.pool)
    .await?;
    let request_id: Uuid = sqlx::query_scalar("SELECT game_character_uuid_v7()")
        .fetch_one(&h.pool)
        .await?;
    let request = json!({
        "kind": "command", "admin_operation_id": operation.to_string(), "request_id": request_id.to_string(),
        "operation": kind, "operation_version": 1, "target": target, "risk_class": "R3",
        "issued_at": issued_at, "expires_at": expires_at, "dry_run": false,
        "actor": {"admin_id": actor, "permission": permission},
    });
    let mut tx = h.pool.begin().await?;
    let binding = oteryn_admin_contracts::digest(&request).map_err(debug)?;
    assert_eq!(
        register_effect_attempt(&mut tx, &request, &binding, "agent", 1)
            .await
            .map_err(debug)?,
        Attempt::Registered,
    );
    tx.commit().await?;
    Ok(request)
}

#[test]
fn adm_g10_owner_commits_stats_with_native_revision_and_admin_event() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let harness = Harness::create(admin, "adm_g10_stats").await?;
                    let result = stats_case(&harness).await;
                    harness.cleanup().await?;
                    result
                })
            })()
            .map_err(debug)
        })?
        .join()
        .map_err(|_| "ADM-G10 stats worker failed")??;
    Ok(())
}

async fn stats_case(h: &Harness) -> TestResult {
    use crate::durability::admin_value::stats::{CorrectionAudit, CorrectionRules, StatsPatch};
    use oteryn_gameplay_content::content::{
        blessing_catalogue::BlessingCatalogue,
        character_progression_content::CharacterProgressionContent,
        training_formula::CompiledTrainingFormula,
    };
    const SECTION: &[u8] =
        include_bytes!("../../../../../rulesets/character/experience/native-section.json");
    const FORMULA: &[u8] =
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json");
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = CharacterAdminRecovery::capture(&h.root, &authority).map_err(debug)?;
    let target = fixture_target(h).await?;
    let operation = Uuid::from_bytes(id(93));
    let authorization = installed_authorization(
        h,
        target,
        operation,
        "player.stats.set",
        "game.player.value.write",
    )
    .await?;

    take_offline(h, target).await?;

    // A native actor can save pools above base maxima while Wheel bonuses are active.
    let wheel_vitals = (50_000, 25_000);
    sqlx::query(
        "INSERT INTO game_character_last_positions
         (character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
          map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence,health,mana)
         SELECT $1,$2,10,10,7,decode(repeat('00',32),'hex'),decode(repeat('00',32),'hex'),
                decode(repeat('00',32),'hex'),lease_generation,1,$3,$4
         FROM game_durability_admission_character_guards WHERE character_id=$1",
    )
    .bind(target.character)
    .bind(target.world)
    .bind(wheel_vitals.0)
    .bind(wheel_vitals.1)
    .execute(&h.pool)
    .await?;

    let mut tx = h.pool.begin().await?;
    authorize_effect(&mut tx, &authorization, &[authorization["target"].clone()])
        .await
        .map_err(debug)?;
    let mut character = recovery.lock(&mut tx, target).await.map_err(debug)?;
    let current = character.read_stats().await.map_err(debug)?;
    let training =
        CompiledTrainingFormula::from_profile(FORMULA, &current.content_revision).map_err(debug)?;
    let catalogue = BlessingCatalogue::load()?;
    let mut progression = CharacterProgressionContent::decode(SECTION)?.policy_for(
        &current.profile_revision,
        &current.ruleset_revision,
        &current.content_revision,
    )?;
    // The Character Authority harness declares its own revision keys. Use the
    // decoded native table with that fixture's interpretation tuple.
    progression
        .context
        .simulation
        .clone_from(&current.simulation_revision);
    progression
        .context
        .evidence
        .clone_from(&current.evidence_revision);
    progression
        .context
        .declaration
        .clone_from(&current.declaration_revision);
    progression
        .policy_revision
        .clone_from(&current.policy_revision);
    progression
        .reward_revision
        .clone_from(&current.reward_revision);
    let threshold = progression.thresholds[49];
    let patch = StatsPatch {
        progression: Some((threshold.level, threshold.minimum_experience.get())),
        stamina_minutes: Some(2400),
        capacity_centi_ounces: Some(80_000),
        blessings: Some(vec![catalogue.blessings[0].storage_key.clone()]),
        ..StatsPatch::default()
    };
    let rules = CorrectionRules {
        progression: &progression,
        formula: &training,
        blessings: &catalogue,
    };
    let stamina = StatsPatch {
        stamina_minutes: Some(2400),
        ..StatsPatch::default()
    };
    let stamina_plan = character
        .plan_stats(&current.character_revision, &stamina, &rules)
        .await
        .map_err(debug)?;
    assert_eq!(stamina_plan.after().saved_vitals, Some(wheel_vitals));
    assert!(matches!(
        character.plan_stats("2", &patch, &rules).await,
        Err(Error::Refused(Refusal::PreconditionFailed))
    ));
    let plan = character
        .plan_stats(&current.character_revision, &patch, &rules)
        .await
        .map_err(debug)?;
    assert_eq!(plan.before(), &current);
    assert_eq!(plan.after_capacity(), 80_000);
    let digest =
        sha2::Sha256::digest(oteryn_admin_contracts::canonical(&authorization).map_err(debug)?);
    use sha2::Digest;
    let pending = character
        .stage_stats(
            &plan,
            CorrectionAudit {
                environment: ENVIRONMENT,
                issuer: "platform/test",
                operation,
                reason_ref: CASE,
                intent_digest: &digest.into(),
            },
        )
        .await
        .map_err(debug)?;
    tx.commit().await?;
    assert_eq!(
        sqlx::query_as::<_, (String, i32, String)>(
            "SELECT r.character_revision::text,b.stamina_minutes,o.source
             FROM game_character_roots r JOIN game_character_build_state b USING(character_id)
             JOIN game_adm_g10_stats_receipts s USING(character_id)
             JOIN game_adm_g10_admin_outbox o USING(environment,issuer,operation_id)
             WHERE o.event_id=$1",
        )
        .bind(pending.event_id)
        .fetch_one(&h.pool)
        .await?,
        (pending.character_revision, 2400, "ADMIN".to_owned())
    );
    let provenance = format!("ADMIN:{operation}");
    let committed: String = sqlx::query_scalar(
        "SELECT provenance FROM game_character_blessings WHERE character_id=$1 AND blessing_key=$2",
    )
    .bind(target.character)
    .bind(&catalogue.blessings[0].storage_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(committed, provenance);

    let mut replay = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES($1,$2,$3)")
        .bind(target.character)
        .bind(&catalogue.blessings[1].storage_key)
        .bind(&provenance)
        .execute(&mut *replay)
        .await?;
    let error = replay
        .commit()
        .await
        .err()
        .ok_or("an earlier correction cannot add a blessing")?;
    assert_eq!(
        error.as_database_error().and_then(|error| error.code()).as_deref(),
        Some("23514")
    );
    Ok(())
}

async fn native_allowed(
    h: &Harness,
    character: Uuid,
    activation: &str,
    roster: &str,
) -> TestResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT game_adm_g10_native_principal_allowed($1,$2,$3,$4,$5)")
            .bind(ENVIRONMENT)
            .bind(PRINCIPAL)
            .bind(character)
            .bind(activation)
            .bind(roster)
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn advance_roster(
    h: &Harness,
    previous: &str,
    fingerprint: &str,
) -> TestResult<(String, String)> {
    let roster: String =
        sqlx::query_scalar("SELECT encode(sha256(convert_to($1::text,'UTF8')),'hex')")
            .bind(format!("{PRINCIPAL} {fingerprint} GM"))
            .fetch_one(&h.pool)
            .await?;
    let canonical = serde_json::to_vec(&json!({
        "environment": ENVIRONMENT,
        "control_seq": "2",
        "previous_link_sha256": previous,
        "roster_sha256": roster,
    }))?;
    let activation: String = sqlx::query_scalar("SELECT encode(sha256($1::bytea),'hex')")
        .bind(&canonical)
        .fetch_one(&h.pool)
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_staff_rosters VALUES($1,$2,$3,$4,$5,'GM')")
        .bind(ENVIRONMENT)
        .bind(&activation)
        .bind(&roster)
        .bind(PRINCIPAL)
        .bind(fingerprint)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_staff_control_links
            (environment,control_seq,kind,link_sha256,previous_link_sha256,activation_sha256,
             roster_sha256,principal,key_fingerprint,canonical,signature)
         VALUES($1,2,'ACTIVATION',$2,$3,$2,$4,$5,$6,$7,sha256($7))",
    )
    .bind(ENVIRONMENT)
    .bind(&activation)
    .bind(previous)
    .bind(&roster)
    .bind(PRINCIPAL)
    .bind(fingerprint)
    .bind(&canonical)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_staff_control_heads SET control_seq=2,link_sha256=$2,activation_sha256=$2 WHERE environment=$1")
        .bind(ENVIRONMENT).bind(&activation).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok((activation, roster))
}

pub(super) async fn take_offline(h: &Harness, target: CharacterTarget) -> TestResult {
    let mut logout = h.pool.begin().await?;
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE game_session_id=$1",
    )
    .bind(Uuid::from_bytes(id(SESSION)))
    .execute(&mut *logout)
    .await?;
    sqlx::query("UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL WHERE character_id=$1")
        .bind(target.character).execute(&mut *logout).await?;
    sqlx::query("UPDATE game_durability_admission_account_guards SET holder_game_session_id=NULL,presence_character_id=NULL WHERE account_id=$1")
        .bind(target.account).execute(&mut *logout).await?;
    logout.commit().await?;
    Ok(())
}
