//! Call the production node dispatcher with journaled attempts and a current Game scope.
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild_chat_fixture::initial_guild_on_connection;
use crate::foundation::{ChannelId, WorldId};
use crate::node::{execute_adm_g12_case, uuid_text};
use oteryn_admin_contracts::{
    ErrorCode, NodeAdminReply, NodeAdminRequest, Operation, Request, RiskClass, digest,
    effect_command_digest, parse_json, sign,
};
use serde_json::{Value, json};

const AGENT: &str = "adm-g12-socket-test";
const GUILD: u8 = 89;
const OFFER: u8 = 90;

#[test]
fn adm_g12_socket_runs_fenced_market_cancel_and_guild_rename() -> TestResult {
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
    for (slot, operation) in [Operation::GuildRename, Operation::MarketOfferCancel]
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
        base.params = if operation == Operation::GuildRename {
            json!({"guild_id":uuid_text(&id(GUILD)),"expected_revision":"1","name":"Pine Guild"})
        } else {
            json!({"offer_id":uuid_text(&id(OFFER))})
        };

        let start_id = if slot == 0 { 100 } else { 120 };
        let mut dry_run = base.clone();
        dry_run.dry_run = true;
        let dry_run = signed(dry_run, start_id, &key)?;
        register(h, &dry_run).await?;
        let preview_reply = call(h, &dry_run).await?;
        let preview = match &preview_reply {
            NodeAdminReply::Completed { receipt } if operation == Operation::GuildRename => {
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
            json!(digest("invalidated impact").map_err(fixture::debug)?);
        let stale = signed(stale, start_id + 1, &key)?;
        register(h, &stale).await?;
        assert_refused(call(h, &stale).await?, ErrorCode::AdmPreviewStale)?;

        let mut invalid = base.clone();
        invalid.params["extra"] = json!(true);
        let invalid = signed(invalid, start_id + 2, &key)?;
        assert_refused(call(h, &invalid).await?, ErrorCode::AdmInvalidParams)?;

        let mut expired = base.clone();
        expired.expires_at = expired.issued_at.clone();
        let expired = signed(expired, start_id + 3, &key)?;
        register(h, &expired).await?;
        assert_refused(call(h, &expired).await?, ErrorCode::AdmExpired)?;

        let mut live = base.clone();
        live.params["preview_digest"] = json!(preview.digest);
        let live = signed(live, start_id + 4, &key)?;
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
        conflict.params["preview_digest"] = json!(digest("different").map_err(fixture::debug)?);
        conflict.signature = sign(&conflict, &key).map_err(fixture::debug)?;
        assert_refused(call(h, &conflict).await?, ErrorCode::AdmIdempotencyConflict)?;

        // Current authority, rather than the original signed grant, controls the effect.
        install_grants(h, 2 + 2 * slot as i64, &json!([])).await?;
        let refused = signed(base, start_id + 5, &key)?;
        register(h, &refused).await?;
        assert_refused(call(h, &refused).await?, ErrorCode::AdmForbidden)?;
        install_grants(h, 3 + 2 * slot as i64, &grants).await?;
    }
    let (renames, cancellations): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_guild_staff_renames r JOIN admin_node_receipts a
                     ON a.operation_id=r.operation_id),
                (SELECT count(*) FROM game_market_operations m JOIN admin_node_receipts a
                     ON a.operation_id=m.transaction_id WHERE m.kind=7)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((renames, cancellations), (1, 1));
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
    Ok(execute_adm_g12_case(
        &h.root,
        WorldId::decode(&id(WORLD)).map_err(fixture::debug)?,
        ChannelId::decode(&id(CHANNEL)).map_err(fixture::debug)?,
        h.node.fact(),
        NodeAdminRequest {
            agent_id: AGENT.into(),
            request: request.clone(),
        },
    )
    .await)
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
