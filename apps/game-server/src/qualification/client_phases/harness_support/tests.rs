use super::*;
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, encode_command_result, encode_state_delta, logout,
};

#[tokio::test]
async fn mechanic_logout_observes_exactly_one_reply() -> TestResult {
    for (status, result) in [
        (CommandStatus::Rejected, Some(LogoutResult::Busy)),
        (CommandStatus::Rejected, None),
        (CommandStatus::Accepted, Some(LogoutResult::Accepted)),
    ] {
        let mut requests = 0;
        let outcome = mechanic_logout_once(async || {
            requests += 1;
            Ok(LogoutOutcome {
                command_id: 14,
                status,
                result,
                result_server_sequence: 27,
            })
        })
        .await;
        assert_eq!(requests, 1);
        let detail = if result == Some(LogoutResult::Busy) {
            let error = outcome.err().ok_or("accepted a Busy mechanic logout")?;
            let detail = error.to_string();
            assert!(detail.contains("mechanic logout refused Busy on first attempt"));
            detail
        } else {
            let (actual, detail, attempts, timed_out) = outcome?;
            assert_eq!(actual, result);
            assert_eq!(attempts, 1);
            assert!(!timed_out);
            detail
        };
        assert!(detail.contains("command_id: 14"));
        assert!(detail.contains("result_server_sequence: 27"));
    }
    Ok(())
}

#[tokio::test]
async fn busy_retry_uses_fresh_ids_and_retains_every_attempt() -> TestResult {
    let mut ids = Vec::new();
    let mut logs = Vec::new();
    let attempts = retry_busy_observed(
        "cast",
        100,
        14,
        async |id| {
            ids.push(id);
            Ok(RetryAttempt {
                frame: encode_command_result(
                    1,
                    id + 10,
                    id,
                    CommandStatus::Rejected,
                    COMMAND_BUSY_REFUSAL,
                )?,
                state_unchanged: true,
                server_ts: id + 100,
            })
        },
        |line| logs.push(line.to_owned()),
    )
    .await?;
    assert_eq!(ids, [14, 15, 16, 17, 18]);
    assert_eq!(attempts.len(), 5);
    assert_eq!(logs.len(), 5);
    for (index, log) in logs.iter().enumerate() {
        let id = 14 + index;
        assert!(log.contains(&format!(
            "command_id={id} server_sequence={} server_ts={}",
            id + 10,
            id + 100
        )));
        assert!(log.contains("refusal=CommandResultView"));
    }
    Ok(())
}

#[tokio::test]
async fn busy_retry_stops_on_logout_collateral_or_nonbusy() -> TestResult {
    for (kind, status, payload, unchanged) in [
        (
            logout::COMMAND_TYPE_LOGOUT_INTENT,
            CommandStatus::Rejected,
            COMMAND_BUSY_REFUSAL,
            true,
        ),
        (100, CommandStatus::Rejected, COMMAND_BUSY_REFUSAL, false),
        (100, CommandStatus::Rejected, &[][..], true),
        (
            100,
            CommandStatus::DuplicateReplay,
            COMMAND_BUSY_REFUSAL,
            true,
        ),
        (100, CommandStatus::Accepted, &[][..], true),
    ] {
        let attempts = retry_busy("move", kind, 14, async |id| {
            assert_eq!(id, 14);
            Ok(RetryAttempt {
                frame: encode_command_result(1, 27, id, status, payload)?,
                state_unchanged: unchanged,
                server_ts: 200,
            })
        })
        .await?;
        assert_eq!(attempts.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn busy_retry_rejects_a_reply_reusing_the_previous_id() -> TestResult {
    let result = retry_busy("cast", 100, 14, async |_| {
        Ok(RetryAttempt {
            frame: encode_command_result(1, 27, 14, CommandStatus::Rejected, COMMAND_BUSY_REFUSAL)?,
            state_unchanged: true,
            server_ts: 200,
        })
    })
    .await;
    assert!(
        result
            .err()
            .ok_or("accepted stale command ID")?
            .to_string()
            .contains("expected command 15, got 14")
    );
    Ok(())
}

fn delta(seq: u64, domain: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
    Ok(encode_state_delta(
        1,
        seq,
        domain,
        seq - 1,
        seq,
        1,
        payload,
    )?)
}

fn logout_reply(seq: u64) -> TestResult<Vec<u8>> {
    Ok(encode_command_result(
        1,
        seq,
        9,
        CommandStatus::Accepted,
        &logout::encode_logout_result(LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?,
    )?)
}

#[tokio::test]
async fn drain_keeps_every_frame_through_logout() -> TestResult {
    let frames = vec![
        delta(2, 18, b"clock")?,
        delta(3, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
        logout_reply(4)?,
    ];
    use oteryn_dev_client::native_session::write_frame;

    let next = logout_reply(5)?;
    let mut wire = Vec::new();
    for frame in frames.iter().chain(std::iter::once(&next)) {
        write_frame(&mut wire, frame).await?;
    }
    let mut framed_next = Vec::new();
    write_frame(&mut framed_next, &next).await?;
    let mut stream = wire.as_slice();
    assert_eq!(
        drain_through_logout_with_capacity(
            &mut stream,
            9,
            &[AllowedDelta {
                domain: STATE_DOMAIN_CHARACTER_INVENTORY,
                delta_type: 1,
                payload: b"expected",
            }],
            &mut capacity_assertions(&[])?,
            None,
        )
        .await?,
        frames
    );
    assert_eq!(stream, framed_next);
    Ok(())
}

#[tokio::test]
async fn drain_rejects_extra_deltas_late_replies_and_missing_logout() -> TestResult {
    let allowed = [AllowedDelta {
        domain: STATE_DOMAIN_CHARACTER_INVENTORY,
        delta_type: 1,
        payload: b"expected",
    }];
    for (frames, cause) in [
        (
            vec![delta(2, STATE_DOMAIN_CHARACTER_INVENTORY, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_CONTAINER_VIEWS, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_OPEN_CONTAINER, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_QUEST_LOG, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![
                delta(2, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
                delta(3, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
            ],
            "duplicate delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_NPC_CONVERSATION, b"late")?],
            "late NPC reply",
        ),
        (
            vec![delta(2, STATE_DOMAIN_NPC_TRADE_WINDOW, b"late")?],
            "late NPC reply",
        ),
        (
            vec![encode_command_result(
                1,
                2,
                8,
                CommandStatus::Accepted,
                b"late",
            )?],
            "late command reply",
        ),
        (vec![], "logout reply was not received"),
    ] {
        let mut wire = Vec::new();
        for frame in &frames {
            oteryn_dev_client::native_session::write_frame(&mut wire, frame).await?;
        }
        let result = drain_through_logout(
            &mut wire.as_slice(),
            9,
            &allowed,
            &mut capacity_assertions(&[])?,
            None,
        )
        .await;
        let error = result.err().ok_or("accepted invalid logout tail")?;
        assert!(error.to_string().contains(cause), "{error}");
    }
    Ok(())
}

#[test]
fn exact_actor_requires_identity_generation_kind_and_case_sensitive_name() -> TestResult {
    let npc = WorldSpatialEntity {
        motion: None,
        display_name: Some(EntityDisplayName::new("Oressa").map_err(|error| format!("{error:?}"))?),
        kind: EntityKind::Npc,
        entity: EntityRef {
            identity: [1; 16],
            generation: 7,
        },
        position: ActorPosition {
            x: 7,
            y: 5,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::North,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let stale = WorldSpatialEntity {
        entity: EntityRef {
            generation: 6,
            ..npc.entity
        },
        ..npc
    };
    let creature = WorldSpatialEntity {
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [2; 16],
            ..npc.entity
        },
        ..npc
    };
    let player = WorldSpatialEntity {
        kind: EntityKind::Player,
        ..npc
    };
    let nameless = WorldSpatialEntity {
        display_name: None,
        ..npc
    };

    assert_eq!(
        exact_visible_actor([&stale, &creature, &npc], npc.entity, "Oressa")?,
        &npc
    );
    assert_eq!(
        exact_visible_actor([&creature], creature.entity, "Oressa")?,
        &creature
    );
    assert!(exact_visible_actor([&npc], npc.entity, "oressa").is_err());
    assert!(exact_visible_actor([&stale], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&player], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&nameless], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&npc, &npc], npc.entity, "Oressa").is_err());
    Ok(())
}

fn capacity_assertions(capabilities: &[u32]) -> TestResult<CapacityAssertions> {
    CapacityAssertions::new(
        capabilities,
        InventoryCapacity {
            capacity: 600,
            free: 500,
        },
        100,
        2,
    )
}

#[tokio::test]
async fn drain_rejects_unexplained_capacity_change() -> TestResult {
    use oteryn_dev_client::native_session::write_frame;

    let frames = [
        capacity_delta(2, 500)?,
        delta(3, 18, b"clock")?,
        capacity_delta(4, 400)?,
        logout_reply(5)?,
    ];
    let mut wire = Vec::new();
    for frame in &frames {
        write_frame(&mut wire, frame).await?;
    }
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    let error =
        drain_through_logout_with_capacity(&mut wire.as_slice(), 9, &[], &mut capacity, None)
            .await
            .err()
            .ok_or("accepted unexplained capacity change")?;
    assert!(error.to_string().contains("unexplained capacity change"));

    let accepted = encode_command_result(1, 3, 8, CommandStatus::Accepted, b"")?;
    let change = || CapacityChange::from_command(&accepted, 8, 100);
    let too_late = encode_command_result(1, 4, 8, CommandStatus::Accepted, b"")?;
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    let error = drain_through_logout_with_capacity(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity,
        Some(CapacityChange::from_command(&too_late, 8, 100)?),
    )
    .await
    .err()
    .ok_or("accepted a capacity frame at its command barrier")?;
    assert!(error.to_string().contains("unexplained capacity change"));
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    assert_eq!(
        drain_through_logout_with_capacity(
            &mut wire.as_slice(),
            9,
            &[],
            &mut capacity,
            Some(change()?)
        )
        .await?,
        frames
    );

    let mut wire = Vec::new();
    write_frame(&mut wire, &capacity_delta(2, 400)?).await?;
    let error = drain_through_logout_with_capacity(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?,
        Some(change()?),
    )
    .await
    .err()
    .ok_or("accepted capacity differing from committed admission")?;
    assert!(
        error
            .to_string()
            .contains("differs from committed admission capacity")
    );
    Ok(())
}

fn capacity_delta(seq: u64, free: u32) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar,
        encode_world_spatial_entities_sidecar_delta,
    };
    let payload = encode_world_spatial_entities_sidecar_delta(
        [1; 32],
        ActorPosition {
            x: 7,
            y: 5,
            floor: 0,
        },
        &DeltaSidecar::InventoryCapacity(InventoryCapacity {
            capacity: 600,
            free,
        }),
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(encode_state_delta(
        1,
        seq,
        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        seq - 1,
        seq,
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &payload,
    )?)
}

#[test]
fn route_occupant_rejects_empty_tile_and_unexpected_motion() -> TestResult {
    let actor = EntityRef {
        identity: [7; 16],
        generation: 4,
    };
    assert!(route_occupant(true, []).is_err());
    assert!(route_occupant(false, [actor]).is_err());
    assert_eq!(route_occupant(true, [actor])?, actor);
    Ok(())
}

#[test]
fn migrated_rows_keep_shared_logout_and_route_assertions() {
    for (source, expected) in [
        (include_str!("../full_row_g01.rs"), 2),
        (include_str!("../full_row_g07.rs"), 1),
        (include_str!("../full_row_g17.rs"), 1),
        (include_str!("../full_row_g27.rs"), 2),
        (include_str!("../client_row_w10.rs"), 1),
    ] {
        assert_eq!(
            source.matches("harness_support::asserted_logout(").count(),
            expected
        );
        assert!(!source.contains(".logout().await"));
    }
    let world = include_str!("../world.rs");
    let walk = world
        .split("async fn walk_with_landing_budget(")
        .nth(1)
        .and_then(|body| body.split("async fn ").next())
        .unwrap_or_default();
    assert!(walk.contains("harness_support::route_occupant("));
    assert!(!walk.contains("step_retrying("));
}

#[tokio::test]
async fn capacity_negotiation_requires_the_admission_frame() -> TestResult {
    let mut wire = Vec::new();
    oteryn_dev_client::native_session::write_frame(&mut wire, &logout_reply(2)?).await?;
    let error = drain_through_logout_with_capacity(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?,
        None,
    )
    .await
    .err()
    .ok_or("accepted missing admission capacity")?;
    assert!(
        error
            .to_string()
            .contains("missing admission capacity frame")
    );
    Ok(())
}

#[test]
fn recovery_evidence_requires_the_exact_session_and_event() {
    let line = "trace=abcd-12 event=logout_fence_recovered detail=\"session=specific\"";
    assert_eq!(logout_recovery_trace(line, "specific"), Some("abcd-12"));
    assert_eq!(logout_recovery_trace(line, "spec"), None);
    assert_eq!(
        logout_recovery_trace("trace=abcd event=other session=specific", "specific"),
        None
    );
}

#[test]
fn damage_oracle_requires_exact_correlation_and_value() -> TestResult {
    let key = DamageKey {
        target: EntityRef {
            identity: [4; 16],
            generation: 3,
        },
        command_id: std::num::NonZeroU64::new(18),
        server_sequence: 40,
    };
    let value = DamageValue::Hp {
        before: 100,
        after: 88,
    };
    let record = ServerDamageEvidence { key, value };
    server_damage_oracle(key, value, &[record])?;
    assert!(server_damage_oracle(key, value, &[record, record]).is_err());
    assert!(server_damage_oracle(key, DamageValue::Hit(12), &[record]).is_err());
    for wrong in [
        DamageKey {
            command_id: std::num::NonZeroU64::new(19),
            ..key
        },
        DamageKey {
            server_sequence: 41,
            ..key
        },
        DamageKey {
            target: EntityRef {
                generation: 4,
                ..key.target
            },
            ..key
        },
    ] {
        assert!(server_damage_oracle(wrong, value, &[record]).is_err());
    }
    Ok(())
}

#[path = "audit_inventory.rs"]
mod audit_inventory;

#[tokio::test]
async fn production_replay_rejects_empty_or_malformed_capture_before_ui() -> TestResult {
    use oteryn_dev_client::native_session::{Admission, CharacterId};
    // Unit-test metadata only. The replay helper takes the live admission parameters
    // from its caller and never generates an identity.
    let character = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: CharacterId::decode(&character)?,
        admission_material: b"unit-test",
        client_build_id: "unit-test",
        supported_capabilities: &[],
        deadline: Duration::from_secs(1),
    };
    let mut calls = 0;
    for wire in [&[][..], &[0, 0, 0, 0][..]] {
        let result = replay_production_path(wire, &[1], admission, async |_| {
            calls += 1;
            Ok(())
        })
        .await;
        assert!(result.is_err());
    }
    assert_eq!(calls, 0);
    Ok(())
}

#[test]
fn damage_oracle_requires_exact_correlation_and_value_integrated() -> TestResult {
    let key = DamageKey {
        target: EntityRef {
            identity: [4; 16],
            generation: 3,
        },
        command_id: std::num::NonZeroU64::new(18),
        server_sequence: 40,
    };
    let value = DamageValue::Hp {
        before: 100,
        after: 88,
    };
    let record = ServerDamageEvidence { key, value };
    server_damage_oracle(key, value, &[record])?;
    assert!(server_damage_oracle(key, value, &[record, record]).is_err());
    assert!(server_damage_oracle(key, DamageValue::Hit(12), &[record]).is_err());
    for wrong in [
        DamageKey {
            command_id: std::num::NonZeroU64::new(19),
            ..key
        },
        DamageKey {
            server_sequence: 41,
            ..key
        },
        DamageKey {
            target: EntityRef {
                generation: 4,
                ..key.target
            },
            ..key
        },
    ] {
        assert!(server_damage_oracle(wrong, value, &[record]).is_err());
    }
    Ok(())
}
use super::*;
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
use oteryn_protocol_oteryn::{encode_command_result, encode_state_delta, logout};

#[tokio::test]
async fn mechanic_logout_observes_exactly_one_reply() -> TestResult {
    for (status, result) in [
        (CommandStatus::Rejected, Some(LogoutResult::Busy)),
        (CommandStatus::Rejected, None),
        (CommandStatus::Accepted, Some(LogoutResult::Accepted)),
    ] {
        let mut requests = 0;
        let outcome = mechanic_logout_once(async || {
            requests += 1;
            Ok(LogoutOutcome {
                command_id: 14,
                status,
                result,
                result_server_sequence: 27,
            })
        })
        .await;
        assert_eq!(requests, 1);
        let detail = if result == Some(LogoutResult::Busy) {
            let error = outcome.err().ok_or("accepted a Busy mechanic logout")?;
            let detail = error.to_string();
            assert!(detail.contains("mechanic logout refused Busy on first attempt"));
            detail
        } else {
            let (actual, detail, attempts, timed_out) = outcome?;
            assert_eq!(actual, result);
            assert_eq!(attempts, 1);
            assert!(!timed_out);
            detail
        };
        assert!(detail.contains("command_id: 14"));
        assert!(detail.contains("result_server_sequence: 27"));
    }
    Ok(())
}

fn busy_collect_reply() -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::boss_rewards::{
        BossRewardStatus, CollectReply, encode_collect_reply,
    };
    encode_collect_reply(&CollectReply {
        status: BossRewardStatus::Busy,
        moved: 0,
        remaining: 0,
    })
    .map_err(|error| format!("{error:?}").into())
}

const COLLECT: u32 = oteryn_protocol_oteryn::boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL;

#[tokio::test]
async fn busy_retry_uses_fresh_ids_and_retains_every_attempt() -> TestResult {
    let payload = busy_collect_reply()?;
    let mut ids = Vec::new();
    let mut logs = Vec::new();
    let attempts = retry_busy_observed(
        "collect",
        COLLECT,
        14,
        async |id| {
            ids.push(id);
            Ok(RetryAttempt {
                frame: encode_command_result(1, id + 10, id, CommandStatus::Accepted, &payload)?,
                state_unchanged: true,
                server_ts: id + 100,
            })
        },
        |line| logs.push(line.to_owned()),
    )
    .await?;
    assert_eq!(ids, [14, 15, 16, 17, 18]);
    assert_eq!(attempts.len(), 5);
    assert_eq!(logs.len(), 5);
    for (index, log) in logs.iter().enumerate() {
        let id = 14 + index;
        assert!(log.contains(&format!(
            "command_id={id} server_sequence={} server_ts={}",
            id + 10,
            id + 100
        )));
        assert!(log.contains("refusal=CommandResultView"));
    }
    Ok(())
}

#[tokio::test]
async fn busy_retry_stops_on_logout_collateral_or_nonbusy() -> TestResult {
    let busy = busy_collect_reply()?;
    for (kind, status, payload, unchanged) in [
        (
            logout::COMMAND_TYPE_LOGOUT_INTENT,
            CommandStatus::Accepted,
            busy.as_slice(),
            true,
        ),
        (COLLECT, CommandStatus::Accepted, busy.as_slice(), false),
        (COLLECT, CommandStatus::Rejected, &[][..], true),
        (COLLECT, CommandStatus::Rejected, busy.as_slice(), true),
        (
            COLLECT,
            CommandStatus::DuplicateReplay,
            busy.as_slice(),
            true,
        ),
        (COLLECT, CommandStatus::Accepted, &[][..], true),
    ] {
        let attempts = retry_busy("move", kind, 14, async |id| {
            assert_eq!(id, 14);
            Ok(RetryAttempt {
                frame: encode_command_result(1, 27, id, status, payload)?,
                state_unchanged: unchanged,
                server_ts: 200,
            })
        })
        .await?;
        assert_eq!(attempts.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn busy_retry_rejects_a_reply_reusing_the_previous_id() -> TestResult {
    let payload = busy_collect_reply()?;
    let result = retry_busy("collect", COLLECT, 14, async |_| {
        Ok(RetryAttempt {
            frame: encode_command_result(1, 27, 14, CommandStatus::Accepted, &payload)?,
            state_unchanged: true,
            server_ts: 200,
        })
    })
    .await;
    assert!(
        result
            .err()
            .ok_or("accepted stale command ID")?
            .to_string()
            .contains("expected command 15, got 14")
    );
    Ok(())
}

fn delta(seq: u64, domain: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
    Ok(encode_state_delta(
        1,
        seq,
        domain,
        seq - 1,
        seq,
        1,
        payload,
    )?)
}

fn logout_reply(seq: u64) -> TestResult<Vec<u8>> {
    Ok(encode_command_result(
        1,
        seq,
        9,
        CommandStatus::Accepted,
        &logout::encode_logout_result(LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?,
    )?)
}

#[tokio::test]
async fn drain_keeps_every_frame_through_logout() -> TestResult {
    let frames = vec![
        delta(2, 18, b"clock")?,
        delta(3, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
        logout_reply(4)?,
    ];
    use oteryn_dev_client::native_session::write_frame;

    let next = logout_reply(5)?;
    let mut wire = Vec::new();
    for frame in frames.iter().chain(std::iter::once(&next)) {
        write_frame(&mut wire, frame).await?;
    }
    let mut framed_next = Vec::new();
    write_frame(&mut framed_next, &next).await?;
    let mut stream = wire.as_slice();
    assert_eq!(
        drain_through_logout(
            &mut stream,
            9,
            &[AllowedDelta {
                domain: STATE_DOMAIN_CHARACTER_INVENTORY,
                delta_type: 1,
                payload: b"expected",
            }],
            &mut capacity_assertions(&[])?,
            None,
        )
        .await?,
        frames
    );
    assert_eq!(stream, framed_next);
    Ok(())
}

#[tokio::test]
async fn drain_rejects_extra_deltas_late_replies_and_missing_logout() -> TestResult {
    let allowed = [AllowedDelta {
        domain: STATE_DOMAIN_CHARACTER_INVENTORY,
        delta_type: 1,
        payload: b"expected",
    }];
    for (frames, cause) in [
        (
            vec![delta(2, STATE_DOMAIN_CHARACTER_INVENTORY, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_CONTAINER_VIEWS, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_OPEN_CONTAINER, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_QUEST_LOG, b"wrong")?],
            "unexpected delta",
        ),
        (
            vec![
                delta(2, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
                delta(3, STATE_DOMAIN_CHARACTER_INVENTORY, b"expected")?,
            ],
            "duplicate delta",
        ),
        (
            vec![delta(2, STATE_DOMAIN_NPC_CONVERSATION, b"late")?],
            "late NPC reply",
        ),
        (
            vec![delta(2, STATE_DOMAIN_NPC_TRADE_WINDOW, b"late")?],
            "late NPC reply",
        ),
        (
            vec![encode_command_result(
                1,
                2,
                8,
                CommandStatus::Accepted,
                b"late",
            )?],
            "late command reply",
        ),
        (vec![], "logout reply was not received"),
    ] {
        let mut wire = Vec::new();
        for frame in &frames {
            oteryn_dev_client::native_session::write_frame(&mut wire, frame).await?;
        }
        let result = drain_through_logout(
            &mut wire.as_slice(),
            9,
            &allowed,
            &mut capacity_assertions(&[])?,
            None,
        )
        .await;
        let error = result.err().ok_or("accepted invalid logout tail")?;
        assert!(error.to_string().contains(cause), "{error}");
    }
    Ok(())
}

#[test]
fn exact_actor_requires_identity_generation_kind_and_case_sensitive_name() -> TestResult {
    let npc = WorldSpatialEntity {
        motion: None,
        display_name: Some(EntityDisplayName::new("Oressa").map_err(|error| format!("{error:?}"))?),
        kind: EntityKind::Npc,
        entity: EntityRef {
            identity: [1; 16],
            generation: 7,
        },
        position: ActorPosition {
            x: 7,
            y: 5,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::North,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let stale = WorldSpatialEntity {
        entity: EntityRef {
            generation: 6,
            ..npc.entity
        },
        ..npc
    };
    let creature = WorldSpatialEntity {
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [2; 16],
            ..npc.entity
        },
        ..npc
    };
    let player = WorldSpatialEntity {
        kind: EntityKind::Player,
        ..npc
    };
    let nameless = WorldSpatialEntity {
        display_name: None,
        ..npc
    };

    assert_eq!(
        exact_visible_actor([&stale, &creature, &npc], npc.entity, "Oressa")?,
        &npc
    );
    assert_eq!(
        exact_visible_actor([&creature], creature.entity, "Oressa")?,
        &creature
    );
    assert!(exact_visible_actor([&npc], npc.entity, "oressa").is_err());
    assert!(exact_visible_actor([&stale], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&player], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&nameless], npc.entity, "Oressa").is_err());
    assert!(exact_visible_actor([&npc, &npc], npc.entity, "Oressa").is_err());
    Ok(())
}

fn capacity_assertions(capabilities: &[u32]) -> TestResult<CapacityAssertions> {
    CapacityAssertions::new(
        capabilities,
        InventoryCapacity {
            capacity: 600,
            free: 500,
        },
        100,
        2,
    )
}

#[tokio::test]
async fn drain_rejects_unexplained_capacity_change() -> TestResult {
    use oteryn_dev_client::native_session::write_frame;

    let frames = [
        capacity_delta(2, 500)?,
        delta(3, 18, b"clock")?,
        capacity_delta(4, 400)?,
        logout_reply(5)?,
    ];
    let mut wire = Vec::new();
    for frame in &frames {
        write_frame(&mut wire, frame).await?;
    }
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    let error = drain_through_logout(&mut wire.as_slice(), 9, &[], &mut capacity, None)
        .await
        .err()
        .ok_or("accepted unexplained capacity change")?;
    assert!(error.to_string().contains("unexplained capacity change"));

    let accepted = encode_command_result(1, 3, 8, CommandStatus::Accepted, b"")?;
    let change = || CapacityChange::from_command(&accepted, 8, 100);
    let too_late = encode_command_result(1, 4, 8, CommandStatus::Accepted, b"")?;
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    let error = drain_through_logout(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity,
        Some(CapacityChange::from_command(&too_late, 8, 100)?),
    )
    .await
    .err()
    .ok_or("accepted a capacity frame at its command barrier")?;
    assert!(error.to_string().contains("unexplained capacity change"));
    let mut capacity = capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?;
    assert_eq!(
        drain_through_logout(&mut wire.as_slice(), 9, &[], &mut capacity, Some(change()?)).await?,
        frames
    );

    let mut wire = Vec::new();
    write_frame(&mut wire, &capacity_delta(2, 400)?).await?;
    let error = drain_through_logout(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?,
        Some(change()?),
    )
    .await
    .err()
    .ok_or("accepted capacity differing from committed admission")?;
    assert!(
        error
            .to_string()
            .contains("differs from committed admission capacity")
    );
    Ok(())
}

fn capacity_delta(seq: u64, free: u32) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar,
        encode_world_spatial_entities_sidecar_delta,
    };
    let payload = encode_world_spatial_entities_sidecar_delta(
        [1; 32],
        ActorPosition {
            x: 7,
            y: 5,
            floor: 0,
        },
        &DeltaSidecar::InventoryCapacity(InventoryCapacity {
            capacity: 600,
            free,
        }),
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(encode_state_delta(
        1,
        seq,
        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        seq - 1,
        seq,
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &payload,
    )?)
}

#[test]
fn route_occupant_rejects_empty_tile_and_unexpected_motion() -> TestResult {
    let actor = EntityRef {
        identity: [7; 16],
        generation: 4,
    };
    assert!(route_occupant(true, []).is_err());
    assert!(route_occupant(false, [actor]).is_err());
    assert_eq!(route_occupant(true, [actor])?, actor);
    Ok(())
}

#[test]
fn w03_uses_shared_logout_and_route_assertions() {
    let full = include_str!("../full_row_w03.rs");
    let client = include_str!("../client_row_w03.rs");
    assert_eq!(full.matches("harness_support::asserted_logout(").count(), 2);
    assert_eq!(
        client.matches("harness_support::asserted_logout(").count(),
        3
    );
    assert!(full.contains("harness_support::walk_exact("));
}

#[tokio::test]
async fn capacity_negotiation_requires_the_admission_frame() -> TestResult {
    let mut wire = Vec::new();
    oteryn_dev_client::native_session::write_frame(&mut wire, &logout_reply(2)?).await?;
    let error = drain_through_logout(
        &mut wire.as_slice(),
        9,
        &[],
        &mut capacity_assertions(&[CAPABILITY_INVENTORY_CAPACITY_V1])?,
        None,
    )
    .await
    .err()
    .ok_or("accepted missing admission capacity")?;
    assert!(
        error
            .to_string()
            .contains("missing admission capacity frame")
    );
    Ok(())
}

#[test]
fn recovery_evidence_requires_the_exact_session_and_event() {
    let line = "trace=abcd-12 event=logout_fence_recovered detail=\"session=specific\"";
    assert_eq!(logout_recovery_trace(line, "specific"), Some("abcd-12"));
    assert_eq!(logout_recovery_trace(line, "spec"), None);
    assert_eq!(
        logout_recovery_trace("trace=abcd event=other session=specific", "specific"),
        None
    );
}

#[test]
fn damage_oracle_requires_exact_correlation_and_value() -> TestResult {
    let key = DamageKey {
        target: EntityRef {
            identity: [4; 16],
            generation: 3,
        },
        command_id: 18,
        server_sequence: 40,
    };
    let value = DamageValue::Hp {
        before: 100,
        after: 88,
    };
    let record = ServerDamageEvidence { key, value };
    server_damage_oracle(key, value, &[record])?;
    assert!(server_damage_oracle(key, value, &[record, record]).is_err());
    assert!(server_damage_oracle(key, DamageValue::Hit(12), &[record]).is_err());
    for wrong in [
        DamageKey {
            command_id: 19,
            ..key
        },
        DamageKey {
            server_sequence: 41,
            ..key
        },
        DamageKey {
            target: EntityRef {
                generation: 4,
                ..key.target
            },
            ..key
        },
    ] {
        assert!(server_damage_oracle(wrong, value, &[record]).is_err());
    }
    Ok(())
}

#[path = "audit_inventory.rs"]
mod audit_inventory;

#[tokio::test]
async fn production_replay_rejects_empty_or_malformed_capture_before_ui() -> TestResult {
    use oteryn_dev_client::native_session::{Admission, CharacterId};
    // Unit-test metadata only. The replay helper takes the live admission parameters
    // from its caller and never generates an identity.
    let character = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: CharacterId::decode(&character)?,
        admission_material: b"unit-test",
        client_build_id: "unit-test",
        supported_capabilities: &[],
        deadline: Duration::from_secs(1),
    };
    let mut calls = 0;
    for wire in [&[][..], &[0, 0, 0, 0][..]] {
        let result = replay_production_path(wire, &[1], admission, async |_| {
            calls += 1;
            Ok(())
        })
        .await;
        assert!(result.is_err());
    }
    assert_eq!(calls, 0);
    Ok(())
}
