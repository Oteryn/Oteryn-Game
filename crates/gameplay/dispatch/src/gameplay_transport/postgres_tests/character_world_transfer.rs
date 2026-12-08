use super::fixture::{Harness, debug, id};
use super::{TestResult, fresh_fixture::fresh::Source};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::fresh_admission_composition::FreshAdmissionSubject;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignmentWriter,
};
use crate::foundation::{
    ChannelId, CharacterId, RuntimeScopeRefV1, WorldId,
    admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
        AdmissionAuthorityPublicationV1,
    },
};
use crate::native_admission_source::{
    character_commands::{Decision, Input, Key},
    character_services_v2::PublishCharacterCommandReceiptV2,
    transfer_placement::WorldTransferReceiptEvidence as Evidence,
};
use serde_json::{Value, json};

const COMMAND: &str = "TransferCharacterWorld";

#[test]
fn standard_world_transfer_is_unsupported_without_mutating_character() -> TestResult {
    run("move", "CHAR_CMD_UNSUPPORTED")
}

#[test]
fn paid_world_transfer_receipt_reconciliation_fences_conflicts_expiry_and_restore() -> TestResult {
    run("paid-receipt", "CHAR_CMD_OK")
}

#[test]
fn standard_world_transfer_gate_precedes_each_obligation_without_mutating_character() -> TestResult
{
    for case in [
        "ban",
        "bid",
        "coin_market",
        "guild_leader",
        "guild_member",
        "house",
        "market",
        "session",
    ] {
        run(case, "CHAR_CMD_UNSUPPORTED")?;
    }
    Ok(())
}

fn run(case: &'static str, expected: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::journal_watchdog::run("character-world-transfer", move |stage| {
        super::fixture::run(async move |admin| {
            let h = Harness::create_with_admission_seed(
                admin,
                "character_world_transfer",
                true,
                case == "session",
            )
            .await?;
            stage.set(case);
            let result = exercise(&h, case, expected).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })
}

async fn exercise(h: &Harness, case: &str, expected: &str) -> TestResult {
    let needs_fresh_admission = matches!(case, "move" | "paid-receipt");
    let now: i64 = sqlx::query_scalar("SELECT game_character_service_now()")
        .fetch_one(&h.pool)
        .await?;
    let _clock = super::preadmission_fixtures::FrozenAdmissionClock::install(h, now).await?;
    sqlx::raw_sql(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';
         CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';",
    )
    .execute(&h.pool)
    .await?;

    let source =
        super::house_transfer_fixtures::RecoverySource::start_at(h, Some(now as u64)).await?;
    let (account, character, from, revision): (String, String, String, String) = sqlx::query_as(
        "SELECT account_id::text,character_id::text,world_id::text,character_revision::text
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let target = operation(80);
    let hardcore = operation(81);
    let closed = operation(82);
    let other_open = operation(84);
    if case != "session" {
        publish_world(h, now, id(42), id(43), 2, true, None).await?;
    }
    publish_world(h, now, operation_bytes(80), id(43), 1, true, Some(80)).await?;
    if case == "move" {
        publish_world(h, now, operation_bytes(81), id(43), 3, true, Some(81)).await?;
        publish_world(h, now, operation_bytes(82), id(43), 2, false, Some(82)).await?;
        publish_world(h, now, operation_bytes(84), id(43), 2, true, Some(84)).await?;
    }

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    if case == "ban" {
        deny_account(h, &account, now).await?;
    } else if needs_fresh_admission {
        source
            .evidence
            .refresh_fresh_admission(&h.root, &h.node, &account, "house-fresh")
            .await
            .map_err(debug)?;
        let subject = FreshAdmissionSubject {
            account_id: account.clone(),
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            world_id: WorldId::decode(&id(42)).map_err(debug)?,
            channel_id: ChannelId::decode(&id(43)).map_err(debug)?,
            signing_key_id: "house-fresh".into(),
        };
        h.root
            .publish_fresh_admission_sources(&authority, &h.node, &subject, now)
            .await
            .map_err(debug)?;
    } else {
        source
            .evidence
            .refresh_account(&h.root, &h.node, &account)
            .await
            .map_err(debug)?;
        seed_obligation(h, case, (&account, &character, &from), now).await?;
    }

    super::journal_inventory::runtime_role(&h.root).await?;
    let decide = Transfer {
        h,
        authority: &authority,
        now,
        account: &account,
        character: &character,
    };
    if case == "paid-receipt" {
        let binding = (from.as_str(), target.as_str(), revision.as_str());
        let predecessor = seal.record().recovery_generation;
        let (commit, rejection) = check_paid_receipts(&decide, binding, predecessor).await?;
        let issued_at = seal.record().issued_at.checked_add(1).ok_or("issued at")?.max(u64::try_from(now)?);
        let lost = Transfer { now: now - 300, ..decide }.intent(7, binding);
        let live = decide.intent(8, binding);
        drop(authority);
        drop(seal);
        let transition = h
            .recovery
            .begin_recovery(predecessor, id(181), issued_at)
            .map_err(debug)?;
        // Recovery admission is provisioned by Game operations. Keep the
        // original holder under the runtime role for the receipt checks.
        let recovery_writer = h.independent_root()?;
        assert!(recovery_writer.maintain_ready_once().await?);
        recovery_writer.reconcile_character_recovery(&transition).await.map_err(debug)?;
        drop(recovery_writer);
        drop(transition);
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let recovered = Transfer { h, authority: &authority, now, account: &account, character: &character };
        assert_eq!(recovered.reconcile(5, &commit).await, Evidence::IssuedUnknown);
        assert_eq!(recovered.reconcile(6, &rejection).await, Evidence::IssuedUnknown);
        for (n, intent) in [(5, commit.as_str()), (6, rejection.as_str())] {
            let evidence = recovered.reconcile_with_recovery(n, intent, true).await;
            assert!(matches!(evidence, Evidence::Recovered(_)), "{evidence:?}");
            assert_eq!(recovered.reconcile_with_recovery(n, intent, true).await, evidence);
        }
        assert_eq!(recovered.reconcile_with_recovery(8, &live, true).await, Evidence::IssuedUnknown);
        assert_eq!(recovered.reconcile(7, &lost).await, Evidence::IssuedUnknown);
        let before_close = recovered.snapshot().await?;
        let closed = recovered.reconcile_with_recovery(7, &lost, true).await;
        let Evidence::Rejected { receipt, result_code } = &closed else {
            return Err(format!("expected an expired recovery receipt, got {closed:?}").into());
        };
        assert_eq!(result_code, "CHAR_CMD_INTENT_EXPIRED");
        let receipt: Value = serde_json::from_slice(receipt)?;
        assert_eq!(receipt["recovery_generation"], seal.record().recovery_generation.to_string());
        assert_eq!(recovered.reconcile(7, &lost).await, closed);
        assert_eq!(recovered.send(7, binding).await?, Decision::Conflict);
        assert_eq!(recovered.snapshot().await?, before_close);
        eprintln!("PG_EXECUTED paid_world_transfer_receipt_reconciliation_fences_conflicts_expiry_and_restore");
        return Ok(());
    }
    if expected != "CHAR_CMD_OK" {
        return decide
            .refused(1, (&from, &target, &revision), expected)
            .await;
    }

    for (n, to, code) in [
        (1, from.as_str(), "CHAR_CMD_INTENT_INVALID"),
        (2, operation(83).as_str(), "CHAR_CMD_WORLD_NOT_ACCEPTED"),
        (3, closed.as_str(), "CHAR_CMD_WORLD_NOT_ACCEPTED"),
        (4, hardcore.as_str(), "CHAR_CMD_WORLD_NOT_ACCEPTED"),
    ] {
        decide.refused(n, (&from, to, &revision), code).await?;
    }
    let before = decide.snapshot().await?;
    let character_id = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let original = h
        .root
        .read_current_character(&authority, character_id)
        .await
        .map_err(debug)?;
    let binding = (from.as_str(), target.as_str(), revision.as_str());
    let first = decide.send(5, binding).await?;
    let Decision::Publish {
        result_code,
        receipt,
    } = &first
    else {
        return Err(format!("transfer did not publish: {first:?}").into());
    };
    assert_eq!(result_code, "CHAR_CMD_OK");
    let receipt: Value = serde_json::from_slice(receipt)?;
    assert_eq!(receipt["from_world_id"], from);
    assert_eq!(receipt["world_id"], target);
    let next = (revision.parse::<u64>()? + 1).to_string();
    assert_eq!(receipt["character_revision"], next);

    let after = decide.snapshot().await?;
    assert_eq!(after["root"]["world_id"], target);
    assert_eq!(after["root"]["account_id"], account);
    assert_eq!(after["root"]["name"], before["root"]["name"]);
    assert_eq!(
        after["progression"]["character_revision"],
        json!(next.parse::<u64>()?)
    );
    assert_eq!(
        after["progression"]["total_experience"],
        before["progression"]["total_experience"]
    );
    assert_eq!(after["guard"]["world_id"], target);
    assert_eq!(
        after["guard"]["lease_generation"].as_u64(),
        before["guard"]["lease_generation"]
            .as_u64()
            .map(|old| old + 1),
    );
    assert_eq!(after["publications"]["service_world"], target);
    assert_ne!(
        after["publications"]["lcfa"],
        before["publications"]["lcfa"]
    );
    assert_eq!(
        after["changed_at"],
        receipt["decided_at"]
            .as_str()
            .ok_or("time")?
            .parse::<i64>()?
    );

    let reopened = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let current = h
        .root
        .read_current_character(&reopened, character_id)
        .await
        .map_err(debug)?;
    assert_eq!(current.world_id.as_bytes(), &operation_bytes(80));
    assert_eq!(current.payload, original.payload);
    let mut decide = Transfer {
        authority: &reopened,
        ..decide
    };
    assert_eq!(decide.send(5, binding).await?, first);
    assert_eq!(
        decide.send(5, (&from, &hardcore, &revision)).await?,
        Decision::Conflict
    );
    assert_eq!(decide.snapshot().await?, after);
    decide
        .refused(
            6,
            (&target, &other_open, &revision),
            "CHAR_CMD_STALE_PRECONDITION",
        )
        .await?;
    decide
        .refused(
            7,
            (&from, &other_open, &next),
            "CHAR_CMD_STALE_PRECONDITION",
        )
        .await?;
    decide
        .refused(
            8,
            (&target, &from, &next),
            "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE",
        )
        .await?;
    let six_months: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM ((to_timestamp($1::bigint) AT TIME ZONE 'UTC') + interval '6 months'))::bigint",
    )
    .bind(now)
    .fetch_one(&h.pool)
    .await?;
    for (n, at) in [(9, six_months - 1), (10, six_months)] {
        sqlx::query("UPDATE preadm_clock.instant SET value=$1")
            .bind(at)
            .execute(&h.pool)
            .await?;
        super::HOST_NOW.set(Some(at));
        source
            .clock
            .store(at as u64, std::sync::atomic::Ordering::SeqCst);
        source
            .evidence
            .refresh_account(&h.root, &h.node, &account)
            .await
            .map_err(debug)?;
        decide.now = at;
        let reverse = (&*target, &*from, &*next);
        if n == 9 {
            decide
                .refused(n, reverse, "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE")
                .await?;
        } else {
            assert!(
                matches!(decide.send(n, reverse).await?, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK")
            );
            assert_eq!(decide.snapshot().await?["root"]["world_id"], from);
        }
    }
    Ok(())
}

struct Transfer<'a, 'f, 's> {
    h: &'a Harness,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    now: i64,
    account: &'a str,
    character: &'a str,
}

async fn check_paid_receipts(
    transfer: &Transfer<'_, '_, '_>,
    binding: (&str, &str, &str),
    generation: u64,
) -> TestResult<(String, String)> {
    let before = transfer.snapshot().await?;
    let commit = transfer.intent(5, binding);
    assert_eq!(transfer.reconcile(5, &commit).await, Evidence::IssuedUnknown);
    assert_eq!(transfer.reconcile(5, "{}").await, Evidence::NotIssued);
    assert_eq!(transfer.reconcile(6, &commit).await, Evidence::Conflict);
    let expired = Transfer { now: transfer.now - 300, ..*transfer };
    let rejection = expired.intent(6, binding);
    let receipt = transfer.seed_historical_receipt(6, &rejection, generation, None).await?;
    assert_eq!(
        transfer.reconcile(6, &rejection).await,
        Evidence::Rejected { receipt, result_code: "CHAR_CMD_INTENT_EXPIRED".into() },
    );
    assert_eq!(transfer.snapshot().await?, before);

    let receipt = transfer.seed_historical_receipt(5, &commit, generation, Some(binding)).await?;
    let after = transfer.snapshot().await?;
    assert_eq!(after["root"]["world_id"], binding.1);
    for _ in 0..2 {
        assert_eq!(transfer.reconcile(5, &commit).await, Evidence::Committed(receipt.clone()));
    }
    let conflict = transfer.intent(5, (binding.0, &operation(89), binding.2));
    assert_eq!(transfer.reconcile(5, &conflict).await, Evidence::Conflict);
    assert_eq!(transfer.snapshot().await?, after);
    Ok((commit, rejection))
}

impl Transfer<'_, '_, '_> {
    // The staging activation gate disables new paid moves. Seed the historical
    // records in one transaction so the real transition and receipt guards run.
    async fn seed_historical_receipt(
        &self,
        revision: u8,
        intent: &str,
        generation: u64,
        moved: Option<(&str, &str, &str)>,
    ) -> TestResult<Vec<u8>> {
        let operation_id = operation(revision);
        let mut tx = self.h.pool.begin().await?;
        let (outcome, code, details) = if let Some((from, target, prior)) = moved {
            let next = (prior.parse::<u64>()? + 1).to_string();
            sqlx::query(
                "INSERT INTO game_character_world_transfers
                 (character_id,operation_id,old_revision,new_revision,from_world_id,to_world_id,
                  occurred_at,purpose,old_name,new_name,old_lifecycle,new_lifecycle)
                 SELECT character_id,$2::uuid,character_revision,character_revision+1,world_id,
                        $4::uuid,$5,'WORLD_TRANSFER',name,name,lifecycle,lifecycle
                 FROM game_character_roots WHERE character_id=$1::uuid AND world_id=$3::uuid
                   AND character_revision=$6::numeric",
            )
            .bind(self.character).bind(&operation_id).bind(from).bind(target)
            .bind(self.now).bind(prior).execute(&mut *tx).await?;
            let updated = sqlx::query(
                "UPDATE game_character_roots SET world_id=$2::uuid,character_revision=character_revision+1
                 WHERE character_id=$1::uuid AND world_id=$3::uuid AND character_revision=$4::numeric",
            )
            .bind(self.character).bind(target).bind(from).bind(prior).execute(&mut *tx).await?;
            assert_eq!(updated.rows_affected(), 1);
            let (projection_revision, projection_epoch): (String, String) = sqlx::query_as(
                "SELECT revision::text,
                        (SELECT projection_epoch::text FROM game_character_account_projection_epoch WHERE epoch_scope=1)
                 FROM game_character_service_revisions WHERE account_id=$1::uuid",
            )
            .bind(self.account).fetch_one(&mut *tx).await?;
            (
                "COMMITTED",
                "CHAR_CMD_OK",
                vec![
                    ("character_id".into(), json!(self.character)),
                    ("account_id".into(), json!(self.account)),
                    ("character_revision".into(), json!(next)),
                    ("projection_epoch".into(), json!(projection_epoch)),
                    ("projection_revision".into(), json!(projection_revision)),
                    ("from_world_id".into(), json!(from)),
                    ("world_id".into(), json!(target)),
                ],
            )
        } else {
            ("REJECTED", "CHAR_CMD_INTENT_EXPIRED", Vec::new())
        };
        let mut fields = vec![
            ("contract_version".into(), json!(2)),
            ("operation".into(), json!("PublishCharacterCommandReceiptV2")),
            ("source_authority".into(), json!("oteryn:character-authority:primary")),
            ("command".into(), json!(COMMAND)),
            ("operation_id".into(), json!(operation_id)),
            ("outcome".into(), json!(outcome)),
            ("result_code".into(), json!(code)),
        ];
        fields.extend(details);
        fields.extend([
            ("recovery_generation".into(), json!(generation.to_string())),
            ("decided_at".into(), json!(self.now.to_string())),
        ]);
        let receipt = PublishCharacterCommandReceiptV2::from_fields(fields)
            .and_then(|receipt| receipt.encode())
            .map_err(debug)?;
        sqlx::query(
            "INSERT INTO game_character_service_receipts
             (operation_id,command,variant,source_revision,intent,receipt,result_code,recovery_generation,decided_at)
             VALUES($1::uuid,$2,'PLATFORM_USER_WORLD_TRANSFER',$3::numeric,$4,$5,$6,$7::numeric,$8)",
        )
        .bind(operation_id).bind(COMMAND).bind(revision.to_string()).bind(intent.as_bytes())
        .bind(&receipt).bind(code).bind(generation.to_string()).bind(self.now)
        .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(receipt)
    }

    fn intent(&self, n: u8, (from, target, revision): (&str, &str, &str)) -> String {
        // Use the canonical envelope even when testing a deliberately invalid
        // same-World request. The real owner decides whether decoding succeeds.
        format!(
            r#"{{"contract_version":2,"command":"{COMMAND}","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"{n}","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"{revision}","expected_from_world_id":"{from}","target_world_id":"{target}","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
            operation(n + 100),
            operation(n),
            self.character,
            self.account,
            self.now,
            self.now + 300,
        )
    }

    async fn reconcile(&self, n: u8, intent: &str) -> Evidence {
        self.reconcile_with_recovery(n, intent, false).await
    }

    async fn reconcile_with_recovery(&self, n: u8, intent: &str, recover: bool) -> Evidence {
        self.h.root.reconcile_paid_world_transfer_receipt(
            self.authority,
            &self.h.node,
            "oteryn:character-authority:primary",
            &Key { operation_id: operation(n), source_revision: u64::from(n) },
            Input::Intent(intent.as_bytes()),
            recover,
        ).await
    }

    async fn send(
        &self,
        n: u8,
        binding: (&str, &str, &str),
    ) -> TestResult<Decision> {
        let intent = self.intent(n, binding);
        Ok(self
            .h
            .root
            .decide_character_service(
                self.authority,
                &self.h.node,
                "oteryn:character-authority:primary",
                (COMMAND, &operation(n), u64::from(n)),
                Input::Intent(intent.as_bytes()),
            )
            .await)
    }

    async fn refused(&self, n: u8, binding: (&str, &str, &str), expected: &str) -> TestResult {
        let before = self.snapshot().await?;
        let decision = self.send(n, binding).await?;
        let Decision::Publish {
            receipt,
            result_code,
        } = decision
        else {
            return Err(format!("expected {expected}, got {decision:?}").into());
        };
        assert_eq!(result_code, expected);
        assert_eq!(
            serde_json::from_slice::<Value>(&receipt)?["outcome"],
            "REJECTED"
        );
        assert_eq!(self.snapshot().await?, before);
        Ok(())
    }

    async fn snapshot(&self) -> TestResult<Value> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'root', to_jsonb(r),
                'progression', (SELECT to_jsonb(p) FROM game_character_progression_state p WHERE p.character_id=r.character_id),
                'guard', (SELECT to_jsonb(g) FROM game_durability_admission_character_guards g WHERE g.character_id=r.character_id),
                'publications', jsonb_build_object(
                    'lcfa', (SELECT projection_revision FROM game_character_account_projections WHERE account_id=r.account_id),
                    'service_world', (SELECT snapshot->>'world_id' FROM game_character_service_outbox WHERE character_id=r.character_id AND account_id=r.account_id)
                ),
                'changed_at', (SELECT occurred_at FROM game_character_world_transfers WHERE character_id=r.character_id ORDER BY new_revision DESC LIMIT 1)
             ) FROM game_character_roots r WHERE character_id=$1::uuid",
        ).bind(self.character).fetch_one(&self.h.pool).await?)
    }
}

async fn publish_world(
    h: &Harness,
    now: i64,
    world: [u8; 16],
    channel: [u8; 16],
    kind: i16,
    ready: bool,
    new_assignment: Option<u8>,
) -> TestResult {
    let scope = RuntimeScopeRefV1::channel(
        WorldId::decode(&world).map_err(debug)?,
        ChannelId::decode(&channel).map_err(debug)?,
    );
    if let Some(n) = new_assignment {
        sqlx::query(
            "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation)
             VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)",
        )
        .bind(world.as_slice())
        .bind(channel.as_slice())
        .execute(&h.pool)
        .await?;
        let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
            .await
            .map_err(debug)?;
        let outcome = writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([n; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Assign {
                    scope,
                    target: h.node.fact(),
                },
            })
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, AssignmentOutcome::Committed(_)),
            "{outcome:?}"
        );
    }

    let mut publisher = Source::new(now)?;
    publisher
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let row = publisher.rows.first_mut().ok_or("runtime guard")?;
    row.key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let AdmissionAuthorityGuardStateV1::Runtime {
        ready: published,
        world_policy_revision,
        ..
    } = &mut row.state
    else {
        return Err("runtime guard shape".into());
    };
    *published = ready;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(world.as_slice()).bind(&*world_policy_revision).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
         VALUES(encode($1,'hex')::uuid,$2,$3,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'world-transfer-test')",
    ).bind(world.as_slice()).bind(&*world_policy_revision).bind(kind).execute(&h.pool).await?;
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    let result = h
        .root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    assert_eq!(
        result,
        crate::durability::admission_authority_guards::GuardPublicationDisposition::Applied
    );
    Ok(())
}

fn operation(n: u8) -> String {
    format!("0192a000-0000-7000-8000-{n:012x}")
}

fn operation_bytes(n: u8) -> [u8; 16] {
    [1, 0x92, 0xa0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n]
}

async fn deny_account(h: &Harness, account: &str, now: i64) -> TestResult {
    use crate::durability::native_admission_source::{
        NativeSourceOperation, NativeSourceSubject, SourceObservation,
    };
    let facts = format!(
        r#"{{"version":1,"operation":"ReadAccountSecurityV1","result":"observed","source_authority":"platform-test","source_revision":"1","decision_identity":"1","source_observed_at":"{now}","clock_uncertainty_seconds":"0","account_id":"{account}","purpose":"platform_security","scope":"fresh_admission","allowed":false,"minimum_valid_generation":"1"}}"#
    );
    h.root
        .accept_native_source_observation(
            &h.node,
            SourceObservation {
                source_authority: "platform-test".into(),
                operation: NativeSourceOperation::ReadAccountSecurityV1,
                subject: NativeSourceSubject::account_security(account).map_err(debug)?,
                source_revision: 1,
                decision_identity: "1".into(),
                observed_at: now,
                semantic_facts: facts.into_bytes(),
            },
        )
        .await
        .map_err(debug)?;
    Ok(())
}

async fn seed_obligation(
    h: &Harness,
    case: &str,
    (account, character, world): (&str, &str, &str),
    now: i64,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    let fixture = operation(90);
    match case {
        "guild_leader" | "guild_member" => {
            // Seed a historical roster. The transfer runs with normal guards after commit.
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let rank: i16 = if case == "guild_leader" { 1 } else { 3 };
            sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
                VALUES($1::uuid,$2::uuid,'Transfer Guild',2,$3+86400,1,$3)")
                .bind(&fixture).bind(world).bind(now).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES($1::uuid,$2,$3)")
                .bind(&fixture)
                .bind(rank)
                .bind(if rank == 1 { "Leader" } else { "Member" })
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at)
                VALUES($1::uuid,$2::uuid,$3,$4)",
            )
            .bind(character)
            .bind(&fixture)
            .bind(rank)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            if rank == 1 {
                sqlx::query(
                    "INSERT INTO game_account_guild_leadership VALUES($1::uuid,$2::uuid,$3::uuid)",
                )
                .bind(account)
                .bind(&fixture)
                .bind(character)
                .execute(&mut *tx)
                .await?;
            }
        }
        "bid" | "house" => {
            let owned = case == "house";
            let owner = owned.then_some(character);
            sqlx::query(
                "INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,paid_until,acquisition_receipt_ref)
                 VALUES($1::uuid,'oteryn:content.house.transfer_test','private_house',$2,100,sha256('transfer-house'::bytea),$3::uuid,$4::uuid,
                        CASE WHEN $3::uuid IS NOT NULL THEN statement_timestamp()+interval '1 month' END,$5::uuid)",
            ).bind(world).bind(if owned { 3_i16 } else { 2_i16 }).bind(owner)
                .bind(owned.then_some(account)).bind(owned.then_some(fixture.as_str()))
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
                VALUES($1::uuid,'oteryn:content.house.transfer_test',$2::uuid,1,$3::uuid)")
                .bind(world).bind(owner).bind(&fixture).execute(&mut *tx).await?;
            if owned {
                sqlx::query(
                    "INSERT INTO game_account_housing_slots VALUES($1::uuid,$2::uuid,'oteryn:content.house.transfer_test')",
                )
                .bind(account)
                .bind(world)
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at)
                    VALUES($1::uuid,$2::uuid,'oteryn:content.house.transfer_test',100,statement_timestamp()+interval '1 day')")
                    .bind(&fixture).bind(world).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_bids(auction_id,account_id,world_id,character_id,maximum,first_rent,reached_order,escrow_gold)
                    VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,200,100,1,300)")
                    .bind(&fixture).bind(account).bind(world).bind(character).execute(&mut *tx).await?;
            }
        }
        "market" => {
            sqlx::query("INSERT INTO game_market_books(world_id,definition_key) VALUES($1::uuid,'oteryn:test-item')")
                .bind(world).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,
                piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold)
                VALUES($1::uuid,$2::uuid,'oteryn:test-item','r1',1,$3::uuid,$4::uuid,100,1,1,$5,$5+2592000000000,1,100,0)")
                .bind(&fixture).bind(world).bind(account).bind(character).bind(now*1_000_000)
                .execute(&mut *tx).await?;
        }
        "coin_market" => {
            sqlx::query("INSERT INTO game_coin_market_offers(offer_id,world_id,account_id,character_id,side,amount,remaining,price,state)
                VALUES($1::uuid,$2::uuid,$3::uuid,$4::uuid,2,25,25,100,1)")
                .bind(&fixture).bind(world).bind(account).bind(character).execute(&mut *tx).await?;
        }
        "session" => {}
        _ => return Err(format!("unexpected case {case}").into()),
    }
    tx.commit().await?;
    Ok(())
}
