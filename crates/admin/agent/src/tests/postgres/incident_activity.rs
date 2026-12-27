use super::incident_evidence::{CASE, SCOPE, refresh, sign_current, utc, wait_db_after};
use super::read_executors::{ACCOUNT, CHANNEL, CHARACTER, WORLD};
use super::*;
use crate::{
    channel::{Agent, SystemClock},
    policy::OperationPolicy,
};
use serde_json::Value;

const OP: Operation = Operation::IncidentEvidenceActivityList;
const LOGIN: &str = "019a5620-0000-7000-8000-0000000000a1";
const ACTIVITY: &str = "019a5620-0000-7000-8000-0000000000a2";
const KICK: &str = "019a5620-0000-7000-8000-0000000000a3";
type ActivityAgent = Agent<crate::tests::channel::FakeTransport, PostgresStore, SystemClock>;

#[test]
fn gpo10_postgres_activity_list_follows_sessions_and_sanctions() -> Result<(), WireError> {
    run_optional(activity)
}

async fn sql(pool: &sqlx::PgPool, text: String) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(text)))
        .await?;
    Ok(())
}

/// One login: a session, its activity successor in the same transaction, and the end.
async fn login(pool: &sqlx::PgPool, key: u8, sessions: [&str; 2]) -> Result<(), WireError> {
    let [first, second] = sessions;
    let key = format!("decode('01'||repeat('{key:02x}',32),'hex')");
    let session = |id: &str, generation: u8, fresh: &str, initial: &str| {
        format!(
            "INSERT INTO game_durability_reconnect_sessions(
                 game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                 runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                 character_lease_generation,scope_ownership_generation,current_generation,session_state,
                 fresh_replay_key,initial_fresh_replay_key)
             VALUES('{id}','{ACCOUNT}','{CHARACTER}','{WORLD}',1,'{WORLD}','{CHANNEL}',1,1794000000,1,2,1,
                    {generation},1,{fresh},{initial});"
        )
    };
    let start = session(first, 7, &key, "NULL");
    let successor = session(second, 8, "NULL", &key);
    sql(
        pool,
        format!(
            "BEGIN; SET LOCAL session_replication_role=replica;
             INSERT INTO game_durability_fresh_admission_receipts(replay_key,game_session_id,account_id,
                 character_id,world_id,channel_id,character_lease_generation,scope_ownership_generation,
                 connection_generation,transport_ref,semantic_version,operation_json,authorization_decided_at)
             VALUES({key},'{first}','{ACCOUNT}','{CHARACTER}','{WORLD}','{CHANNEL}',1,1,1,
                    decode(repeat('01',16),'hex'),1,'{{}}',1);
             COMMIT;
             BEGIN; {start} COMMIT;
             BEGIN; UPDATE game_durability_reconnect_sessions SET session_state=3
                    WHERE game_session_id='{first}'; {successor} COMMIT;
             UPDATE game_durability_reconnect_sessions SET session_state=3 WHERE game_session_id='{second}';"
        ),
    )
    .await
}

async fn refusal(agent: &mut ActivityAgent, mut request: Request) -> Result<ErrorCode, WireError> {
    refresh(&mut request, true)?;
    let response = agent.process(&request).await.map_err(code)?;
    assert!(response.result.is_none());
    Ok(response.error.ok_or("missing refusal")?.code)
}

async fn page(agent: &mut ActivityAgent, request: &mut Request) -> Result<Value, WireError> {
    refresh(request, true)?;
    let response = agent.process(request).await.map_err(code)?;
    assert_eq!(response.status, Status::Succeeded, "{:?}", response.error);
    let body = serde_json::to_value(&response.result)?;
    OP.validate_result(&body)?;
    // The page survives its own wire form: an untagged reader finds the same operation.
    let decoded: Response = serde_json::from_value(serde_json::to_value(&response)?)?;
    assert!(matches!(
        decoded.result,
        Some(OperationResult::IncidentEvidenceActivityList(_))
    ));
    Ok(body)
}

async fn activity(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let base = super::sanctions::setup(pool).await?;
    let mut agent = Agent::new(
        base.config,
        base.policy,
        base.transport,
        base.read_pool,
        base.store,
        SystemClock,
        base.signing_key,
    );
    for signer in &mut agent.policy.signers {
        signer.not_after = "2100-01-01T00:00:00Z".into();
    }
    assert!(!agent.operations().contains(OP.name()));
    agent.policy.operations.insert(
        OP.name().into(),
        OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: [OP.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
    assert!(agent.operations().contains(OP.name()));
    let mut read: Request = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-10/request.json"
    ))?;
    read.operation = OP.name().into();
    read.params["event_families"] = json!(["session_transition", "sanction_transition"]);
    read.params["page_size"] = json!(100);

    // The successor and the staff kick are simulated, so only the triggers of the evidence and
    // of the foreign keys run on these two tables.
    sql(
        pool,
        "ALTER TABLE game_durability_reconnect_sessions DISABLE TRIGGER USER;
         ALTER TABLE game_durability_reconnect_sessions ENABLE TRIGGER incident_activity_session_started;
         ALTER TABLE game_durability_reconnect_sessions ENABLE TRIGGER incident_activity_session_ended;
         ALTER TABLE game_staff_disconnects DISABLE TRIGGER USER;
         ALTER TABLE game_staff_disconnects ENABLE TRIGGER incident_activity_staff_disconnect;"
            .into(),
    )
    .await?;
    sql(
        pool,
        format!(
            "INSERT INTO incident_evidence_scopes(scope_ref,case_id,world_id,character_id,enabled)
             VALUES('{SCOPE}','{CASE}','{WORLD}','{CHARACTER}',true);
             INSERT INTO incident_evidence_assignments(scope_ref,actor_id,restricted_allowed)
             VALUES('{SCOPE}','{}',true);",
            read.actor.admin_id
        ),
    )
    .await?;

    // A case scope alone collects no activity and offers none.
    login(
        pool,
        1,
        [
            "019a5620-0000-7000-8000-0000000000b1",
            "019a5620-0000-7000-8000-0000000000b2",
        ],
    )
    .await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(pool)
            .await?;
    read.params["from"] = json!(utc(now - 2)?);
    read.params["through"] = json!(utc(now - 1)?);
    assert_eq!(
        refusal(&mut agent, read.clone()).await?,
        ErrorCode::EventFamilyDenied
    );
    sql(
        pool,
        format!(
            "INSERT INTO incident_activity_scopes(scope_ref,families,retention_hours)
             VALUES('{SCOPE}',ARRAY['session_transition','sanction_transition'],240);"
        ),
    )
    .await?;
    assert_eq!(
        refusal(&mut agent, read.clone()).await?,
        ErrorCode::EvidenceCutIncomplete
    );
    let covered: i64 = sqlx::query_scalar(
        "SELECT ceil(extract(epoch FROM covered_from))::bigint FROM incident_activity_scopes",
    )
    .fetch_one(pool)
    .await?;
    wait_db_after(pool, covered + 1).await?;
    // The case has an empty page before its first event.
    read.params["from"] = json!(utc(covered)?);
    read.params["through"] = json!(utc(covered + 1)?);
    let empty = page(&mut agent, &mut read).await?;
    assert_eq!(empty["events"], json!([]));
    assert_eq!(empty["watermark"]["source_revision"], "0");
    assert_eq!(empty["covered_from"], json!(utc(covered)?));

    login(pool, 2, [LOGIN, ACTIVITY]).await?;
    sql(
        pool,
        format!(
            "BEGIN; SET LOCAL session_replication_role=replica;
             INSERT INTO game_staff_operations(environment,operation_id,control_seq,kind,target_character_id,
                 world_id,channel_id,starts_at_ms,duration_ms,result,outcome,outcome_sha256,
                 requires_receipt,created_xact_id)
             VALUES('test','{KICK}',1,'KICK','{CHARACTER}','{WORLD}','{CHANNEL}',1,0,1,'\\x7b7d',
                 encode(sha256('\\x7b7d'),'hex'),true,pg_current_xact_id());
             COMMIT;
             INSERT INTO game_staff_disconnects VALUES('test','{KICK}','{ACTIVITY}');"
        ),
    )
    .await?;
    let stream = uuid::Uuid::now_v7().to_string();
    let start: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(pool)
        .await?;
    let mut ban = super::sanctions::command(
        Operation::SanctionBanCharacter,
        json!({"world_id": WORLD, "character_id": CHARACTER}),
        json!({"sanction_stream_id": stream, "decision_revision": 1, "effective_at_ms": start}),
    )?;
    ban.reason.as_mut().ok_or("reason")?.text = "Private ban text".into();
    sign_current(&mut ban)?;
    let banned = agent.process(&ban).await.map_err(code)?;
    assert_eq!(banned.status, Status::Succeeded, "{:?}", banned.error);
    // The writes that change neither state nor decision add nothing.
    for state in ["state", "'EXPIRED'", "'EXPIRED'"] {
        sql(
            pool,
            format!(
                "UPDATE game_platform_enforcement_streams SET state={state} WHERE sanction_stream_id='{stream}';"
            ),
        )
        .await?;
    }
    sql(pool, format!("UPDATE game_platform_enforcement_streams SET state='REVOKED',decision_revision=2 WHERE sanction_stream_id='{stream}';")).await?;

    let (from, through): (i64, i64) = sqlx::query_as(
        "SELECT floor(extract(epoch FROM min(occurred_at)))::bigint,
                floor(extract(epoch FROM max(occurred_at)))::bigint + 1 FROM incident_activity_events",
    )
    .fetch_one(pool)
    .await?;
    wait_db_after(pool, through).await?;
    read.params["from"] = json!(utc(from)?);
    read.params["through"] = json!(utc(through)?);
    let body = page(&mut agent, &mut read).await?;
    let events = body["events"].as_array().ok_or("events")?;
    let kinds: Vec<_> = events
        .iter()
        .map(|event| event["transition"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            json!({"kind": "STARTED", "session_generation": "7"}),
            json!({"kind": "ENDED"}),
            json!({"kind": "APPLIED", "sanction_kind": "staff_disconnect"}),
            json!({"kind": "APPLIED", "sanction_kind": "ban_character"}),
            json!({"kind": "EXPIRED", "sanction_kind": "ban_character"}),
            json!({"kind": "REVOKED", "sanction_kind": "ban_character"}),
        ]
    );
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event["source_revision"], json!((index + 1).to_string()));
        assert_eq!(event["redaction"], "masked");
        assert!(event.get("restricted").is_none());
    }
    assert_eq!(body["watermark"]["source_revision"], "6");
    for hidden in [LOGIN, ACTIVITY, KICK, &stream, "Private"] {
        assert!(!body.to_string().contains(hidden), "{hidden}");
    }
    // The receipt timeline keeps its own revisions.
    let receipts: i64 = sqlx::query_scalar("SELECT source_revision FROM incident_evidence_scopes")
        .fetch_one(pool)
        .await?;
    assert_eq!(receipts, 0);

    repeats(pool).await?;
    pages(&mut agent, &read, events).await?;
    disclosure(pool, &mut agent, &read, &stream).await?;
    let after = gaps(pool, &mut agent, &read, through).await?;
    refusals(pool, &mut agent, &read, from, after).await
}

/// A failed capture leaves the owner's row committed and a gap that only its window sees.
async fn gaps(
    pool: &sqlx::PgPool,
    agent: &mut ActivityAgent,
    read: &Request,
    through: i64,
) -> Result<i64, WireError> {
    let gaps = async || {
        sqlx::query_as::<_, (String, String)>(
            "SELECT family,reason FROM incident_activity_gaps ORDER BY gap_id",
        )
        .fetch_all(pool)
        .await
    };
    let gap = |family: &str, reason: &str| (format!("{family}_transition"), reason.to_owned());
    let ended = async |session: &str| {
        sqlx::query_scalar::<_, bool>(
            "SELECT session_state=3 FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid",
        )
        .bind(session)
        .fetch_one(pool)
        .await
    };
    let mut start = through;
    let mut windows = vec![];
    let logins = [
        [
            "019a5620-0000-7000-8000-0000000000d1",
            "019a5620-0000-7000-8000-0000000000d2",
        ],
        [
            "019a5620-0000-7000-8000-0000000000d3",
            "019a5620-0000-7000-8000-0000000000d4",
        ],
    ];

    // Every event is refused: a login, a logout and a sanction each lose one.
    wait_db_after(pool, start).await?;
    sql(
        pool,
        "ALTER TABLE incident_activity_events ADD CONSTRAINT refuse CHECK(false) NOT VALID;".into(),
    )
    .await?;
    login(pool, 4, logins[0]).await?;
    assert!(ended(logins[0][0]).await? && ended(logins[0][1]).await?);
    assert_eq!(
        gaps().await?,
        [gap("session", "23514"), gap("session", "23514")]
    );
    let end: i64 = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM max(lost_through)))::bigint+1 FROM incident_activity_gaps",
    )
    .fetch_one(pool)
    .await?;
    wait_db_after(pool, end).await?;
    windows.push(("session_transition", "sanction_transition", start, end));
    start = end;
    let stream = uuid::Uuid::now_v7();
    let sanction = format!(
        "INSERT INTO game_platform_enforcement_streams(sanction_stream_id,decision_revision,profile,account_id,
             character_id,state,effective_at_ms,admin_origin)
         VALUES('{stream}',1,'BAN_CHARACTER','{ACCOUNT}','{CHARACTER}','ACTIVE',1,true);"
    );
    sql(pool, sanction).await?;
    let state: String = sqlx::query_scalar(
        "SELECT state FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1",
    )
    .bind(stream)
    .fetch_one(pool)
    .await?;
    assert_eq!(state, "ACTIVE");
    assert_eq!(gaps().await?[2..], [gap("sanction", "23514")]);

    // The owner commits even when the gap cannot be written.
    sql(
        pool,
        "ALTER TABLE incident_activity_gaps ADD CONSTRAINT refuse CHECK(false) NOT VALID;".into(),
    )
    .await?;
    sql(pool, format!("UPDATE game_platform_enforcement_streams SET state='REVOKED' WHERE sanction_stream_id='{stream}';")).await?;
    assert_eq!(gaps().await?.len(), 3);
    sql(
        pool,
        "ALTER TABLE incident_activity_gaps DROP CONSTRAINT refuse;
         ALTER TABLE incident_activity_events DROP CONSTRAINT refuse;"
            .into(),
    )
    .await?;
    let end: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint+1")
            .fetch_one(pool)
            .await?;
    wait_db_after(pool, end).await?;
    windows.push(("sanction_transition", "session_transition", start, end));

    for (lost, kept, from, through) in windows {
        let mut window = read.clone();
        window.params["from"] = json!(utc(from)?);
        window.params["through"] = json!(utc(through)?);
        window.params["event_families"] = json!([lost]);
        assert_eq!(
            refusal(agent, window.clone()).await?,
            ErrorCode::EvidenceCutIncomplete,
            "{lost}"
        );
        window.params["event_families"] = json!([kept]);
        assert_eq!(page(agent, &mut window).await?["events"], json!([]));
    }
    // The history before the gap is still complete.
    assert_eq!(
        page(agent, &mut read.clone()).await?["events"]
            .as_array()
            .map(Vec::len),
        Some(6)
    );

    // A held lock costs the login 100 ms and its event, not the login.
    let mut holder = pool.begin().await?;
    sqlx::query("SELECT FROM incident_activity_heads FOR UPDATE")
        .execute(&mut *holder)
        .await?;
    tokio::time::timeout(std::time::Duration::from_secs(5), login(pool, 5, logins[1])).await??;
    holder.rollback().await?;
    assert!(ended(logins[1][1]).await?);
    assert_eq!(
        gaps().await?[3..],
        [gap("session", "55P03"), gap("session", "55P03")]
    );
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM incident_activity_events")
            .fetch_one(pool)
            .await?,
    )
}

/// A repeat of one owner fact is dropped. The same key with other facts is an error.
async fn repeats(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let record = |generation: u8| {
        format!(
            "SELECT incident_activity_record('{CHARACTER}','{WORLD}','game-session','started:{LOGIN}',
                 'session_transition','STARTED',{generation},NULL,'{LOGIN}');"
        )
    };
    sql(pool, record(7)).await?;
    assert!(sql(pool, record(8)).await.is_err());
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM incident_activity_events")
        .fetch_one(pool)
        .await?;
    assert_eq!(count, 6);
    Ok(())
}

async fn pages(
    agent: &mut ActivityAgent,
    read: &Request,
    events: &[Value],
) -> Result<(), WireError> {
    let mut next = read.clone();
    next.params["page_size"] = json!(4);
    let first = page(agent, &mut next).await?;
    assert_eq!(first["events"], json!(events[..4]));
    next.params["cursor"] = first["next_cursor"].clone();
    let second = page(agent, &mut next).await?;
    assert_eq!(second["events"], json!(events[4..]));
    assert!(second["next_cursor"].is_null());

    let mut sessions = read.clone();
    sessions.params["event_families"] = json!(["session_transition"]);
    assert_eq!(
        page(agent, &mut sessions).await?["events"],
        json!(events[..2])
    );
    // A cursor belongs to its families.
    sessions.params["page_size"] = json!(4);
    sessions.params["cursor"] = first["next_cursor"].clone();
    assert_eq!(refusal(agent, sessions).await?, ErrorCode::CursorStale);
    Ok(())
}

async fn disclosure(
    pool: &sqlx::PgPool,
    agent: &mut ActivityAgent,
    read: &Request,
    stream: &str,
) -> Result<(), WireError> {
    let mut restricted = read.clone();
    restricted.params["include_restricted"] = json!(true);
    let body = page(agent, &mut restricted).await?;
    let refs: Vec<_> = (0..6)
        .map(|index| body["events"][index]["restricted"]["source_event_ref"].clone())
        .collect();
    assert_eq!(
        refs,
        [LOGIN, ACTIVITY, KICK, stream, stream, stream].map(|id| json!(id))
    );
    let digest = body["events"][0]["restricted"]["evidence_ref"]
        .as_str()
        .ok_or("evidence reference")?;
    assert_eq!(digest.len(), 64);

    // The stored receipt holds no restricted value, and recovery restores the same signed body.
    let (families, stored): (Vec<String>, Value) = sqlx::query_as(
        "SELECT a.event_families,r.response FROM incident_evidence_read_audit a
         JOIN incident_evidence_page_receipts r USING(operation_id) WHERE a.operation_id=$1::uuid",
    )
    .bind(&restricted.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(families, ["sanction_transition", "session_transition"]);
    assert!(!stored.to_string().contains(LOGIN));
    sqlx::query(
        "UPDATE admin_result_delivery SET retry_at=CASE WHEN request_id=$1::uuid
             THEN '-infinity'::timestamptz ELSE clock_timestamp()+interval '1 hour' END
         WHERE retry_at<>'infinity'",
    )
    .bind(&restricted.request_id)
    .execute(pool)
    .await?;
    agent.reconcile().await.map_err(code)?;
    let calls = agent.transport.calls.lock().map_err(|_| "transport log")?;
    let delivered: Vec<_> = calls
        .iter()
        .filter(|(route, _)| route == "results")
        .map(|(_, body)| &body["result"])
        .collect();
    assert_eq!(delivered, [&body]);
    Ok(())
}

async fn refusals(
    pool: &sqlx::PgPool,
    agent: &mut ActivityAgent,
    read: &Request,
    from: i64,
    recorded: i64,
) -> Result<(), WireError> {
    for (member, value, expected) in [
        (
            "event_families",
            json!(["case_linked_game_receipt"]),
            ErrorCode::EventFamilyDenied,
        ),
        (
            "event_families",
            json!(["session_transition", "session_transition"]),
            ErrorCode::EventFamilyDenied,
        ),
        (
            "subject_type",
            json!("account"),
            ErrorCode::CaseScopeRequired,
        ),
        ("case_id", json!(SCOPE), ErrorCode::CaseScopeRequired),
        (
            "from",
            json!(utc(from - 3 * 86_400)?),
            ErrorCode::EvidenceCutIncomplete,
        ),
    ] {
        let mut request = read.clone();
        request.params[member] = value;
        assert_eq!(refusal(agent, request).await?, expected, "{member}");
    }

    // The window ends at the retention the scope sets, not at a fixed one.
    sql(
        pool,
        "UPDATE incident_activity_scopes SET retention_hours=1;".into(),
    )
    .await?;
    let mut old = read.clone();
    old.params["from"] = json!(utc(from - 7200)?);
    assert_eq!(
        refusal(agent, old).await?,
        ErrorCode::WindowOutsideRetention
    );

    // A new policy revision ends every cursor. A removed family is refused, and an added one is
    // covered only from now on.
    let mut first = read.clone();
    first.params["page_size"] = json!(1);
    let cursor = page(agent, &mut first).await?["next_cursor"].clone();
    sql(
        pool,
        "UPDATE incident_activity_scopes SET families=ARRAY['session_transition'];".into(),
    )
    .await?;
    assert_eq!(
        refusal(agent, read.clone()).await?,
        ErrorCode::EventFamilyDenied
    );
    first.params["event_families"] = json!(["session_transition"]);
    first.params["cursor"] = cursor;
    assert_eq!(refusal(agent, first).await?, ErrorCode::CursorStale);
    sql(
        pool,
        "UPDATE incident_activity_scopes SET families=ARRAY['session_transition','sanction_transition'];".into(),
    )
    .await?;
    assert_eq!(
        refusal(agent, read.clone()).await?,
        ErrorCode::EvidenceCutIncomplete
    );

    // A disabled case scope stops the collection.
    sql(
        pool,
        "UPDATE incident_evidence_scopes SET enabled=false;".into(),
    )
    .await?;
    login(
        pool,
        3,
        [
            "019a5620-0000-7000-8000-0000000000c1",
            "019a5620-0000-7000-8000-0000000000c2",
        ],
    )
    .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM incident_activity_events")
        .fetch_one(pool)
        .await?;
    assert_eq!(count, recorded);
    Ok(())
}
