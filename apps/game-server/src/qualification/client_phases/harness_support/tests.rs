use super::*;
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
use oteryn_protocol_oteryn::{encode_command_result, encode_state_delta, logout};

#[tokio::test]
async fn busy_retry_logs_each_attempt_and_stops_at_five() -> TestResult {
    let mut attempts = 0;
    let mut logs = Vec::new();
    let reply = retry_busy_observed(
        "cast",
        |reply| *reply == LogoutResult::Busy,
        async || {
            attempts += 1;
            Ok(RetryAttempt {
                reply: LogoutResult::Busy,
                state_unchanged: true,
                server_ts: 100 + attempts,
            })
        },
        |line| logs.push(line.to_owned()),
    )
    .await?;
    assert_eq!(reply, LogoutResult::Busy);
    assert_eq!(
        logs,
        (1..=5)
            .map(|attempt| format!(
                "RETRY step=cast attempt={attempt} server_ts={}",
                100 + attempt
            ))
            .collect::<Vec<_>>()
    );
    Ok(())
}

#[tokio::test]
async fn busy_retry_returns_first_terminal_reply_or_error() -> TestResult {
    let busy = |reply: &LogoutResult| *reply == LogoutResult::Busy;
    let mut attempts = 0;
    let reply = retry_busy("move", busy, async || {
        attempts += 1;
        Ok(RetryAttempt {
            reply: if attempts == 1 {
                LogoutResult::Busy
            } else {
                LogoutResult::Accepted
            },
            state_unchanged: true,
            server_ts: 200,
        })
    })
    .await?;
    assert_eq!(reply, LogoutResult::Accepted);
    assert_eq!(attempts, 2);

    let mut attempts = 0;
    let reply = retry_busy("move", busy, async || {
        attempts += 1;
        Ok(RetryAttempt {
            reply: LogoutResult::Busy,
            state_unchanged: false,
            server_ts: 201,
        })
    })
    .await?;
    assert_eq!(reply, LogoutResult::Busy);
    assert_eq!(attempts, 1);

    let reply = retry_busy("move", busy, async || Err("transport closed".into())).await;
    assert_eq!(
        reply.err().map(|error| error.to_string()).as_deref(),
        Some("transport closed")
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
            }]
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
        let result = drain_through_logout(&mut wire.as_slice(), 9, &allowed).await;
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
