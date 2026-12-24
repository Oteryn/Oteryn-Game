//! The own route of `TransferCharacterWorld`: the general v2 entry refuses the command, this route
//! moves an eligible Character once and refuses one without a vocation.
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, id,
    publish_readiness_for_scope, runtime,
};
use crate::durability::admission_authority_guards::encode_guard;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::fresh_admission_composition::COMPOSITION_SOURCE_AUTHORITY;
use crate::durability::native_admission_source::{
    DescriptorRegistration, FreshStoreProvenance, NativeSourceOperation, NativeSourceSubject,
    SourceObservation,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::foundation::{
    ChannelId, CharacterId, RuntimeScopeRefV1, WorldId,
    admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
        AdmissionAuthorityPublicationChangeV1, AdmissionPublicationPreconditionV1,
        AdmissionPublicationPurposeV1, AdmissionPublicationSourceV1,
    },
};
use crate::native_admission_source::character_commands::{Decision, Input, Key};
use crate::native_admission_source::transfer_placement::{
    WORLD_TRANSFER_COMMAND, WorldTransferReceiptEvidence as Evidence,
};
use serde_json::Value;

const SOURCE: &str = "oteryn:character-authority:primary";
const OTHER_WORLD: u8 = 85;
const OTHER_CHANNEL: u8 = 84;

fn run(
    tag: &'static str,
    vocation: Option<&'static str>,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = match vocation {
                        Some(vocation) => {
                            Harness::create_offline_with_vocation(admin, tag, vocation).await?
                        }
                        None => {
                            Harness::create_with_admission_seed(admin, tag, true, false).await?
                        }
                    };
                    let result = case(&h).await;
                    h.cleanup().await?;
                    result?;
                    println!("WORLD_TRANSFER_ROUTE_PG_EXECUTED {tag}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

fn uuid(bytes: [u8; 16]) -> String {
    crate::node::uuid_text(&bytes)
}

/// The Character's placement as (account, World, revision).
async fn root(h: &Harness) -> TestResult<(String, String, String)> {
    Ok(sqlx::query_as(
        "SELECT account_id::text,world_id::text,character_revision::text \
         FROM game_character_roots WHERE character_id=$1::text::uuid",
    )
    .bind(uuid(id(CHARACTER)))
    .fetch_one(&h.pool)
    .await?)
}

/// An allowed account, an offline Character guard and a second open World of the same type.
async fn prepare(h: &Harness, account: &str) -> TestResult<i64> {
    let provenance = FreshStoreProvenance {
        namespace: "store:one".into(),
        authorization: "owner:approved".into(),
        source_authority: "platform".into(),
        initialized_at: 10,
    };
    let descriptor = DescriptorRegistration {
        revision: 1,
        facts: vec![1],
        installed_at: 10,
    };
    assert!(
        h.root
            .record_native_source_descriptor_issuance(
                "platform",
                descriptor.clone(),
                Some(provenance.clone()),
            )
            .await
            .map_err(debug)?
    );
    h.root
        .initialize_native_admission_source(&h.node, provenance, descriptor)
        .await
        .map_err(debug)?;
    let now: i64 = sqlx::query_scalar("SELECT game_character_service_now()")
        .fetch_one(&h.pool)
        .await?;
    let security = format!(
        r#"{{"version":1,"operation":"ReadAccountSecurityV1","result":"observed","source_authority":"platform","source_revision":"1","decision_identity":"1","source_observed_at":"{now}","clock_uncertainty_seconds":"0","account_id":"{account}","purpose":"platform_security","scope":"fresh_admission","allowed":true,"minimum_valid_generation":"1"}}"#
    );
    h.root
        .accept_native_source_observation(
            &h.node,
            SourceObservation {
                source_authority: "platform".into(),
                operation: NativeSourceOperation::ReadAccountSecurityV1,
                subject: NativeSourceSubject::account_security(account.to_owned())
                    .map_err(debug)?,
                source_revision: 1,
                decision_identity: "1".into(),
                observed_at: now,
                semantic_facts: security.into_bytes(),
            },
        )
        .await
        .map_err(debug)?;
    seed_offline_guard(h, account, now).await?;

    let scope = |world: u8, channel: u8| -> TestResult<RuntimeScopeRefV1> {
        Ok(RuntimeScopeRefV1::channel(
            WorldId::decode(&id(world)).map_err(debug)?,
            ChannelId::decode(&id(channel)).map_err(debug)?,
        ))
    };
    let destination = scope(OTHER_WORLD, OTHER_CHANNEL)?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants \
         VALUES(session_user,$1::text::uuid,$2::text::uuid,1)",
    )
    .bind(uuid(id(OTHER_WORLD)))
    .bind(uuid(id(OTHER_CHANNEL)))
    .execute(&h.pool)
    .await?;
    let assigned = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([OTHER_CHANNEL; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope: destination,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(matches!(assigned, AssignmentOutcome::Committed(_)));
    for ready in [scope(WORLD, CHANNEL)?, destination] {
        publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, ready).await?;
    }
    let policy = h.readiness_world_policy_revision().await?;
    let worlds = vec![uuid(id(WORLD)), uuid(id(OTHER_WORLD))];
    sqlx::query(
        "INSERT INTO game_control_field_policy_grants \
         SELECT session_user,world::uuid,$2 FROM unnest($1::text[]) world ON CONFLICT DO NOTHING",
    )
    .bind(&worlds)
    .bind(&policy)
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies \
         (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin, \
          control_role,decision_identity) \
         SELECT world::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user, \
          'world-transfer-route' FROM unnest($1::text[]) world",
    )
    .bind(&worlds)
    .bind(&policy)
    .execute(&h.pool)
    .await?;
    Ok(now)
}

async fn seed_offline_guard(h: &Harness, account: &str, now: i64) -> TestResult {
    let change = AdmissionAuthorityPublicationChangeV1 {
        key: AdmissionAuthorityGuardKeyV1::Character(
            CharacterId::decode(&id(CHARACTER)).map_err(debug)?,
        ),
        precondition: AdmissionPublicationPreconditionV1::Bootstrap {
            restored_publication_high_water: None,
        },
        publication_revision: 1,
        source: AdmissionPublicationSourceV1 {
            authority: COMPOSITION_SOURCE_AUTHORITY.into(),
            purpose: AdmissionPublicationPurposeV1::CharacterOwnershipAndLease,
            source_revision: 1,
            decision_identity: "transfer-guard-fixture".into(),
            source_observed_at: now,
            clock_uncertainty_seconds: 0,
        },
        state: AdmissionAuthorityGuardStateV1::Character {
            account_id: account.to_owned(),
            world_id: WorldId::decode(&id(WORLD)).map_err(debug)?,
            eligible: true,
            lease_generation: 1,
            holder: None,
        },
    };
    let payload = encode_guard(&change, 16384).map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_character_guards \
         (character_id,account_id,world_id,eligible,lease_generation,publication_revision, \
          source_authority,source_revision,decision_identity,source_observed_at, \
          clock_uncertainty_seconds,change_json) \
         VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,true,1,1,$4,1,$5,$6,0,$7)",
    )
    .bind(uuid(id(CHARACTER)))
    .bind(account)
    .bind(uuid(id(WORLD)))
    .bind(&change.source.authority)
    .bind(&change.source.decision_identity)
    .bind(now)
    .bind(&payload)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_guard_history \
         (guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json) \
         VALUES(decode('02','hex')||uuid_send($1::text::uuid),1,$2,1,$3,$4)",
    )
    .bind(uuid(id(CHARACTER)))
    .bind(&change.source.authority)
    .bind(&change.source.decision_identity)
    .bind(&payload)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// One listed transfer intent of the seeded Character.
struct Intent {
    key: Key,
    raw: String,
}

impl Intent {
    fn new(n: u8, account: &str, target: u8, now: i64) -> Self {
        let operation_id = uuid(id(n));
        let raw = format!(
            r#"{{"contract_version":2,"command":"{WORLD_TRANSFER_COMMAND}","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"{n}","operation_id":"{operation_id}","character_id":"{}","account_id":"{account}","expected_character_revision":"1","expected_from_world_id":"{}","target_world_id":"{}","issued_at_source":"{now}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
            uuid(id(n + 100)),
            uuid(id(CHARACTER)),
            uuid(id(WORLD)),
            uuid(id(target)),
            now + 300,
        );
        Self {
            key: Key {
                operation_id,
                source_revision: n.into(),
            },
            raw,
        }
    }

    async fn send(
        &self,
        h: &Harness,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> Decision {
        h.root
            .decide_world_transfer(
                authority,
                &h.node,
                SOURCE,
                (&self.key.operation_id, self.key.source_revision),
                Input::Intent(self.raw.as_bytes()),
            )
            .await
    }

    async fn reconcile(
        &self,
        h: &Harness,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> Evidence {
        let input = Input::Intent(self.raw.as_bytes());
        h.root
            .reconcile_paid_world_transfer_receipt(
                authority, &h.node, SOURCE, &self.key, input, false,
            )
            .await
    }
}

#[test]
fn world_transfer_route_moves_a_character_once() -> TestResult {
    run("transfer_route_move", Some("Knight"), async |h| {
        let (account, from, revision) = root(h).await?;
        let now = prepare(h, &account).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        // The general v2 entry stays closed for this command and keeps its refusal.
        let general = Intent::new(60, &account, OTHER_WORLD, now);
        let refused = h
            .root
            .decide_character_service(
                &authority,
                &h.node,
                SOURCE,
                (WORLD_TRANSFER_COMMAND, &general.key.operation_id, 60),
                Input::Intent(general.raw.as_bytes()),
            )
            .await;
        assert!(
            matches!(&refused, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"),
            "{refused:?}"
        );
        assert_eq!(general.send(h, &authority).await, Decision::Transient);
        assert_eq!(
            root(h).await?,
            (account.clone(), from.clone(), revision.clone())
        );

        let transfer = Intent::new(61, &account, OTHER_WORLD, now);
        assert_eq!(
            transfer.reconcile(h, &authority).await,
            Evidence::IssuedUnknown
        );
        let moved = transfer.send(h, &authority).await;
        let Decision::Publish {
            receipt,
            result_code,
        } = &moved
        else {
            return Err(format!("the transfer published nothing: {moved:?}").into());
        };
        assert_eq!(result_code, "CHAR_CMD_OK");
        let wire: Value = serde_json::from_slice(receipt)?;
        assert_eq!(wire["from_world_id"], from);
        assert_eq!(wire["world_id"], uuid(id(OTHER_WORLD)));
        let next = (revision.parse::<u64>()? + 1).to_string();
        assert_eq!(wire["character_revision"], next);
        let after = (account.clone(), uuid(id(OTHER_WORLD)), next);
        assert_eq!(root(h).await?, after);

        // A retained decision belongs to the reconciliation, which returns the original bytes.
        assert_eq!(transfer.send(h, &authority).await, Decision::Transient);
        assert_eq!(
            transfer.reconcile(h, &authority).await,
            Evidence::Committed(receipt.clone())
        );
        assert_eq!(root(h).await?, after);
        Ok(())
    })
}

#[test]
fn world_transfer_route_refuses_a_character_without_a_vocation() -> TestResult {
    run("transfer_route_unchosen", None, async |h| {
        let before = root(h).await?;
        let now = prepare(h, &before.0).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let transfer = Intent::new(62, &before.0, OTHER_WORLD, now);
        let refused = transfer.send(h, &authority).await;
        let Decision::Publish {
            receipt,
            result_code,
        } = &refused
        else {
            return Err(format!("the refusal published nothing: {refused:?}").into());
        };
        assert_eq!(result_code, "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE");
        assert_eq!(
            transfer.reconcile(h, &authority).await,
            Evidence::Rejected {
                receipt: receipt.clone(),
                result_code: result_code.clone(),
            }
        );
        assert_eq!(root(h).await?, before);
        Ok(())
    })
}
