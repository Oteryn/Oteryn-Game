//! A retained schedule and a pending cancel meet at the first worker poll after restore.
use super::*;
use native_admission_source::{
    character_services_v2::MAX_INTENT_TTL_SECONDS,
    character_commands::{CommandDescriptor, Decision, Input},
    character_services_v2::CharacterCommandIntentV2,
    descriptor::ProducerDescriptor,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const SOURCE: &str = "oteryn:character-authority:primary";
const CANCEL: &str = "CancelCharacterDeletion";

#[test]
fn character_service_worker_honors_pending_cancel_at_restored_deadline() -> TestResult {
    run("cancel_deadline", Scenario::Pending)
}

#[test]
fn character_service_worker_retains_cancel_already_expired_at_restore() -> TestResult {
    run("restored_expired_cancel", Scenario::Expired)
}

#[test]
fn character_service_worker_waits_for_in_flight_cancel() -> TestResult {
    run("cancel_in_flight", Scenario::InFlight)
}

#[test]
fn character_service_worker_finalizes_599_of_600_due_schedules() -> TestResult {
    run("deletion_backlog", Scenario::Backlog)
}

#[test]
fn character_restore_keeps_authority_closed_on_reopen_notice_failure() -> TestResult {
    run("restore_notice", Scenario::RestoreNotice)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Pending,
    Expired,
    InFlight,
    Backlog,
    RestoreNotice,
}

fn run(label: &'static str, scenario: Scenario) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async move {
                        let database = Database::create(admin, label).await?;
                        let result = exercise(&database, scenario).await;
                        let cleanup = database.cleanup().await;
                        result?;
                        cleanup
                    })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "cancel deadline test thread panicked")?
        .map_err(Into::into)
}

async fn exercise(database: &Database, scenario: Scenario) -> TestResult {
    let root = DurabilityRoot::connect_test_runtime(&database.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&database.url).await?;
    let retained = tempfile::tempdir_in(fence_parent())?;
    let recovery = CharacterRecoveryStore::open(retained.path(), "character-primary", "game-ops")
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
    if scenario == Scenario::RestoreNotice {
        drop(authority);
        let issued_at = seal.record().issued_at + 1;
        drop(seal);
        return exercise_restore_notice(&root, &pool, &recovery, issued_at).await;
    }
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    assign_world(&pool, &root, &node, 90, 95).await?;
    configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"]).await?;
    allow(&root, &node, 31).await?;
    let created = root
        .bootstrap_character(&authority, &node, &intent(21, 31, 1)?)
        .await
        .map_err(|error| format!("{error:?}"))?;
    let character = uuid(*created.character_id.as_bytes());
    let account = uuid(id(31));
    sqlx::query("INSERT INTO game_character_progression_state SELECT character_id,1,50,1000,profile_revision,ruleset_revision,content_revision,'simulation-1','evidence-1','declaration-1','policy-1','reward-1' FROM game_character_roots WHERE character_id=$1::uuid")
        .bind(&character).execute(&pool).await?;
    let now = now_secs()?;
    observe_account(&root, &node, 31, true, now).await?;
    sqlx::raw_sql(
        "CREATE TABLE cancel_deadline_clock(value bigint NOT NULL);
         GRANT SELECT ON cancel_deadline_clock TO oteryn_game_runtime;
         CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS bigint
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM cancel_deadline_clock';
         CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS bigint
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM cancel_deadline_clock';",
    ).execute(&pool).await?;
    sqlx::query("INSERT INTO cancel_deadline_clock VALUES($1)")
        .bind(now)
        .execute(&pool)
        .await?;
    let service_intent = |fixture: &str,
                          number: u8,
                          revision: u64,
                          issued: i64,
                          schedule: Option<&str>|
     -> TestResult<Vec<u8>> {
        // Preserve the wire's canonical field order by using the v2 encoder.
        let mut fields: Value = serde_json::from_str(fixture)?;
        fields["operation_id"] = json!(uuid(id(number)));
        fields["source_revision"] = json!(number.to_string());
        fields["character_id"] = json!(character);
        fields["account_id"] = json!(account);
        fields["expected_character_revision"] = json!(revision.to_string());
        fields["issued_at_source"] = json!(issued.to_string());
        fields["expires_at_source"] = json!((issued as u64 + MAX_INTENT_TTL_SECONDS).to_string());
        if let Some(schedule) = schedule {
            fields["deletion_operation_id"] = json!(schedule);
        }
        Ok(CharacterCommandIntentV2::from_fields(
            [
                "contract_version",
                "command",
                "variant",
                "issuer_authority",
                "issuer_decision_id",
                "source_revision",
                "operation_id",
                "character_id",
                "account_id",
                "expected_character_revision",
                "deletion_operation_id",
                "issued_at_source",
                "expires_at_source",
                "audience",
            ]
            .into_iter()
            .filter_map(|key| fields.get(key).map(|value| (key.into(), value.clone())))
            .collect(),
        )?
        .encode()?)
    };
    let schedule = uuid(id(71));
    let schedule_raw = service_intent(
        include_str!("../../../../../docs/contracts/fixtures/character-services-v2/schedule.json"),
        71,
        1,
        now,
        None,
    )?;
    let decision = root
        .decide_character_service(
            &authority,
            &node,
            SOURCE,
            ("ScheduleCharacterDeletion", &schedule, 71),
            Input::Intent(&schedule_raw),
        )
        .await;
    assert!(
        matches!(&decision, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
        "{decision:?}"
    );

    // Keep the test deadline near the real S2 evidence clock while preserving
    // the schedule's grace interval. The worker clock advances independently.
    sqlx::query("UPDATE game_character_service_deletions
                 SET scheduled_at=scheduled_at- (effective_at-$2),effective_at=$2
                 WHERE character_id=$1::uuid")
        .bind(&character).bind(now+1).execute(&pool).await?;
    let deadline: i64 = sqlx::query_scalar(
        "SELECT effective_at FROM game_character_service_deletions WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    let issued_at = if scenario == Scenario::Backlog { deadline } else { deadline - 1 };
    let cancel_raw = service_intent(
        include_str!("../../../../../docs/contracts/fixtures/character-services-v2/cancel.json"),
        72,
        2,
        issued_at,
        Some(&schedule),
    )?;
    let cancel_id = uuid(id(72));
    drop(authority);
    let issued_at = seal.record().issued_at + 1;
    drop(seal);
    let transition = recovery
        .begin_recovery(1, id(81), issued_at)
        .map_err(|error| format!("{error:?}"))?;
    let recovery_writer = DurabilityRoot::connect_test_runtime(&database.url)?;
    assert!(recovery_writer.maintain_ready_once().await?);
    recovery_writer
        .reconcile_character_recovery(&transition)
        .await
        .map_err(|error| format!("{error:?}"))?;
    drop(transition);
    let seal = recovery
        .seal_current()
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(seal.record().recovery_generation, 2);
    let authority = root
        .open_character_authority(&seal)
        .await
        .map_err(|error| format!("{error:?}"))?;
    if scenario == Scenario::Backlog {
        seed_restored_backlog(&pool, &character).await?;
    }
    let worker_now = deadline + match scenario {
        Scenario::InFlight | Scenario::Backlog => 1,
        Scenario::Expired => MAX_INTENT_TTL_SECONDS as i64,
        _ => 0,
    };
    sqlx::query("UPDATE cancel_deadline_clock SET value=$1")
        .bind(worker_now)
        .execute(&pool)
        .await?;

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = ("127.0.0.1".into(), listener.local_addr()?.port());
    let server = rcgen::generate_simple_self_signed(vec!["source.test".into()])?;
    let cert = server.cert.der().clone();
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.clone()],
        PrivatePkcs8KeyDer::from(server.signing_key.serialize_der()).into(),
    )?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let client = || -> TestResult<_> {
        Ok((
            vec![CertificateDer::from(
                include_bytes!("../spell-save-tls-fixture/client.der").to_vec(),
            )],
            PrivateKeyDer::try_from(
                include_bytes!("../spell-save-tls-fixture/client-key.der").to_vec(),
            )?,
        ))
    };
    let (chain, key) = client()?;
    let descriptor = CommandDescriptor::new(
        endpoint.clone(),
        "source.test".into(),
        vec![cert.clone()],
        chain,
        key,
        &[],
    )?;
    let (chain, key) = client()?;
    let evidence =
        gameplay_transport::fresh_evidence::FreshEvidenceSource::new(ProducerDescriptor::new(
            "platform".into(),
            endpoint,
            "source.test".into(),
            "source.test".into(),
            vec![cert],
            chain,
            key,
        )?);
    let stop = oteryn_foundation::CancellationToken::new();
    let serving = production_server::node::serve::character_commands_loop(
        &root,
        &authority,
        &node,
        &evidence,
        Some((
            descriptor,
            SOURCE.into(),
            Default::default(),
            true,
            false,
            false,
            None,
        )),
        &stop,
    );
    let peer = async {
        let mut read_cancel = false;
        let mut receipt = None;
        let mut v2_polls = 0;
        loop {
            let (socket, _) = listener.accept().await?;
            socket.set_nodelay(true)?;
            let mut stream = acceptor.accept(socket).await?;
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") && head.len() < 4096 {
                head.push(stream.read_u8().await?);
            }
            let length: usize = std::str::from_utf8(&head)?
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .ok_or("request length")?
                .parse()?;
            if length > 4096 {
                return Err("fixture request oversized".into());
            }
            let mut raw = vec![0; length];
            stream.read_exact(&mut raw).await?;
            let body: Value = serde_json::from_slice(&raw)?;
            let operation = body["operation"].as_str().ok_or("request operation")?;
            let response = match operation {
                "ListPendingCharacterCommandsV1" => json!({"contract_version":1,"pending":[]}),
                "ListPendingCharacterCommandsV2" if read_cancel => break,
                "ListPendingCharacterCommandsV2" => {
                    v2_polls += 1;
                    if scenario == Scenario::Backlog && v2_polls > 1 {
                        if v2_polls == 2 {
                            sqlx::query("UPDATE cancel_deadline_clock SET value=$1")
                                .bind(deadline + MAX_INTENT_TTL_SECONDS as i64).execute(&pool).await?;
                        }
                        let count: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_character_service_deletions WHERE finalized_at IS NOT NULL",
                        ).fetch_one(&pool).await?;
                        if count == 599 || v2_polls == 22 {
                            assert_eq!(count, 599, "a pending cancel and a large command backlog must leave all 599 others finalized");
                            break;
                        }
                        let after: usize = body["after_source_revision"].as_str().ok_or("cursor")?.parse()?;
                        let pending: Vec<_> = ((after + 1)..=600.min(after + 32))
                            .map(|n| json!({"command":"TransferCharacterWorld","operation_id":format!("01020304-0506-7008-800a-{n:012x}"),"source_revision":n.to_string()}))
                            .collect();
                        json!({"contract_version":2,"pending":pending})
                    } else if scenario == Scenario::InFlight && v2_polls == 1 {
                        // Platform has stamped the cancel but its insertion is not visible yet.
                        json!({"contract_version":2,"pending":[]})
                    } else {
                        json!({"contract_version":2,"pending":[{"command":CANCEL,"operation_id":cancel_id,"source_revision":"72"}]})
                    }
                }
                "ReadCharacterCommandIntentV2" => {
                    assert_eq!(body["operation_id"], cancel_id);
                    read_cancel = scenario != Scenario::Backlog;
                    send_response(&mut stream, "200 OK", &cancel_raw).await?;
                    continue;
                }
                "ReadAccountSecurityV1" if scenario == Scenario::Backlog => {
                    // Game sees the timely intent while account security is unavailable.
                    send_response(&mut stream, "404 Not Found", b"").await?;
                    continue;
                }
                "ReadAccountSecurityV1" => {
                    assert_eq!(body["account_id"], account);
                    let observed_at = if scenario == Scenario::Expired { worker_now } else { now };
                    json!({"version":1,"operation":operation,"result":"observed","source_authority":"platform",
                        "source_revision":"1000","decision_identity":"1000","source_observed_at":observed_at.to_string(),
                        "clock_uncertainty_seconds":"0","account_id":account,"purpose":"platform_security",
                        "scope":"fresh_admission","allowed":true,"minimum_valid_generation":"1"})
                }
                "PublishCharacterCommandReceiptV2" => {
                    receipt = Some(body);
                    json!({"contract_version":2,"result":"accepted"})
                }
                _ => {
                    send_response(&mut stream, "404 Not Found", b"").await?;
                    continue;
                }
            };
            send_response(&mut stream, "200 OK", &serde_json::to_vec(&response)?).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(receipt)
    };
    let receipt = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::select! {
            receipt = peer => receipt,
            () = serving => Err("command worker exited before the next v2 poll".into()),
        }
    })
    .await
    .map_err(|_| "command worker timed out before the next v2 poll")??;
    if scenario == Scenario::Backlog {
        let pending: (String, i64) = sqlx::query_as(
            "SELECT character_id::text,pending_cancel_issued_at
             FROM game_character_service_deletions WHERE finalized_at IS NULL",
        ).fetch_one(&pool).await?;
        assert_eq!(pending, (character, deadline));
        eprintln!("PG_ASSERT 600 restored due schedules, 599 finalized and the held character remains pending");
        return Ok(());
    }
    let state: (i16, String) = sqlx::query_as("SELECT lifecycle,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid")
        .bind(&character).fetch_one(&pool).await?;
    assert_eq!(
        state,
        (1, "3".to_owned()),
        "pending cancel lost at the restored deadline, published={receipt:?}"
    );
    let receipt = receipt.ok_or("cancel committed without publishing a receipt")?;
    assert_eq!(receipt["operation_id"], cancel_id);
    assert_eq!(receipt["result_code"], "CHAR_CMD_OK");
    assert_eq!(receipt["outcome"], "COMMITTED");
    assert_eq!(receipt["recovery_generation"], "2");
    assert_eq!(receipt["lifecycle"], "ACTIVE");
    let schedule_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_character_service_deletions WHERE character_id=$1::uuid)",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert!(!schedule_exists);
    eprintln!("PG_ASSERT restored deadline and in-flight cancel: cancel accepted, lifecycle ACTIVE, schedule cleared");
    Ok(())
}

async fn seed_restored_backlog(
    pool: &sqlx::PgPool,
    character: &str,
) -> TestResult {
    // Materialize retained rows with the same root/progression revisions as the
    // genuine schedule. Production finalization and all its triggers stay active.
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO game_character_account_guards(account_id)
                 SELECT ('fe020304-0506-7008-800a-'||lpad(n::text,12,'0'))::uuid
                 FROM generate_series(1,599) n")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
                 profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
                 SELECT ('ff020304-0506-7008-800a-'||lpad(n::text,12,'0'))::uuid,
                   ('fe020304-0506-7008-800a-'||lpad(n::text,12,'0'))::uuid,
                   world_id,1,1,profile_revision,ruleset_revision,content_revision,starter_template_revision,
                   'Backlog '||chr(65+n/26)||chr(65+n%26),sex,creation_vocation
                 FROM game_character_roots CROSS JOIN generate_series(1,599) n WHERE character_id=$1::uuid")
        .bind(character).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_progression_state
                 SELECT r.character_id,1,s.level,s.total_experience,s.profile_revision,s.ruleset_revision,
                   s.content_revision,s.simulation_revision,s.evidence_revision,s.declaration_revision,s.policy_revision,s.reward_revision
                 FROM game_character_progression_state s CROSS JOIN game_character_roots r
                 WHERE s.character_id=$1::uuid AND r.character_id<>s.character_id")
        .bind(character).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_service_receipts(operation_id,command,variant,source_revision,intent,receipt,result_code,recovery_generation,decided_at)
                 SELECT r.character_id,original.command,original.variant,1000+row_number() OVER(ORDER BY r.character_id),
                   convert_to(jsonb_set(convert_from(original.intent,'UTF8')::jsonb,'{character_id}',to_jsonb(r.character_id))::text,'UTF8'),
                   original.receipt,original.result_code,original.recovery_generation,original.decided_at
                 FROM game_character_roots r CROSS JOIN game_character_service_receipts original
                 WHERE r.character_id<>$1::uuid AND original.command='ScheduleCharacterDeletion'")
        .bind(character).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_service_deletions(character_id,account_id,operation_id,scheduled_at,effective_at)
                 SELECT r.character_id,r.account_id,r.character_id,d.scheduled_at,d.effective_at
                 FROM game_character_roots r CROSS JOIN game_character_service_deletions d
                 WHERE d.character_id=$1::uuid AND r.character_id<>d.character_id")
        .bind(character).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_service_changes(character_id,operation_id,purpose,old_revision,new_revision,
                   old_name,new_name,old_lifecycle,new_lifecycle,occurred_at)
                 SELECT r.character_id,d.operation_id,'SCHEDULE',1,2,r.name,r.name,1,3,game_character_service_now()
                 FROM game_character_roots r JOIN game_character_service_deletions d USING(character_id)
                 WHERE r.character_id<>$1::uuid").bind(character).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_character_roots SET lifecycle=3,character_revision=2 WHERE character_id<>$1::uuid")
        .bind(character).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn exercise_restore_notice(
    root: &DurabilityRoot,
    pool: &sqlx::PgPool,
    recovery: &CharacterRecoveryStore,
    issued_at: u64,
) -> TestResult {
    use native_admission_source::restore_notice::{Ack, NotDelivered, Report, RestoreNotice};

    let event = id(81);
    let transition = recovery.begin_recovery(1, event, issued_at).map_err(|e| format!("{e:?}"))?;
    let notice = RestoreNotice {
        source_authority: SOURCE.into(),
        restore_event_id: event,
        restored_generation: 1,
        new_recovery_generation: 2,
        restore_point: 100,
        backup_label: "retained".into(),
    };
    let failed = root.reconcile_character_restore(transition, &notice, async {
        // The successor is admitted, but Platform has not acknowledged reopening.
        Report { result: Err(NotDelivered::Unavailable), attempts: 1 }
    }).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(failed.result, Err(NotDelivered::Unavailable));
    {
        let seal = recovery.seal_current().map_err(|e| format!("{e:?}"))?;
        assert_eq!(seal.record().recovery_generation, 2);
        assert!(root.open_character_authority(&seal).await.is_err(),
            "a failed reopen notice must prevent the restored authority from opening");
    }
    let transition = recovery.begin_recovery(1, event, issued_at).map_err(|e| format!("{e:?}"))?;
    let stored: (String, bool) = sqlx::query_as(
        "SELECT notice,platform_recorded FROM game_character_restore_notices WHERE recovery_generation=2",
    ).fetch_one(pool).await?;
    assert_eq!(stored, (native_admission_source::restore_notice::encode(&notice)?, false));
    let reopened = Ack::Reconciling { reopened: 1, outstanding: 1 };
    let report = root.reconcile_character_restore(transition, &notice, async {
        Report { result: Ok(reopened), attempts: 1 }
    }).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(report.result, Ok(reopened));
    let seal = recovery.seal_current().map_err(|e| format!("{e:?}"))?;
    root.open_character_authority(&seal).await.map_err(|e| format!("{e:?}"))?;
    eprintln!("PG_ASSERT restore notice failure fences authority until Platform records the reopened operation");
    Ok(())
}

async fn send_response(
    stream: &mut (impl AsyncWriteExt + Unpin),
    status: &str,
    body: &[u8],
) -> std::io::Result<()> {
    stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}
