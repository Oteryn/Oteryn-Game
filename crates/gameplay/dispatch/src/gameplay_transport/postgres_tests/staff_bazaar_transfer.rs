use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::staff_fixtures::{Signing, canonical, hex, sha};
use super::{TestResult, maintain_ready, prepare_current_session};
use crate::durability::staff::rules;
use crate::native_admission_source::character_commands::{Decision, Input};
use oteryn_protocol_oteryn::staff as wire;
use sqlx::types::Uuid;

fn clock() -> Option<(u64, u64)> {
    let now = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis(),
    )
    .ok()?;
    Some((now, now))
}

#[test]
fn staff_chain_survives_bazaar_transfer_after_unban() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let mut h =
            Harness::create_with_admission_seed(admin, "staff_bazaar_transfer", true, false)
                .await?;
        prepare_current_session(&h).await?;
        h.seed_pvp_target().await?;
        let signing = Signing::new()?;
        signing.bootstrap(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        // The admission seed commits a later lease generation; sign as the current session.
        let session = crate::foundation::GameSessionId::decode(&id(50)).map_err(debug)?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        let issuer = crate::gameplay_transport::item_fence_of(current).ok_or("issuer fence")?;
        let target = Uuid::from_bytes(id(101));
        let seller: Uuid =
            sqlx::query_scalar("SELECT account_id FROM game_character_roots WHERE character_id=$1")
                .bind(target)
                .fetch_one(&h.pool)
                .await?;
        let mut seq = 1;
        let mut previous = signing.config.newest_activation_sha256.clone();
        let mut lift = None;
        for (operation, action) in [
            (
                90,
                rules::Action::Inspect {
                    character_id: hex(&id(41)),
                },
            ),
            (
                91,
                rules::Action::Ban {
                    character_id: hex(target.as_bytes()),
                    duration_ms: "60000".into(),
                    reason: "Rule violation".into(),
                },
            ),
            (
                92,
                rules::Action::Unban {
                    character_id: hex(target.as_bytes()),
                },
            ),
        ] {
            seq += 1;
            let request = signing.request(
                seq,
                &previous,
                operation,
                clock().ok_or("staff clock")?.0,
                action,
            );
            let signed = signing.sign(&canonical(&request)?, false)?;
            maintain_ready(&h.root).await?;
            let outcome = h
                .root
                .submit_staff_tools(&authority, &h.node, issuer, signed.clone(), false, clock)
                .await?
                .ok_or("staff outcome")?;
            let result = wire::decode_result(&outcome)?;
            assert_eq!(
                (result.code, result.disposition, result.control_seq),
                (wire::StaffCode::Ok, 1, seq)
            );
            previous = sha(&signed.canonical);
            if request.action.kind() == "INSPECT" {
                continue;
            }
            seq += 1;
            let receipt = rules::Receipt {
                activation_sha256: signing.config.newest_activation_sha256.clone(),
                control_seq: seq.to_string(),
                disposition: rules::ReceiptDisposition::Committed,
                environment: signing.config.environment.clone(),
                operation_id: request.operation_id,
                outcome_sha256: sha(&outcome),
                previous_link_sha256: previous.clone(),
                request_sha256: previous,
                roster_sha256: signing.config.allowed_signers_sha256.clone(),
            };
            let receipt = signing.sign(&canonical(&receipt)?, true)?;
            maintain_ready(&h.root).await?;
            let acknowledged = h
                .root
                .submit_staff_tools(&authority, &h.node, issuer, receipt.clone(), true, clock)
                .await?
                .ok_or("staff receipt")?;
            let result = wire::decode_result(&acknowledged)?;
            assert_eq!(
                (result.code, result.disposition, result.control_seq),
                (wire::StaffCode::Ok, 3, seq)
            );
            previous = sha(&receipt.canonical);
            if request.action.kind() == "UNBAN" {
                lift = Some((signed, outcome));
            }
        }
        let stored: (Uuid, Option<Uuid>) = sqlx::query_as(
            "SELECT account_id,lift_operation_id FROM game_staff_bans WHERE character_id=$1",
        )
        .bind(target)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, (seller, Some(Uuid::from_bytes(id(92)))));

        // The observer seed has no progression row; a Bazaar transition captures one.
        sqlx::query(
            "INSERT INTO game_character_progression_state
             SELECT $1,r.character_revision,s.level,s.total_experience,s.profile_revision,
                    s.ruleset_revision,s.content_revision,s.simulation_revision,s.evidence_revision,
                    s.declaration_revision,s.policy_revision,s.reward_revision
             FROM game_character_progression_state s JOIN game_character_roots r ON r.character_id=$1
             WHERE s.character_id=$2",
        )
        .bind(target)
        .bind(Uuid::from_bytes(id(41)))
        .execute(&h.pool)
        .await?;
        let source = RecoverySource::start(&h).await?;
        let escrow = Uuid::from_bytes(id(95));
        source
            .evidence
            .refresh_account(&h.root, &h.node, &escrow.to_string())
            .await
            .map_err(debug)?;
        let now = super::chat_world_fixture::clock(&h).await?;
        let operation = Uuid::from_bytes(id(85));
        let decision = Uuid::from_bytes(id(185));
        let intent = format!(
            concat!(
                r#"{{"contract_version":1,"command":"TransferCharacterOwnership","variant":"PLATFORM_BAZAAR_TRANSFER","#,
                r#""issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"85","#,
                r#""operation_id":"{}","character_id":"{}","expected_from_account_id":"{}","to_account_id":"{}","#,
                r#""purpose":"BAZAAR_LISTING_ESCROW","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
            ),
            decision,
            operation,
            target,
            seller,
            escrow,
            now,
            now + 300,
        );
        let transfer = h
            .root
            .decide_character_command(
                &authority,
                &h.node,
                "oteryn:character-authority:primary",
                "TransferCharacterOwnership",
                &operation.to_string(),
                Input::Intent(intent.as_bytes()),
            )
            .await;
        let Decision::Publish { result_code, .. } = transfer else {
            return Err(format!("expected transfer receipt, got {transfer:?}").into());
        };
        assert_eq!(result_code, "CHAR_CMD_OK");
        let owner: Uuid =
            sqlx::query_scalar("SELECT account_id FROM game_character_roots WHERE character_id=$1")
                .bind(target)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(owner, escrow);

        drop(source);
        drop(authority);
        drop(seal);
        h.restart_appearance_root().await?;
        let boot = h.root.configure_staff(Some(signing.config.clone())).await;
        assert_eq!(boot.as_ref().map_err(|error| format!("{error:?}")), Ok(&()));

        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (signed, outcome) = lift.ok_or("committed lift")?;
        maintain_ready(&h.root).await?;
        assert_eq!(
            h.root
                .submit_staff_tools(&authority, &h.node, issuer, signed, false, clock)
                .await?,
            Some(outcome),
        );
        let next = signing.request(
            seq + 1,
            &previous,
            93,
            clock().ok_or("staff clock")?.0,
            rules::Action::Inspect {
                character_id: hex(&id(41)),
            },
        );
        maintain_ready(&h.root).await?;
        let outcome = h
            .root
            .submit_staff_tools(
                &authority,
                &h.node,
                issuer,
                signing.sign(&canonical(&next)?, false)?,
                false,
                clock,
            )
            .await?
            .ok_or("post-restart staff outcome")?;
        let result = wire::decode_result(&outcome)?;
        assert_eq!(
            (result.code, result.disposition, result.control_seq),
            (wire::StaffCode::Ok, 1, seq + 1)
        );
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
