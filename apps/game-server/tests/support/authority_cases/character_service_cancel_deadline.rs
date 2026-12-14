//! A retained schedule and a pending cancel meet at the first worker poll after restore.
use super::*;
use native_admission_source::{
    character_commands::{CommandDescriptor, Decision, Input, PendingDeletionCancel},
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
                        let database = Database::create(admin, "cancel_deadline").await?;
                        let result = exercise(&database).await;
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

async fn exercise(database: &Database) -> TestResult {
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
        fields["expires_at_source"] = json!((issued + 300).to_string());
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

    let deadline: i64 = sqlx::query_scalar(
        "SELECT effective_at FROM game_character_service_deletions WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    let cancel_raw = service_intent(
        include_str!("../../../../../docs/contracts/fixtures/character-services-v2/cancel.json"),
        72,
        2,
        deadline - 1,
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
    sqlx::query("UPDATE cancel_deadline_clock SET value=$1")
        .bind(deadline)
        .execute(&pool)
        .await?;

    // After restore an expired cancel stays undecided, so it still holds the schedule.
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    let scanned_at = root
        .character_service_scan_time()
        .await
        .map_err(|error| format!("{error:?}"))?
        .ok_or("the due deletion must give the sweep a cutoff")?;
    let expired = PendingDeletionCancel {
        account_id: account.clone(),
        character_id: character.clone(),
        deletion_operation_id: schedule.clone(),
        expected_character_revision: revision,
        issued_at: (deadline - 1).try_into()?,
        expires_at: deadline.try_into()?,
    };
    let finalized = root
        .finalize_character_service_deletion(&authority, &node, scanned_at, &[expired])
        .await
        .map_err(|error| format!("{error:?}"))?;
    let held: (i16, Option<i64>, bool) = sqlx::query_as(
        "SELECT r.lifecycle,d.finalized_at,EXISTS (
             SELECT 1 FROM game_character_service_changes c
             WHERE c.character_id=r.character_id AND c.purpose='FINALIZE'
         ) FROM game_character_roots r JOIN game_character_service_deletions d USING (character_id)
         WHERE r.character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert_eq!((finalized, held), (false, (3, None, false)));
    eprintln!("PG_ASSERT restored deadline: expired pending cancel holds finalization");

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
        loop {
            let (socket, _) = listener.accept().await?;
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
                    json!({"contract_version":2,"pending":[{"command":CANCEL,"operation_id":cancel_id,"source_revision":"72"}]})
                }
                "ReadCharacterCommandIntentV2" => {
                    assert_eq!(body["operation_id"], cancel_id);
                    read_cancel = true;
                    send_response(&mut stream, "200 OK", &cancel_raw).await?;
                    continue;
                }
                "ReadAccountSecurityV1" => {
                    assert_eq!(body["account_id"], account);
                    json!({"version":1,"operation":operation,"result":"observed","source_authority":"platform",
                        "source_revision":"1000","decision_identity":"1000","source_observed_at":deadline.to_string(),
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
    eprintln!("PG_ASSERT restored deadline: cancel accepted, lifecycle ACTIVE, schedule cleared");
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
