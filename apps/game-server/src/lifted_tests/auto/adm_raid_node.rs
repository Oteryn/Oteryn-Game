use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::raid_schedule::{RaidScheduleCandidate, RaidSchedulerCheck};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};
use crate::node::{dispatch_fixture, tick_schedule_fixture, uuid_text};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{
    EffectApprovalEvidence, ErrorCode as E, NodeAdminReply as Reply, NodeAdminRequest, NodeReceipt,
    Request,
    adm_g13::{
        RaidScheduleParams,
        schedule::{Revisions, job},
    },
    digest, effect_command_digest,
};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_durability::admin_effects::{Attempt, register_effect_attempt};
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
use serde_json::{Value, json};

pub(super) const AGENT: &str = "adm-raid-node-test";
pub(super) const NOW: &str =
    "SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')";

#[test]
fn signed_raid_node_dispatch_previews_approves_commits_and_fences_retry() -> TestResult {
    scenario(false)
}

#[test]
fn signed_raid_schedule_is_consumed_once_by_the_native_scheduler() -> TestResult {
    scenario(true)
}

fn scenario(schedule: bool) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                fixture::runtime()?.block_on(async {
                    let name = if schedule {
                        "adm_raid_schedule"
                    } else {
                        "adm_raid_node"
                    };
                    let h = Harness::create(admin, name, false).await?;
                    let result = exercise(&h, schedule).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(debug)
        })?
        .join()
        .map_err(|_| "raid node PostgreSQL thread failed")??;
    Ok(())
}

async fn exercise(h: &Harness, schedule: bool) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    h.root.await_ready().await?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD))?;
    let channel = ChannelId::decode(&id(CHANNEL))?;
    let key = ProductionKey::new("raid:badger")?;
    seed(h, &authority, world, channel, &key).await?;
    let world_text = uuid_text(world.as_bytes());
    let channel_text = uuid_text(channel.as_bytes());
    let target = json!({
        "world_id":world_text,"node_id":null,"account_ref":null,"character_id":null,
        "channel_id":channel_text,
    });
    let operation = if schedule {
        "world.raid.schedule"
    } else {
        "world.raid.trigger"
    };
    let grant = |actor| {
        json!({
            "admin_id":actor,"operation":operation,"version":1,
            "permission":"game.world.events","target":target,
        })
    };
    let ready: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world_text}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let ready: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
        .bind(json!([grant("a-17"), grant("a-23")]))
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let vector: Value = serde_json::from_str(if schedule {
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.raid.schedule.json"
        )
    } else {
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.raid.trigger.json"
        )
    })?;
    let mut preview: Request = serde_json::from_value(vector["dry_run"]["request"].clone())?;
    preview.target.world_id = Some(world_text);
    preview.params["raid_key"] = json!(key.as_str());
    preview.params["expected_bundle_digest"] = json!(URL_SAFE_NO_PAD.encode([7; 32]));
    let revision: String = sqlx::query_scalar(
        "SELECT revision::text FROM game_world_raid_schedules WHERE world_id=$1::text::uuid AND raid_key=$2",
    ).bind(uuid_text(world.as_bytes())).bind(key.as_str()).fetch_one(&h.pool).await?;
    preview.params["expected_raid_state_digest"] = json!(digest(&json!({
        "raid_key":key.as_str(),"reset_epoch":"1","schedule_revision":revision,"active_firing_id":null,"pending_reservations":[],
    })).map_err(debug)?);
    preview.params["expected_channel_set_digest"] = json!(
        digest(&json!([
            {"channel_id":channel_text,"owner_generation":"1"}
        ]))
        .map_err(debug)?
    );
    if schedule {
        let (start, deadline, expires): (i64, i64, String) = sqlx::query_as(
            r#"WITH now AS (SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint ms)
             SELECT ms+5000, ms+60000,
                    to_char(to_timestamp((ms+60000) / 1000.0) AT TIME ZONE 'UTC',
                            'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') FROM now"#,
        )
        .fetch_one(&h.pool)
        .await?;
        let execution_id = uuid_text(&id(109)).try_into().map_err(debug)?;
        let stage_id =
            oteryn_admin_contracts::adm_g13::schedule::schedule_id(&execution_id).map_err(debug)?;
        preview.params["stage_id"] = json!(stage_id.as_str());
        preview.params["scheduled_at_ms"] = json!(start);
        preview.params["start_before_ms"] = json!(deadline);
        preview.params["plan_expires_at"] = json!(expires);
        let params: RaidScheduleParams = serde_json::from_value(preview.params.clone())?;
        let selected = Revisions {
            bundle_digest: params.expected_bundle_digest.as_str().into(),
            raid_state_digest: params.expected_raid_state_digest.as_str().into(),
            channel_set_digest: params.expected_channel_set_digest.as_str().into(),
        };
        preview.params["plan_digest"] = json!(
            job(&params, vec![target], &selected)
                .and_then(|plan| plan.digest())
                .map_err(debug)?
        );
    }
    let issued: String = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    preview.issued_at = issued.clone();
    preview.actor.step_up_at = Some(issued.clone());
    preview.expires_at = sqlx::query_scalar(
        "SELECT to_char((clock_timestamp()+interval '5 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    ).fetch_one(&h.pool).await?;

    let mut invalid = delivery(&preview, 81)?;
    invalid.request.params["unexpected"] = json!(true);
    assert!(matches!(
        dispatch_fixture(h, &authority, invalid).await?,
        Reply::NotIssued {
            code: E::AdmInvalidParams
        }
    ));

    let mut expired = preview.clone();
    expired.issued_at = "2000-01-01T00:00:00Z".into();
    expired.expires_at = "2000-01-01T00:01:00Z".into();
    let expired = delivery(&expired, 82)?;
    register(h, &expired).await?;
    assert!(matches!(
        dispatch_fixture(h, &authority, expired).await?,
        Reply::NotIssued {
            code: E::AdmExpired
        }
    ));

    let mut stale = preview.clone();
    stale.params["expected_channel_set_digest"] = json!(URL_SAFE_NO_PAD.encode([8; 32]));
    let stale = delivery(&stale, 83)?;
    register(h, &stale).await?;
    assert!(matches!(
        dispatch_fixture(h, &authority, stale).await?,
        Reply::NotIssued {
            code: E::AdmPreviewStale
        }
    ));

    let preview_delivery = delivery(&preview, 84)?;
    register(h, &preview_delivery).await?;
    let receipt = completed(dispatch_fixture(h, &authority, preview_delivery).await?)?;
    let digest = receipt.preview.ok_or("preview result missing")?.digest;
    assert!(due_firings(h, channel).await?.is_empty());

    let approved_at: String = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    let mut execute = preview.clone();
    execute.params["preview_digest"] = json!(digest);
    execute.dry_run = false;
    execute.issued_at = approved_at.clone();
    execute.approvals = serde_json::from_value(json!([
        {"admin_id":"a-23","approval_id":"raid-trigger-node","approved_at":approved_at}
    ]))?;
    let execute = delivery(&execute, 85)?;
    register(h, &execute).await?;
    assert!(matches!(
        dispatch_fixture(h, &authority, execute.clone()).await?,
        Reply::NotIssued {
            code: E::AdmForbidden
        }
    ));
    let approval = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: "raid-trigger-node".into(),
        operation_id: execute.request.admin_operation_id.clone(),
        requester: "a-17".into(),
        approver: "a-23".into(),
        approved_at,
        approver_step_up_at: issued,
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: digest,
    };
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(sqlx::types::Json(approval))
        .fetch_one(&h.pool)
        .await?;
    assert!(saved);
    let result = completed(dispatch_fixture(h, &authority, execute.clone()).await?)?;
    assert!(result.preview.is_none());
    let replay = completed(dispatch_fixture(h, &authority, execute.clone()).await?)?;
    assert_eq!(
        serde_json::to_value(&result)?,
        serde_json::to_value(replay)?
    );
    let mut conflict = execute.clone();
    conflict.request.params["raid_key"] = json!("raid:abdendriel.bearsandwasps");
    assert!(matches!(
        dispatch_fixture(h, &authority, conflict).await?,
        Reply::NotIssued {
            code: E::AdmIdempotencyConflict
        }
    ));
    if schedule {
        assert!(due_firings(h, channel).await?.is_empty());
        let params: RaidScheduleParams = serde_json::from_value(execute.request.params.clone())?;
        let provisioned: bool = sqlx::query_scalar(
            "SELECT game_admin_provision_stage_authority($1::text::uuid,1,$2,$3,1,$4::text::timestamptz)",
        ).bind(params.stage_id.as_str()).bind(params.plan_digest.as_str()).bind(AGENT)
            .bind(&params.plan_expires_at).fetch_one(&h.pool).await?;
        assert!(provisioned);
        let remaining: i64 = sqlx::query_scalar(
            "SELECT greatest($1::bigint-floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint,0)",
        ).bind(i64::try_from(params.scheduled_at_ms)?).fetch_one(&h.pool).await?;
        tokio::time::sleep(std::time::Duration::from_millis(u64::try_from(remaining)?)).await;
        h.root.await_ready().await?;
        tick_schedule_fixture(h, &authority).await?;
        h.root.await_ready().await?;
        tick_schedule_fixture(h, &authority).await?;
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM admin_effect_stage_decisions WHERE stage_id=$1::text::uuid AND state='committed'",
        ).bind(params.stage_id.as_str()).fetch_one(&h.pool).await?;
        assert_eq!(receipts, 1);
        assert_eq!(
            serde_json::to_value(&result.result)?["result"]["schedule_id"],
            execute.request.admin_operation_id
        );
    }
    let firings = due_firings(h, channel).await?;
    assert_eq!(firings.len(), 1);
    assert_eq!(firings[0].1, key);
    if schedule {
        assert_eq!(
            uuid_text(&firings[0].0),
            execute.request.params["stage_id"]
                .as_str()
                .ok_or("stage identity missing")?
        );
    } else {
        assert_eq!(
            serde_json::to_value(result.result)?["result"]["firing_id"],
            uuid_text(&firings[0].0)
        );
    }
    Ok(())
}

/// A refused dispatch can retire its holder, so wait for the root to rearm first.
pub(super) async fn due_firings(
    h: &Harness,
    channel: ChannelId,
) -> TestResult<Vec<([u8; 16], ProductionKey)>> {
    h.root.await_ready().await?;
    Ok(h.root.due_raid_firings(channel).await?)
}

pub(super) fn completed(reply: Reply) -> TestResult<Box<NodeReceipt>> {
    match reply {
        Reply::Completed { receipt } => Ok(receipt),
        other => Err(format!("expected committed node result, got {other:?}").into()),
    }
}

pub(super) fn delivery(template: &Request, tag: u8) -> TestResult<NodeAdminRequest> {
    let mut request = template.clone();
    request.request_id = uuid_text(&id(tag));
    request.admin_operation_id = uuid_text(&id(tag + 24));
    request.nonce = URL_SAFE_NO_PAD.encode(id(tag + 64));
    let key = ed25519_dalek::SigningKey::from_bytes(&[13; 32]);
    request.signature = oteryn_admin_contracts::sign(&request, &key).map_err(debug)?;
    Ok(NodeAdminRequest {
        agent_id: AGENT.into(),
        request,
    })
}

pub(super) async fn register(h: &Harness, envelope: &NodeAdminRequest) -> TestResult {
    let mut tx = h.pool.begin().await?;
    let registered = register_effect_attempt(
        &mut tx,
        &serde_json::to_value(&envelope.request)?,
        &effect_command_digest(&envelope.request).map_err(debug)?,
        AGENT,
        1,
    )
    .await
    .map_err(debug)?;
    assert_eq!(registered, Attempt::Registered);
    tx.commit().await?;
    Ok(())
}

pub(super) async fn seed(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    world: WorldId,
    channel: ChannelId,
    key: &ProductionKey,
) -> TestResult {
    let bundle = [7; 32];
    world_epoch(h, world, bundle).await?;
    let firing_id = id(80);
    let catalogue = RaidCatalogue::embedded()?;
    let definition = catalogue
        .get(key)
        .ok_or("missing catalog raid")?
        .select(bundle, firing_id)?
        .definition;
    let outcome = h
        .root
        .check_raid_schedules(
            authority,
            &h.node,
            RaidSchedulerCheck {
                world,
                channel,
                generation: ScopeOwnershipGeneration::new(1)?,
                reset_epoch: 1,
                now_ms: 0,
                bundle_digest: bundle,
                candidates: vec![RaidScheduleCandidate {
                    key: key.clone(),
                    definition,
                    eligible: true,
                    calendar: None,
                    firing_id,
                    global_margin_ms: 0,
                    lua: None,
                    calendar_window: None,
                    defeat_gate: None,
                }],
            },
        )
        .await?;
    assert!(outcome.firings.is_empty());
    Ok(())
}

pub(super) async fn world_epoch(h: &Harness, world: WorldId, bundle: [u8; 32]) -> TestResult {
    sqlx::query(
        "INSERT INTO game_world_reset_epochs
         (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,
          calendar,calendar_revision,activated_at,reset_month)
         VALUES (encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')",
    ).bind(world.as_bytes().as_slice()).bind(bundle.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}
