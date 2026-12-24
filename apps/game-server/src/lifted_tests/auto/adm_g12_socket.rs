//! Call the production node dispatcher with journaled attempts and a current Game scope.
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild_chat_fixture::initial_guild_on_connection;
use crate::foundation::{ChannelId, WorldId};
use crate::node::{execute_adm_g12_case, uuid_text};
use oteryn_admin_contracts::{
    ErrorCode, NodeAdminReply, NodeAdminRequest, Operation, Request, digest, effect_command_digest,
    parse_json, sign,
};
use serde_json::{Value, json};

const AGENT: &str = "adm-g12-socket-test";
const GUILD: u8 = 89;
const OFFER: u8 = 90;
const VICE: u8 = 91;
const VICE_ACCOUNT: u8 = 92;

#[test]
fn adm_g12_socket_runs_fenced_market_cancel_and_guild_moderation() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_g12_socket", true).await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ADM-G12 socket PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &Harness) -> TestResult {
    seed(h).await?;
    let world = uuid_text(&id(WORLD));
    let grants = json!([
        grant(
            Operation::GuildMemberRemove,
            json!({"world_id":world, "guild_id":uuid_text(&id(GUILD)), "character_id":uuid_text(&id(VICE))})
        ),
        grant(
            Operation::GuildMemberRemove,
            json!({"world_id":world, "guild_id":uuid_text(&id(GUILD)), "character_id":uuid_text(&id(CHARACTER))})
        ),
        grant(
            Operation::GuildRename,
            json!({"world_id":world, "guild_id":uuid_text(&id(GUILD))})
        ),
        grant(
            Operation::MarketOfferCancel,
            json!({"world_id":world, "offer_id":uuid_text(&id(OFFER))})
        )
    ]);
    install_grants(h, 1, &grants).await?;
    let installed: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(installed);
    let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    for (slot, operation) in [
        Operation::GuildRename,
        Operation::MarketOfferCancel,
        Operation::GuildMemberRemove,
    ]
    .into_iter()
    .enumerate()
    {
        let vector = parse_json(include_bytes!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/market.offer.cancel.request.json"
        )).map_err(fixture::debug)?;
        let mut base: Request = serde_json::from_value(vector["request"].clone())?;
        let (issued, expires): (String,String) = sqlx::query_as(
            r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                      to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '4 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
        ).fetch_one(&h.pool).await?;
        base.target.world_id = Some(world.clone());
        base.operation = operation.name().into();
        base.actor.permission = operation.permission().into();
        base.risk_class = operation.minimum();
        base.issued_at = issued.clone();
        base.expires_at = expires;
        base.actor.step_up_at = Some(issued);
        base.params = match operation {
            Operation::GuildRename => {
                json!({"guild_id":uuid_text(&id(GUILD)),"expected_revision":"1","name":"Pine Guild"})
            }
            Operation::MarketOfferCancel => json!({"offer_id":uuid_text(&id(OFFER))}),
            Operation::GuildMemberRemove => {
                base.target.character_id = Some(uuid_text(&id(VICE)));
                json!({"guild_id":uuid_text(&id(GUILD)),"expected_revision":"2"})
            }
            _ => return Err("unexpected ADM-G12 operation".into()),
        };

        // Each signed request takes two identities: its delivery and its operation.
        let start_id = 100 + 20 * u8::try_from(slot)?;
        if operation == Operation::GuildMemberRemove {
            let mut leader = base.clone();
            leader.target.character_id = Some(uuid_text(&id(CHARACTER)));
            let leader = signed(leader, start_id + 16, &key)?;
            register(h, &leader).await?;
            assert_refused(call(h, &leader).await?, ErrorCode::AdmPreconditionFailed)?;
        }
        let mut dry_run = base.clone();
        dry_run.dry_run = true;
        let dry_run = signed(dry_run, start_id, &key)?;
        register(h, &dry_run).await?;
        let preview_reply = call(h, &dry_run).await?;
        let preview = match &preview_reply {
            NodeAdminReply::Completed { receipt } if operation != Operation::MarketOfferCancel => {
                receipt.preview.as_ref().ok_or("missing Guild preview")?
            }
            NodeAdminReply::MarketCancelPreview { receipt }
                if operation == Operation::MarketOfferCancel =>
            {
                &receipt.preview
            }
            _ => return Err(format!("missing planned result: {preview_reply:?}").into()),
        };
        let known = serde_json::to_value(&preview_reply)?;
        assert_eq!(serde_json::to_value(call(h, &dry_run).await?)?, known);

        let mut stale = base.clone();
        stale.params["preview_digest"] =
            json!(digest(&"invalidated impact").map_err(fixture::debug)?);
        let stale = signed(stale, start_id + 2, &key)?;
        register(h, &stale).await?;
        assert_refused(call(h, &stale).await?, ErrorCode::AdmPreviewStale)?;

        let mut invalid = base.clone();
        invalid.params["extra"] = json!(true);
        let invalid = signed(invalid, start_id + 4, &key)?;
        assert_refused(call(h, &invalid).await?, ErrorCode::AdmInvalidParams)?;

        let mut expired = base.clone();
        expired.expires_at = expired.issued_at.clone();
        let expired = signed(expired, start_id + 6, &key)?;
        register(h, &expired).await?;
        assert_refused(call(h, &expired).await?, ErrorCode::AdmExpired)?;

        let mut live = base.clone();
        live.params["preview_digest"] = json!(preview.digest);
        let live = signed(live, start_id + 8, &key)?;
        register(h, &live).await?;
        let reply = call(h, &live).await?;
        let NodeAdminReply::Completed { receipt } = &reply else {
            return Err(format!("expected committed result: {reply:?}").into());
        };
        assert_eq!(receipt.result.operation(), operation);
        assert!(receipt.preview.is_none());
        assert_eq!(
            serde_json::to_value(call(h, &live).await?)?,
            serde_json::to_value(reply)?
        );
        let mut conflict = live;
        conflict.params["preview_digest"] = json!(digest(&"different").map_err(fixture::debug)?);
        conflict.signature = sign(&conflict, &key).map_err(fixture::debug)?;
        assert_refused(call(h, &conflict).await?, ErrorCode::AdmIdempotencyConflict)?;

        // Current authority, rather than the original signed grant, controls the effect.
        install_grants(h, 2 + 2 * slot as i64, &json!([])).await?;
        let refused = signed(base, start_id + 10, &key)?;
        register(h, &refused).await?;
        assert_refused(call(h, &refused).await?, ErrorCode::AdmForbidden)?;
        install_grants(h, 3 + 2 * slot as i64, &grants).await?;
    }
    let (renames, cancellations, removals, vice_gone, leadership_released): (i64, i64, i64, bool, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_guild_staff_renames r JOIN admin_node_receipts a
                     ON a.operation_id=r.operation_id),
                (SELECT count(*) FROM game_market_operations m JOIN admin_node_receipts a
                     ON a.operation_id=m.transaction_id WHERE m.kind=7),
                (SELECT count(*) FROM game_guild_staff_member_removals m JOIN admin_node_receipts a
                     ON a.operation_id=m.operation_id JOIN game_guild_event_outbox e ON e.staff_member_removal_id=m.operation_id),
                NOT EXISTS (SELECT 1 FROM game_guild_members WHERE character_id=$1::text::uuid),
                NOT EXISTS (SELECT 1 FROM game_account_guild_leadership WHERE account_id=$2::text::uuid)",
    )
    .bind(uuid_text(&id(VICE)))
    .bind(uuid_text(&id(VICE_ACCOUNT)))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((renames, cancellations, removals), (1, 1, 1));
    assert!(vice_gone && leadership_released);
    let raised: Option<i64> = sqlx::query_scalar(
        "SELECT external_revision FROM game_character_external_revisions WHERE character_id=$1::text::uuid",
    )
    .bind(uuid_text(&id(VICE)))
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(
        raised,
        Some(1),
        "only the applied removal tells the member's session"
    );
    eprintln!("ADM_G12_SOCKET_PG_EXECUTED");
    Ok(())
}

fn grant(op: Operation, target: Value) -> Value {
    json!({"operation":op.name(),"version":1,"permission":op.permission(),"admin_id":"a-17","target":target})
}

async fn install_grants(h: &Harness, revision: i64, grants: &Value) -> TestResult {
    let installed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(revision)
            .bind(grants)
            .fetch_one(&h.pool)
            .await?;
    assert!(installed);
    Ok(())
}

fn signed(
    mut request: Request,
    identity: u8,
    key: &ed25519_dalek::SigningKey,
) -> TestResult<Request> {
    request.request_id = uuid_text(&id(identity));
    request.admin_operation_id = uuid_text(&id(identity + 1));
    request.signature = sign(&request, key).map_err(fixture::debug)?;
    Ok(request)
}

fn signed_job(
    mut request: Request,
    delivery: u8,
    job_id: &str,
    key: &ed25519_dalek::SigningKey,
) -> TestResult<Request> {
    request.request_id = uuid_text(&id(delivery));
    request.admin_operation_id = job_id.into();
    request.signature = sign(&request, key).map_err(fixture::debug)?;
    Ok(request)
}

async fn register(h: &Harness, request: &Request) -> TestResult {
    let authorized: String =
        sqlx::query_scalar("SELECT game_admin_register_effect_attempt($1,$2,$3,1)")
            .bind(serde_json::to_value(request)?)
            .bind(effect_command_digest(request).map_err(fixture::debug)?)
            .bind(AGENT)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(authorized, "registered");
    Ok(())
}

async fn call(h: &Harness, request: &Request) -> TestResult<NodeAdminReply> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let reply = execute_adm_g12_case(
            &h.root,
            WorldId::decode(&id(WORLD)).map_err(fixture::debug)?,
            ChannelId::decode(&id(CHANNEL)).map_err(fixture::debug)?,
            h.node.fact(),
            NodeAdminRequest {
                agent_id: AGENT.into(),
                request: request.clone(),
            },
        )
        .await;
        if !matches!(
            reply,
            NodeAdminReply::NotIssued {
                code: ErrorCode::AdmBusy
            }
        ) || tokio::time::Instant::now() >= deadline
        {
            return Ok(reply);
        }
        h.root.await_ready_by(deadline).await?;
    }
}

fn assert_refused(reply: NodeAdminReply, expected: ErrorCode) -> TestResult {
    match reply {
        NodeAdminReply::NotIssued { code } if code == expected => Ok(()),
        other => Err(format!("expected {expected:?}, received {other:?}").into()),
    }
}

async fn seed(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    initial_guild_on_connection(
        &mut tx,
        GuildId::from_bytes(id(GUILD)).map_err(fixture::debug)?,
        id(WORLD),
        "Oak Guild",
        CharacterId::from_bytes(id(CHARACTER)).map_err(fixture::debug)?,
        id(40),
    )
    .await?;
    let vice = uuid_text(&id(VICE));
    let vice_account = uuid_text(&id(VICE_ACCOUNT));
    let guild = uuid_text(&id(GUILD));
    sqlx::query("INSERT INTO game_character_account_guards (account_id) VALUES ($1::text::uuid)")
        .bind(&vice_account)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
        profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
        SELECT $1::text::uuid,$2::text::uuid,world_id,lifecycle,character_revision,
        profile_revision,ruleset_revision,content_revision,starter_template_revision,'Fixture Vice',sex,creation_vocation
        FROM game_character_roots WHERE character_id=$3::text::uuid")
        .bind(&vice).bind(&vice_account).bind(uuid_text(&id(CHARACTER))).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_members VALUES ($1::text::uuid,$2::text::uuid,2,'',1)")
        .bind(&vice)
        .bind(&guild)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_account_guild_leadership VALUES ($1::text::uuid,$2::text::uuid,$3::text::uuid)")
        .bind(&vice_account).bind(&guild).bind(&vice).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_market_books VALUES(encode($1,'hex')::uuid, 'oteryn:content.item.vase')",
    )
    .bind(id(WORLD).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,
                  side,account_id,character_id,piece_price,amount,remaining,created_at_us,
                  expires_at_us,state,escrow_gold,held_credit_gold)
         SELECT encode($1,'hex')::uuid,world_id,'oteryn:content.item.vase','r1',1,
                account_id,character_id,25,10,10,now_us,now_us+2592000000000,1,250,0
         FROM game_character_roots
         CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint now_us) clock
         WHERE character_id=encode($2,'hex')::uuid",
    ).bind(id(OFFER).as_slice()).bind(id(CHARACTER).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn adm_g12_socket_disbands_through_authorized_native_stages() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_g12_disband", true).await?;
                    let result = exercise_disband(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ADM-G12 disband PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise_disband(h: &Harness) -> TestResult {
    use crate::durability::guild::{GuildDisbandJobRequest, GuildDisbandOutcome};
    use oteryn_admin_contracts::{GuildDisbandImpact, GuildDisbandParams};

    // Reconcile the fresh store before installing the scenario's live state.
    h.root.await_ready().await?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    seed(h).await?;
    let world = uuid_text(&id(WORLD));
    let guild = uuid_text(&id(GUILD));
    let grant = json!([grant(
        Operation::GuildDisband,
        json!({"world_id":world,"guild_id":guild})
    )]);
    install_grants(h, 1, &grant).await?;
    let owner: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(owner);
    let fixture = parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.disband.request.json"
    ))
    .map_err(fixture::debug)?;
    let mut request: Request = serde_json::from_value(fixture["request"].clone())?;
    let (start, end, plan_deadline): (String,String,String) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC' - interval '1 second','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '4 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC' + interval '20 minutes','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    request.target.world_id = Some(world.clone());
    request.issued_at = start.clone();
    request.actor.step_up_at = Some(start);
    request.expires_at = end;
    let stage_ids = [190, 191, 192].map(|n| uuid_text(&id(n)));
    request.params["guild_id"] = json!(guild);
    request.params["plan_expires_at"] = json!(plan_deadline);
    request.params["stage_ids"] = json!(stage_ids);
    let mut reader = h.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *reader)
        .await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *reader)
        .await?;
    let sqlx::types::Json(impact): sqlx::types::Json<GuildDisbandImpact> =
        sqlx::query_scalar("SELECT game_guild_admin_plan_read($1::text::uuid,$2::text::uuid)")
            .bind(&world)
            .bind(&guild)
            .fetch_one(&mut *reader)
            .await?;
    reader.commit().await?;
    assert_eq!(impact.members, 2);
    let params: GuildDisbandParams = serde_json::from_value(request.params.clone())?;
    let plan = params.plan(&world, &impact).map_err(fixture::debug)?;
    let plan_digest = plan.digest().map_err(fixture::debug)?;
    request.params["plan_digest"] = json!(plan_digest);
    let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);

    let mut invalid = request.clone();
    invalid.params["extra"] = json!(true);
    assert_refused(
        call(h, &signed(invalid, 160, &key)?).await?,
        ErrorCode::AdmInvalidParams,
    )?;
    let mut expired = request.clone();
    expired.dry_run = true;
    expired.expires_at = expired.issued_at.clone();
    let expired = signed(expired, 162, &key)?;
    register(h, &expired).await?;
    assert_refused(call(h, &expired).await?, ErrorCode::AdmExpired)?;
    let mut preview = request.clone();
    preview.dry_run = true;
    let preview = signed(preview, 164, &key)?;
    register(h, &preview).await?;
    let NodeAdminReply::Completed { receipt } = call(h, &preview).await? else {
        return Err("Guild disband preview did not commit".into());
    };
    let preview_digest = receipt
        .preview
        .ok_or("missing Guild disband preview")?
        .digest;
    // The apply identity is reserved for the exact approved intent. A preview
    // with a different plan digest is rejected under its own operation ID.
    let mut stale = request.clone();
    stale.dry_run = true;
    stale.params["plan_digest"] = json!(digest(&"wrong plan").map_err(fixture::debug)?);
    let stale = signed(stale, 166, &key)?;
    register(h, &stale).await?;
    assert_refused(call(h, &stale).await?, ErrorCode::AdmPreviewStale)?;
    request.params["preview_digest"] = json!(preview_digest);
    let start = signed_job(request, 180, &plan.job_id, &key)?;
    register(h, &start).await?;
    let reply = call(h, &start).await?;
    assert!(
        matches!(&reply, NodeAdminReply::Completed { receipt } if receipt.result.operation() == Operation::GuildDisband),
        "{reply:?}"
    );
    assert_eq!(
        serde_json::to_value(call(h, &start).await?)?,
        serde_json::to_value(reply)?
    );
    let mut conflict = start.clone();
    conflict.params["expected_revision"] = json!("2");
    conflict.signature = sign(&conflict, &key).map_err(fixture::debug)?;
    assert_refused(call(h, &conflict).await?, ErrorCode::AdmIdempotencyConflict)?;

    h.root.await_ready().await?;
    let job = GuildDisbandJobRequest {
        world_id: WorldId::decode(&id(WORLD)).map_err(fixture::debug)?,
        guild_id: GuildId::from_bytes(id(GUILD)).map_err(fixture::debug)?,
    };
    assert_eq!(
        h.root
            .advance_guild_disband(&authority, &h.node, job.clone())
            .await
            .map_err(fixture::debug)?,
        GuildDisbandOutcome::WaitingForAdminAuthority
    );
    provision_disband_stage(h, &stage_ids[0], 1, &plan_digest, &plan_deadline).await?;
    install_grants(h, 2, &json!([])).await?;
    assert_eq!(
        h.root
            .advance_guild_disband(&authority, &h.node, job.clone())
            .await
            .map_err(fixture::debug)?,
        GuildDisbandOutcome::WaitingForAdminAuthority
    );
    let code: String = sqlx::query_scalar("SELECT receipt->>'code' FROM admin_effect_stage_decisions WHERE stage_id=$1::text::uuid AND revision=1")
        .bind(&stage_ids[0]).fetch_one(&h.pool).await?;
    assert_eq!(code, "ADM_FORBIDDEN");
    install_grants(h, 3, &grant).await?;
    for (index, stage) in stage_ids.iter().enumerate() {
        provision_disband_stage(
            h,
            stage,
            if index == 0 { 2 } else { 1 },
            &plan_digest,
            &plan_deadline,
        )
        .await?;
        let outcome = h
            .root
            .advance_guild_disband(&authority, &h.node, job.clone())
            .await
            .map_err(fixture::debug)?;
        match index {
            0 => assert_eq!(
                outcome,
                GuildDisbandOutcome::Advanced {
                    step: 1,
                    removed: 0
                }
            ),
            1 => assert_eq!(
                outcome,
                GuildDisbandOutcome::Advanced {
                    step: 2,
                    removed: 1
                }
            ),
            _ => assert_eq!(outcome, GuildDisbandOutcome::Disbanded { revision: 4 }),
        }
    }
    let (committed, payout, remaining): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM admin_effect_stage_decisions WHERE state='committed'),
                (SELECT count(*) FROM game_guild_bank_operations WHERE kind='GUILD_DISBAND_PAYOUT'),
                (SELECT count(*) FROM game_guild_members)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((committed, payout, remaining), (3, 1, 0));
    Ok(())
}

async fn provision_disband_stage(
    h: &Harness,
    stage: &str,
    revision: i64,
    plan_digest: &str,
    deadline: &str,
) -> TestResult {
    let provisioned: bool = sqlx::query_scalar(
        "SELECT game_admin_provision_stage_authority($1::text::uuid,$2,$3,$4,1,$5::text::timestamptz)",
    ).bind(stage).bind(revision).bind(plan_digest).bind(AGENT).bind(deadline).fetch_one(&h.pool).await?;
    assert!(provisioned);
    Ok(())
}

#[path = "adm_g12_socket/house.rs"]
mod house;
