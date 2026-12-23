//! GPO-8 probes the Character Appearance transaction under the real session fence.
use crate::bestiary_postgres_harness::{
    CHARACTER, Harness, TestResult, configured_admin, debug, fence, id, runtime, scope,
};
use crate::domain::appearance::{AppearanceContent, AppearanceSelection, Sex};
use crate::domain::{AccountId, CharacterId, CharacterRevision};
use crate::durability::DurabilityError;
use crate::durability::character_appearance::admin_correction::{
    OutfitAuthorizationEffect, OutfitCorrectionChannel, OutfitCorrectionIntent,
    OutfitCorrectionOutcome as Outcome, OutfitCorrectionRefusal as Refusal,
    OutfitEffectAuthorization, outfit_entitlement_revision,
};
use crate::durability::character_appearance::{
    AppearanceChangeOccurrence, AppearanceChangeOutcome, AppearanceChangeRequest,
    AppearanceValidationContext,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use sqlx::{Postgres, Transaction, types::Uuid};

const PERMISSION: &str = "game.player.outfit.correct";

struct Content;

impl AppearanceContent<String> for Content {
    fn projection_fallback(&self, _sex: Sex) -> Option<AppearanceSelection<String>> {
        Some(selection("oteryn:outfit.citizen", [0; 4]))
    }

    fn palette_size(&self) -> u16 {
        133
    }

    fn outfit_addon_count(&self, key: &String) -> Option<u8> {
        matches!(
            key.as_str(),
            "oteryn:outfit.citizen" | "oteryn:outfit.retro_citizen"
        )
        .then_some(0)
    }

    fn outfit_is_starter(&self, key: &String, _sex: Sex) -> bool {
        key == "oteryn:outfit.citizen"
    }

    fn addon_is_starter(&self, _key: &String, _sex: Sex, _addon: u8) -> bool {
        false
    }

    fn mount_exists(&self, _key: &String) -> bool {
        false
    }
}

fn selection(outfit: &str, colours: [u16; 4]) -> AppearanceSelection<String> {
    AppearanceSelection {
        outfit_key: outfit.into(),
        colours,
        addons: 0,
        mount_key: None,
    }
}

fn validation() -> AppearanceValidationContext<Content> {
    AppearanceValidationContext {
        sex: Sex::Male,
        content: Content,
        content_revision: "content-1".into(),
    }
}

// Test adapter for the GPO-0 seam. The durable owner is the production caller.
// Current grants are resolved independently and locked inside the effect transaction.
struct Grant;

impl OutfitEffectAuthorization for Grant {
    async fn recheck(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &OutfitCorrectionIntent,
        effect: OutfitAuthorizationEffect<'_>,
    ) -> Result<Result<(), Refusal>, DurabilityError> {
        let row: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM fixture_outfit_grant
             WHERE admin_id=$1 AND permission=$2 AND world_id=$3 AND account_id=$4 AND character_id=$5
             FOR SHARE",
        )
        .bind(&intent.admin_id)
        .bind(PERMISSION)
        .bind(Uuid::from_bytes(*intent.world_id.as_bytes()))
        .bind(Uuid::from_bytes(*intent.account_id.as_bytes()))
        .bind(Uuid::from_bytes(*intent.character_id.as_bytes()))
        .fetch_optional(&mut **tx)
        .await?;
        if row.is_some() && matches!(effect, OutfitAuthorizationEffect::ReadReceipt) {
            sqlx::query(
                "UPDATE fixture_outfit_grant SET receipt_reads=receipt_reads+1 WHERE admin_id=$1",
            )
            .bind(&intent.admin_id)
            .execute(&mut **tx)
            .await?;
        }
        Ok(row.map_or(Err(Refusal::Forbidden), |_| Ok(())))
    }
}

async fn apply(
    harness: &Harness,
    fence: CurrentCharacterGameplayFence,
    intent: OutfitCorrectionIntent,
) -> TestResult<Outcome> {
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    Ok(harness
        .root
        .commit_admin_outfit_correction(
            &authority,
            &harness.node,
            fence,
            intent,
            validation(),
            Grant,
        )
        .await)
}

async fn apply_channel(
    h: &Harness,
    channel: OutfitCorrectionChannel,
    intent: OutfitCorrectionIntent,
) -> TestResult<
    crate::durability::character_appearance::admin_correction::ChannelOutfitCorrectionOutcome,
> {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let validation = validation();
    Ok(h.root
        .commit_admin_outfit_correction_in_channel(
            &authority,
            &h.node,
            channel,
            intent,
            (validation.content, validation.content_revision),
            Grant,
        )
        .await)
}

async fn setup(harness: &Harness, prior: bool) -> TestResult<OutfitCorrectionIntent> {
    // The harness seeds a reconnectable session; a correction needs an online (active) one.
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=2 WHERE game_session_id=$1",
    )
    .bind(Uuid::from_bytes(*fence(1)?.game_session_id.as_bytes()))
    .execute(&harness.pool)
    .await?;
    sqlx::query(
        "CREATE TABLE fixture_outfit_grant(
            admin_id text, permission text, world_id uuid, account_id uuid, character_id uuid,
            receipt_reads integer NOT NULL DEFAULT 0)",
    )
    .execute(&harness.pool)
    .await?;
    let character = Uuid::from_bytes(id(CHARACTER));
    sqlx::query(
        "INSERT INTO fixture_outfit_grant(admin_id,permission,world_id,account_id,character_id)
         SELECT 'gm-840',$1,world_id,account_id,character_id FROM game_character_roots
         WHERE character_id=$2",
    )
    .bind(PERMISSION)
    .bind(character)
    .execute(&harness.pool)
    .await?;
    sqlx::query("GRANT SELECT, UPDATE ON fixture_outfit_grant TO oteryn_game_runtime")
        .execute(&harness.pool)
        .await?;
    if prior {
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let native = harness
            .root
            .commit_character_appearance(
                &authority,
                &harness.node,
                fence(1)?,
                AppearanceChangeRequest {
                    occurrence: AppearanceChangeOccurrence::from_bytes(id(215)).map_err(debug)?,
                    before: None,
                    after: selection("oteryn:outfit.citizen", [1, 2, 3, 4]),
                    content_revision: "content-1".into(),
                    transport_binding: None,
                },
                validation(),
            )
            .await
            .map_err(debug)?;
        assert!(
            matches!(native, AppearanceChangeOutcome::Committed(_)),
            "{native:?}"
        );
    }
    let (account, now): (Uuid, i64) = sqlx::query_as(
        "SELECT account_id,floor(extract(epoch FROM clock_timestamp())*1000)::bigint
         FROM game_character_roots WHERE character_id=$1",
    )
    .bind(character)
    .fetch_one(&harness.pool)
    .await?;
    Ok(OutfitCorrectionIntent {
        issuer_id: "platform-test".into(),
        operation_id: Uuid::from_bytes(id(216)),
        admin_id: "gm-840".into(),
        account_id: AccountId::from_bytes(*account.as_bytes()).map_err(debug)?,
        character_id: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
        world_id: scope()?.world_id(),
        signed_intent_digest: [117; 32],
        reason_code: "OUTFIT_REPAIR".into(),
        case_ref: "GM-840".into(),
        evidence_ref: "evidence:GM-840".into(),
        issued_at_ms: now,
        expires_at_ms: now + 120_000,
        content_revision: "content-1".into(),
        expected_appearance_revision: CharacterRevision::new(2).map_err(debug)?,
        expected_entitlement_revision: outfit_entitlement_revision(&[])?,
        selection: selection("oteryn:outfit.citizen", [4, 3, 2, 1]),
    })
}

#[derive(Clone, Copy)]
enum Case {
    Commit,
    Replay,
    Conflict,
    Expired,
    ExpiredAtCommit,
    Stale,
    StaleEntitlement,
    UnknownOutfit,
    InvalidCombination,
    NotEntitled,
    Revoked,
    ScopeChanged,
    BadInput,
    StaleSession,
    MissingSnapshot,
    Reverse,
    WrongReversal,
    UnknownCommit,
    FailedAuthorizationRead,
    ResolveChannelCustody,
    ForeignChannel,
    RevokedSession,
    UnregisteredAttempt,
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let prior = !matches!(case, Case::MissingSnapshot);
    let mut intent = setup(h, prior).await?;
    let mut current = fence(if prior { 2 } else { 1 })?;
    let expected = match case {
        Case::UnregisteredAttempt => {
            let ref_sample: serde_json::Value = serde_json::from_slice(include_bytes!(
                "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
            ))?;
            let (exposed, sealed): (bool, bool) = sqlx::query_as(
                "SELECT EXISTS(SELECT 1 FROM game_admin_outfit_attempt_binding($1,$2)),
                        game_admin_seal_outfit_refusal($1,$2,'OUTFIT_UNKNOWN')",
            )
            .bind(sqlx::types::Json(&ref_sample))
            .bind("gpo8-unregistered-agent")
            .fetch_one(&h.pool)
            .await?;
            assert!(!exposed);
            assert!(!sealed);
            assert_eq!(h.count("game_admin_outfit_corrections").await?, 0);
            let combined_foundation: bool = sqlx::query_scalar(
                "SELECT to_regprocedure('public.game_admin_register_effect_attempt(jsonb,text,text,bigint)')
                 IS NOT NULL",
            )
            .fetch_one(&h.pool)
            .await?;
            if combined_foundation {
                exercise_registered_refusal(h, ref_sample).await?;
            }
            return Ok(());
        }
        Case::ResolveChannelCustody | Case::ForeignChannel | Case::RevokedSession => {
            let mut channel = OutfitCorrectionChannel {
                scope: current.runtime_scope,
                generation: current.scope_ownership_generation,
            };
            if matches!(case, Case::ForeignChannel) {
                channel.scope = crate::foundation::RuntimeScopeRefV1::channel(
                    current.runtime_scope.world_id(),
                    crate::foundation::ChannelId::decode(&id(218)).map_err(debug)?,
                );
            }
            if matches!(case, Case::RevokedSession) {
                sqlx::query("UPDATE game_durability_reconnect_sessions SET security_revoked=true WHERE game_session_id=$1")
                    .bind(Uuid::from_bytes(*current.game_session_id.as_bytes())).execute(&h.pool).await?;
            }
            let result = apply_channel(h, channel, intent.clone()).await?;
            if matches!(case, Case::ResolveChannelCustody) {
                let expected = CurrentCharacterGameplayFence {
                    expected_character_revision: CharacterRevision::new(3).map_err(debug)?,
                    ..current
                };
                assert_eq!(result.committed_fence, Some(expected));
                let Outcome::Committed(receipt) = result.outcome else {
                    return Err(debug(result.outcome).into());
                };
                sqlx::query(
                    "UPDATE game_durability_reconnect_sessions SET security_revoked=true WHERE game_session_id=$1",
                )
                .bind(Uuid::from_bytes(*current.game_session_id.as_bytes()))
                .execute(&h.pool)
                .await?;
                let replay = apply_channel(h, channel, intent).await?;
                assert_eq!(replay.committed_fence, None);
                assert_eq!(replay.outcome, Outcome::Committed(receipt));
                assert_eq!(h.count("game_admin_outfit_corrections").await?, 1);
            } else {
                assert_eq!(result.committed_fence, None);
                assert_eq!(result.outcome, Outcome::NotIssued(Refusal::Busy));
                assert_eq!(h.count("game_admin_outfit_corrections").await?, 0);
                assert_eq!(h.root_revision().await?, "2");
            }
            return Ok(());
        }
        Case::Expired => {
            intent.expires_at_ms = intent.issued_at_ms;
            intent.issued_at_ms -= 1_000;
            Refusal::Expired
        }
        Case::ExpiredAtCommit => {
            // Reproduce the shared GPO-0 deferred deadline's SQLSTATE after
            // staging so a rejected COMMIT cannot surface as retryable busy.
            sqlx::raw_sql(
                "CREATE FUNCTION fixture_outfit_commit_deadline() RETURNS trigger LANGUAGE plpgsql AS $$
                 BEGIN
                     RAISE EXCEPTION USING ERRCODE = 'AD001', MESSAGE = 'ADM effect deadline elapsed';
                 END
                 $$;
                 CREATE CONSTRAINT TRIGGER fixture_outfit_commit_deadline
                 AFTER INSERT ON game_admin_outfit_corrections DEFERRABLE INITIALLY DEFERRED
                 FOR EACH ROW EXECUTE FUNCTION fixture_outfit_commit_deadline();",
            )
            .execute(&h.pool)
            .await?;
            Refusal::Expired
        }
        Case::Stale => {
            intent.expected_appearance_revision = CharacterRevision::new(1).map_err(debug)?;
            Refusal::StaleRevision
        }
        Case::StaleEntitlement => {
            intent.expected_entitlement_revision =
                outfit_entitlement_revision(&[("old-grant".into(), "content-1".into())])?;
            Refusal::StaleRevision
        }
        Case::UnknownOutfit => {
            intent.selection.outfit_key = "missing-outfit".into();
            Refusal::OutfitUnknown
        }
        Case::InvalidCombination => {
            intent.selection.colours[3] = 133;
            Refusal::CombinationInvalid
        }
        Case::NotEntitled => {
            intent.selection.outfit_key = "oteryn:outfit.retro_citizen".into();
            Refusal::NotEntitled
        }
        Case::BadInput => {
            intent.case_ref.clear();
            Refusal::InvalidInput
        }
        Case::Revoked => {
            sqlx::query("DELETE FROM fixture_outfit_grant")
                .execute(&h.pool)
                .await?;
            Refusal::Forbidden
        }
        Case::ScopeChanged => {
            sqlx::query("UPDATE fixture_outfit_grant SET world_id=$1")
                .bind(Uuid::from_bytes(id(239)))
                .execute(&h.pool)
                .await?;
            Refusal::Forbidden
        }
        Case::StaleSession => {
            current.connection_generation =
                crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
            Refusal::Busy
        }
        Case::MissingSnapshot => Refusal::NotReversible,
        Case::FailedAuthorizationRead => {
            sqlx::query("ALTER TABLE fixture_outfit_grant RENAME TO unavailable_outfit_grant")
                .execute(&h.pool)
                .await?;
            assert_eq!(apply(h, current, intent).await?, Outcome::ReadFailed);
            assert_eq!(h.root_revision().await?, "2");
            assert_eq!(h.count("game_admin_outfit_corrections").await?, 0);
            return Ok(());
        }
        Case::UnknownCommit => {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let (outcome, reached) = crate::durability::with_stalled_commit_response(
                h.root.commit_admin_outfit_correction(
                    &authority,
                    &h.node,
                    current,
                    intent.clone(),
                    validation(),
                    Grant,
                ),
            )
            .await;
            assert!(reached);
            assert_eq!(outcome, Outcome::IssuedUnknown);
            assert_eq!(h.root_revision().await?, "3");
            assert_eq!(h.count("game_admin_outfit_corrections").await?, 1);
            return Ok(());
        }
        _ => return committed(h, case, current, intent).await,
    };
    assert_eq!(
        apply(h, current, intent).await?,
        Outcome::NotIssued(expected)
    );
    assert_eq!(h.count("game_admin_outfit_corrections").await?, 0);
    assert_eq!(h.root_revision().await?, if prior { "2" } else { "1" });
    assert_eq!(
        h.count("game_character_appearance_receipts").await?,
        if prior { 1 } else { 0 }
    );
    Ok(())
}

async fn exercise_registered_refusal(h: &Harness, request: serde_json::Value) -> TestResult {
    const AGENT: &str = "gpo8-current-agent";
    let route = format!(
        "world/{}",
        request["target"]["world_id"].as_str().ok_or("fixture World")?
    );
    let digest = oteryn_admin_contracts::digest(&request["params"]).map_err(debug)?;
    let activated: (bool, bool) = sqlx::query_as(
        "SELECT game_admin_replace_effect_authority('staging',1,'[]'),
                game_admin_set_effect_owner($1,$2,1)",
    )
    .bind(route)
    .bind(AGENT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(activated, (true, true));
    let registered: String =
        sqlx::query_scalar("SELECT game_admin_register_effect_attempt($1,$2,$3,1)")
            .bind(sqlx::types::Json(&request))
            .bind(digest)
            .bind(AGENT)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(registered, "registered");
    let sealed: bool =
        sqlx::query_scalar("SELECT game_admin_seal_outfit_refusal($1,$2,'OUTFIT_UNKNOWN')")
            .bind(sqlx::types::Json(&request))
            .bind(AGENT)
            .fetch_one(&h.pool)
            .await?;
    assert!(sealed);
    let proof: serde_json::Value = sqlx::query_scalar(
        "SELECT game_admin_reconcile_local_effect($1,$2,1,'OUTFIT_UNKNOWN')",
    )
    .bind(sqlx::types::Json(&request))
    .bind(AGENT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(proof["status"], "no_effect");
    assert_eq!(proof["receipt"]["reason"], "OUTFIT_UNKNOWN");
    assert_eq!(h.count("game_admin_outfit_corrections").await?, 0);
    Ok(())
}

async fn committed(
    h: &Harness,
    case: Case,
    current: CurrentCharacterGameplayFence,
    mut intent: OutfitCorrectionIntent,
) -> TestResult {
    let outcome = apply(h, current, intent.clone()).await?;
    let Outcome::Committed(receipt) = outcome else {
        return Err(debug(outcome).into());
    };
    assert_eq!(receipt.character_revision.get(), 3);
    assert_eq!(receipt.appearance_revision, receipt.character_revision);
    assert_eq!(receipt.display_look, intent.selection);

    let (revision, payload): (i64, serde_json::Value) = sqlx::query_as(
        "SELECT revision,payload FROM game_public_v2_heads
         WHERE family='character_outfit' AND world_id='' AND subject=$1::uuid::text",
    )
    .bind(Uuid::from_bytes(id(CHARACTER)))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipt.projection_revision, u64::try_from(revision)?);
    assert_eq!(payload[0]["colours"], serde_json::json!([4, 3, 2, 1]));

    let (before, after): (Vec<i32>, Vec<i32>) = sqlx::query_as(
        "SELECT colours_before,colours_after FROM game_character_appearance_receipts
         WHERE appearance_occurrence_id=$1",
    )
    .bind(receipt.snapshot_ref)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(before, [1, 2, 3, 4]);
    assert_eq!(after, [4, 3, 2, 1]);

    match case {
        Case::Replay => {
            assert_eq!(
                apply(h, current, intent).await?,
                Outcome::Committed(receipt)
            );
            let reads: i32 = sqlx::query_scalar("SELECT receipt_reads FROM fixture_outfit_grant")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(reads, 1);
        }
        Case::Conflict => {
            intent.selection.colours[0] = 13;
            assert_eq!(
                apply(h, current, intent).await?,
                Outcome::NotIssued(Refusal::IdempotencyConflict)
            );
        }
        Case::Reverse | Case::WrongReversal => {
            intent.operation_id = Uuid::from_bytes(id(217));
            intent.evidence_ref = format!("appearance-snapshot:{}", receipt.snapshot_ref);
            intent.expected_appearance_revision = receipt.appearance_revision;
            intent.selection.colours = if matches!(case, Case::Reverse) {
                [1, 2, 3, 4]
            } else {
                [3, 2, 1, 4]
            };
            let outcome = apply(h, fence(3)?, intent).await?;
            if matches!(case, Case::Reverse) {
                assert!(
                    matches!(outcome, Outcome::Committed(r) if r.character_revision.get()==4 && r.display_look.colours==[1,2,3,4])
                );
                assert_eq!(h.count("game_admin_outfit_corrections").await?, 2);
                return Ok(());
            }
            assert_eq!(outcome, Outcome::NotIssued(Refusal::NotReversible));
        }
        _ => {}
    }
    assert_eq!(h.count("game_admin_outfit_corrections").await?, 1);
    assert_eq!(h.count("game_character_appearance_receipts").await?, 2);
    assert_eq!(h.root_revision().await?, "3");
    Ok(())
}

fn run(case: Case) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async move {
                    let h = Harness::create(admin, "outfit_correction", true).await?;
                    let result = exercise(&h, case).await;
                    let cleanup = h.cleanup().await;
                    result.and(cleanup)
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "outfit correction PostgreSQL worker panicked")??;
    Ok(())
}

macro_rules! case {
    ($test:ident, $case:ident) => {
        #[test]
        fn $test() -> TestResult {
            run(Case::$case)
        }
    };
}

case!(
    outfit_correction_commits_snapshot_receipt_and_owner_projection,
    Commit
);
case!(
    outfit_correction_exact_replay_returns_original_receipt,
    Replay
);
case!(outfit_correction_conflicting_intent_refuses_reuse, Conflict);
case!(outfit_correction_expired_window_leaves_no_effect, Expired);
case!(
    outfit_correction_deadline_rejection_at_commit_leaves_no_effect,
    ExpiredAtCommit
);
case!(outfit_correction_stale_revision_leaves_no_effect, Stale);
case!(outfit_correction_refuses_unknown_outfit, UnknownOutfit);
case!(
    outfit_correction_refuses_invalid_combination,
    InvalidCombination
);
case!(outfit_correction_refuses_unowned_cosmetic, NotEntitled);
case!(outfit_correction_rechecks_revoked_actor_at_commit, Revoked);
case!(
    outfit_correction_rechecks_current_scope_at_commit,
    ScopeChanged
);
case!(outfit_correction_refuses_missing_case, BadInput);
case!(outfit_correction_fences_replaced_connection, StaleSession);
case!(
    outfit_correction_requires_recoverable_prior,
    MissingSnapshot
);
case!(
    outfit_correction_reverses_with_new_authorized_operation,
    Reverse
);
case!(
    outfit_correction_refuses_reversal_with_different_look,
    WrongReversal
);
case!(
    outfit_correction_lost_commit_reply_is_uncertain,
    UnknownCommit
);
case!(
    outfit_correction_refuses_stale_entitlement_cut,
    StaleEntitlement
);
case!(
    outfit_correction_failed_authority_read_leaves_no_effect,
    FailedAuthorizationRead
);

case!(
    outfit_correction_resolves_live_channel_custody_from_game,
    ResolveChannelCustody
);
case!(
    outfit_correction_refuses_foreign_channel_in_same_world,
    ForeignChannel
);
case!(
    outfit_correction_refuses_security_revoked_live_session,
    RevokedSession
);

case!(
    outfit_correction_socket_seals_native_refusal_only_for_registered_attempt,
    UnregisteredAttempt
);
