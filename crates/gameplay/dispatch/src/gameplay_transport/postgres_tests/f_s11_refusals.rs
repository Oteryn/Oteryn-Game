use super::cyclopedia_fixtures::support::exchange_frame;
use super::fixture::{Harness, debug, id};
use super::highscores_world_fixtures::snapshot;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{FoundationProtocolError, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_protocol_oteryn::highscores::{
    COMMAND_TYPE_HIGHSCORES_QUERY_V1 as LEGACY_QUERY, HighscoresQuery, decode_highscores_result,
    encode_highscores_query,
};
use oteryn_protocol_oteryn::highscores_catalogue as wire;
use oteryn_protocol_oteryn::highscores_loyalty::{
    CAPABILITY_HIGHSCORES_LOYALTY_V2 as LOYALTY_V2, LOYALTY_CATEGORY,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result};

#[test]
fn highscores_refuse_invalid_requests_and_unavailable_world_reads_without_rows() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_s11_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let world = admitted.world_id;
        let character = current.commit().character_id();
        let snapshot_id = snapshot(&h.pool, world, 1, character.as_bytes(), 1).await?;
        sqlx::query(
            "INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')",
        )
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
             VALUES(encode($1,'hex')::uuid,'policy-1',2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'f-s11-refusals')",
        )
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        let offers = [
            OfferedCapability {
                id: 9,
                requires: &[],
            },
            OfferedCapability {
                id: wire::CAPABILITY,
                requires: &[9],
            },
            OfferedCapability {
                id: wire::CAPABILITY_BATTLEYE,
                requires: &[wire::CAPABILITY],
            },
            OfferedCapability {
                id: LOYALTY_V2,
                requires: &[9],
            },
        ];
        let query = HighscoresQuery {
            world: None,
            page_count: false,
            details: true,
            category: 1,
            vocation: 0,
            page: 1,
            snapshot_id: 0,
        };
        let legacy = encode_highscores_query(query).map_err(debug)?;
        let typed = wire::encode_query(query, Some(wire::WorldType::Open)).map_err(debug)?;
        let mut bad_type = typed.clone();
        bad_type[0] = 255;
        let loyalty = HighscoresQuery {
            category: LOYALTY_CATEGORY,
            ..query
        };
        let unknown = wire::WorldId::decode(&id(90)).map_err(debug)?;
        let supported = &[9, wire::CAPABILITY, wire::CAPABILITY_BATTLEYE][..];
        let not_supported = FoundationProtocolError::NotSupported.code();
        let expired = FoundationProtocolError::SnapshotExpired.code();
        let cases = [
            (
                "missing legacy Highscores capability",
                &[][..],
                LEGACY_QUERY,
                legacy,
                0,
            ),
            ("malformed legacy", supported, LEGACY_QUERY, vec![], 0),
            (
                "missing typed capability",
                &[9],
                wire::COMMAND_QUERY,
                typed.clone(),
                0,
            ),
            (
                "missing catalogue capability",
                &[9],
                wire::COMMAND_CATALOGUE,
                vec![],
                0,
            ),
            (
                "missing BattlEye capability",
                &[9, wire::CAPABILITY],
                wire::COMMAND_BATTLEYE_CATALOGUE,
                vec![],
                0,
            ),
            (
                "malformed typed",
                supported,
                wire::COMMAND_QUERY,
                bad_type,
                0,
            ),
            (
                "truncated typed",
                supported,
                wire::COMMAND_QUERY,
                vec![0],
                0,
            ),
            (
                "malformed catalogue",
                supported,
                wire::COMMAND_CATALOGUE,
                vec![1],
                0,
            ),
            (
                "malformed BattlEye catalogue",
                supported,
                wire::COMMAND_BATTLEYE_CATALOGUE,
                vec![1],
                0,
            ),
            (
                "legacy Loyalty without selection",
                supported,
                LEGACY_QUERY,
                encode_highscores_query(loyalty).map_err(debug)?,
                not_supported,
            ),
            (
                "typed Loyalty without selection",
                supported,
                wire::COMMAND_QUERY,
                wire::encode_query(loyalty, None).map_err(debug)?,
                not_supported,
            ),
            (
                "Loyalty V2 with a legacy snapshot token",
                &[9, LOYALTY_V2],
                LEGACY_QUERY,
                encode_highscores_query(HighscoresQuery {
                    snapshot_id,
                    ..loyalty
                })
                .map_err(debug)?,
                expired,
            ),
            (
                "Loyalty V2 page beyond the 300-row limit",
                &[9, wire::CAPABILITY, LOYALTY_V2],
                wire::COMMAND_QUERY,
                wire::encode_query(
                    HighscoresQuery {
                        page: 7,
                        snapshot_id: 1_u64 << 63,
                        ..loyalty
                    },
                    None,
                )
                .map_err(debug)?,
                0,
            ),
            (
                "typed unknown world",
                supported,
                wire::COMMAND_QUERY,
                wire::encode_query(
                    HighscoresQuery {
                        world: Some(unknown),
                        ..query
                    },
                    Some(wire::WorldType::Open),
                )
                .map_err(debug)?,
                0,
            ),
            (
                "unknown world on legacy query",
                supported,
                LEGACY_QUERY,
                encode_highscores_query(HighscoresQuery {
                    world: Some(unknown),
                    ..query
                })
                .map_err(debug)?,
                0,
            ),
            (
                "snapshot token from another world",
                supported,
                LEGACY_QUERY,
                encode_highscores_query(HighscoresQuery {
                    world: Some(unknown),
                    snapshot_id,
                    ..query
                })
                .map_err(debug)?,
                expired,
            ),
            (
                "unpublished category",
                supported,
                LEGACY_QUERY,
                encode_highscores_query(HighscoresQuery {
                    category: 99,
                    ..query
                })
                .map_err(debug)?,
                not_supported,
            ),
            (
                "supported category without an active snapshot",
                supported,
                LEGACY_QUERY,
                encode_highscores_query(HighscoresQuery {
                    category: 2,
                    ..query
                })
                .map_err(debug)?,
                0,
            ),
        ];
        for (index, (case, selected, command, payload, code)) in cases.iter().enumerate() {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offers, selected).ok_or("select capabilities")?;
            let frame = exchange_frame(
                &owner,
                &mut admitted,
                u64::try_from(index)? + 1,
                *command,
                payload,
            )
            .await?;
            assert_rejection(&frame, *code, case)?;
        }

        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, supported).ok_or("select catalogue")?;
        let command_id = u64::try_from(cases.len())? + 1;
        let frame = exchange_frame(
            &owner,
            &mut admitted,
            command_id,
            wire::COMMAND_QUERY,
            &typed,
        )
        .await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        let result = decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.status, CommandStatus::Accepted);
        let page = decode_highscores_result(result.payload).map_err(debug)?;
        assert_eq!(page.snapshot_id, snapshot_id);
        assert_eq!(page.world.map(|id| *id.as_bytes()), Some(*world.as_bytes()));
        assert!(!page.rows.is_empty());

        // Break the real holder's page SELECT after proving the same request can read it.
        sqlx::query("ALTER TABLE game_world_highscore_rows RENAME TO unavailable_highscore_rows")
            .execute(&h.pool)
            .await?;
        let failed = exchange_frame(
            &owner,
            &mut admitted,
            command_id + 1,
            wire::COMMAND_QUERY,
            &typed,
        )
        .await;
        sqlx::query("ALTER TABLE unavailable_highscore_rows RENAME TO game_world_highscore_rows")
            .execute(&h.pool)
            .await?;
        assert_rejection(&failed?, 0, "holder SQL failure")?;

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!(
            "POSTGRES_CASE_COMPLETED highscores_refuse_invalid_requests_and_unavailable_world_reads_without_rows"
        );
        Ok(())
    })
}

fn assert_rejection(frame: &[u8], code: u32, case: &str) -> TestResult {
    let envelope = decode_wire_envelope(frame).map_err(debug)?;
    assert_eq!(
        envelope.message_type(),
        MessageType::CommandResult,
        "{case}"
    );
    let result = decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.status, CommandStatus::Rejected, "{case}");
    assert_eq!(result.error_code, code, "{case}");
    assert!(
        result.payload.is_empty(),
        "{case}: refusal contained a payload"
    );
    Ok(())
}
