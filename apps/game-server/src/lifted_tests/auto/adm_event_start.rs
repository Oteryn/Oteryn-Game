//! `world.event.control` START through the node dispatch, up to the committed firing.
use super::adm_raid_node::{AGENT, NOW, completed, delivery, due_firings, register, seed};
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::foundation::{ChannelId, WorldId};
use crate::node::{dispatch_fixture, uuid_text};
use oteryn_admin_contracts::{
    EffectApprovalEvidence, ErrorCode as E, EventControlResult, EventImpact, EventPlan, EventState,
    NodeAdminReply as Reply, NodeAdminRequest, NodeResult, Request,
};
use oteryn_gameplay_content::content::ProductionKey;
use serde_json::{Value, json};

const RAID: &str = "raid:badger";
const FIRING: u8 = 99;

#[test]
fn an_approved_event_start_commits_exactly_the_named_firing() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                fixture::runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_event_start", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(debug)
        })?
        .join()
        .map_err(|_| "event start PostgreSQL thread failed")??;
    Ok(())
}

fn code(reply: Reply) -> Option<E> {
    match reply {
        Reply::NotIssued { code } => Some(code),
        _ => None,
    }
}

/// The dry run of a START, issued now with a window of one day.
async fn preview(h: &Harness, world: &str, revision: &str) -> TestResult<Request> {
    let vector: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/world-event-control.v1.json"
    ))?;
    let mut request: Request = serde_json::from_value(vector["preview_request"].clone())?;
    let issued: String = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    let (now_ms, expires): (i64, String) = sqlx::query_as(
        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
                to_char((clock_timestamp()+interval '5 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    )
    .fetch_one(&h.pool)
    .await?;
    request.actor.admin_id = "a-17".into();
    request.actor.mfa_at = issued.clone();
    request.actor.step_up_at = Some(issued.clone());
    request.issued_at = issued;
    request.expires_at = expires;
    request.target.world_id = Some(world.into());
    request.params = json!({
        "action": "START",
        "event_instance_id": uuid_text(&id(FIRING)),
        "event_definition_id": RAID,
        "definition_revision": "07".repeat(32),
        "expected_state_revision": revision,
        "schedule_window": {
            "starts_at_ms": now_ms.to_string(),
            "ends_at_ms": (now_ms + 86_400_000).to_string(),
        },
    });
    Ok(request)
}

async fn exercise(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    h.root.await_ready().await?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD))?;
    let channel = ChannelId::decode(&id(CHANNEL))?;
    let key = ProductionKey::new(RAID)?;
    seed(h, &authority, world, channel, &key).await?;
    let world_text = uuid_text(world.as_bytes());
    let channel_text = uuid_text(channel.as_bytes());

    // A World-wide transition needs a grant on the World and on each Channel for both actors.
    let whole = json!({
        "world_id": world_text, "node_id": null, "account_ref": null, "character_id": null,
    });
    let mut one = whole.clone();
    one["channel_id"] = json!(channel_text);
    let grants: Vec<Value> = ["a-17", "a-23"]
        .into_iter()
        .flat_map(|actor| {
            [&whole, &one].map(|target| {
                json!({
                    "admin_id": actor, "operation": "world.event.control", "version": 1,
                    "permission": "game.world.event.control", "target": target,
                })
            })
        })
        .collect();
    let ready: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world_text}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let ready: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
        .bind(json!(grants))
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let revision: String = sqlx::query_scalar(
        "SELECT revision::text FROM game_world_raid_schedules WHERE world_id=$1::text::uuid AND raid_key=$2",
    )
    .bind(&world_text)
    .bind(RAID)
    .fetch_one(&h.pool)
    .await?;
    let preview = preview(h, &world_text, &revision).await?;

    // Every choice that is not on the current list is refused before anything is stored.
    let next = (revision.parse::<u64>()? + 1).to_string();
    for (tag, member, value, expected) in [
        (81, "action", json!("STOP"), E::EventCleanupUnsafe),
        (
            82,
            "event_definition_id",
            json!("raid:abdendriel.bearsandwasps"),
            E::EventDefinitionUnapproved,
        ),
        (
            83,
            "definition_revision",
            json!("08".repeat(32)),
            E::EventScheduleConflict,
        ),
        (
            84,
            "expected_state_revision",
            json!(next),
            E::EventScheduleConflict,
        ),
        (
            85,
            "schedule_window",
            json!({"starts_at_ms": "1", "ends_at_ms": "2"}),
            E::EventScheduleConflict,
        ),
        (86, "channel_id", json!(channel_text), E::AdmInvalidParams),
    ] {
        let mut changed = preview.clone();
        changed.params[member] = value;
        let changed = delivery(&changed, tag)?;
        register(h, &changed).await?;
        assert_eq!(
            code(dispatch_fixture(h, &authority, changed).await?),
            Some(expected),
            "{member}"
        );
    }

    let first = delivery(&preview, 87)?;
    register(h, &first).await?;
    let receipt = completed(dispatch_fixture(h, &authority, first).await?)?;
    let shown = receipt.preview.ok_or("preview missing")?;
    let NodeResult::WorldEventControl(EventControlResult::Preview { plan }) = receipt.result else {
        return Err("expected an event plan".into());
    };
    planned(&plan, &world_text, &channel_text, &revision);
    assert_eq!(shown.effects.len(), 2);
    assert!(due_firings(h, channel).await?.is_empty());

    let execute = approved(h, &preview, shown.digest).await?;
    let NodeResult::WorldEventControl(EventControlResult::Transitioned {
        event_instance_id,
        old_state,
        new_state,
        state_revision,
        ..
    }) = start(h, &authority, &execute).await?
    else {
        return Err("expected a transition".into());
    };
    assert_eq!(event_instance_id.as_str(), uuid_text(&id(FIRING)));
    assert_eq!(old_state, EventState::NotStarted);
    assert_eq!(new_state, plan.new_state);
    assert_eq!(state_revision, next);
    let stored: Vec<(String, String)> = sqlx::query_as(
        "SELECT f.firing_id::text, t.channel_id::text FROM game_world_raid_firings f
         JOIN game_world_raid_targets t USING (firing_id)",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(stored, [(uuid_text(&id(FIRING)), channel_text)]);
    Ok(())
}

fn planned(plan: &EventPlan, world: &str, channel: &str, revision: &str) {
    assert_eq!(plan.world_id.as_str(), world);
    assert_eq!(plan.state_revision, revision);
    assert_eq!(plan.old_state, EventState::NotStarted);
    assert_eq!(plan.reward_impact, EventImpact::Definition);
    assert_eq!(plan.cleanup_impact, EventImpact::Definition);
    let targets: Vec<_> = plan
        .targets
        .iter()
        .map(|target| (target.channel_id.as_str(), target.owner_generation.as_str()))
        .collect();
    assert_eq!(targets, [(channel, "1")]);
}

/// The execution of a preview with its approver named, but without stored approval evidence.
async fn approved(h: &Harness, preview: &Request, digest: String) -> TestResult<NodeAdminRequest> {
    let approved_at: String = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    let mut execute = preview.clone();
    execute.params["preview_digest"] = json!(digest);
    execute.dry_run = false;
    execute.issued_at = approved_at.clone();
    execute.approvals = serde_json::from_value(json!([
        {"admin_id": "a-23", "approval_id": "event-start", "approved_at": approved_at}
    ]))?;
    let execute = delivery(&execute, 88)?;
    register(h, &execute).await?;
    Ok(execute)
}

/// Without the recorded approval nothing starts. With it the start commits once, and an exact
/// retry returns the same receipt.
async fn start(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    execute: &NodeAdminRequest,
) -> TestResult<NodeResult> {
    assert_eq!(
        code(dispatch_fixture(h, authority, execute.clone()).await?),
        Some(E::AdmForbidden)
    );
    let firings: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_firings")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(firings, 0);
    let request = &execute.request;
    let approval = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: "event-start".into(),
        operation_id: request.admin_operation_id.clone(),
        requester: "a-17".into(),
        approver: "a-23".into(),
        approved_at: request.issued_at.clone(),
        approver_step_up_at: request
            .actor
            .step_up_at
            .clone()
            .ok_or("step-up time missing")?,
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: request.params["preview_digest"]
            .as_str()
            .ok_or("preview digest missing")?
            .into(),
    };
    let saved: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(sqlx::types::Json(approval))
        .fetch_one(&h.pool)
        .await?;
    assert!(saved);
    let result = completed(dispatch_fixture(h, authority, execute.clone()).await?)?;
    assert!(result.preview.is_none());
    let replay = completed(dispatch_fixture(h, authority, execute.clone()).await?)?;
    assert_eq!(
        serde_json::to_value(&result)?,
        serde_json::to_value(replay)?
    );
    Ok(result.result)
}
