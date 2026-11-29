use super::*;
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
use oteryn_protocol_oteryn::{encode_command_result, encode_state_delta, logout};

fn early_step() -> (StepState, StepState, RefusedStepClock) {
    let before = StepState {
        position: ActorPosition {
            x: 10,
            y: 20,
            floor: 7,
        },
        sequence: 41,
    };
    let after = StepState {
        sequence: 42,
        ..before
    };
    let clock = RefusedStepClock {
        last_step_ns: 100,
        duration_ns: 50,
        received_ns: 149,
        before_ns: 150,
        after_ns: 150,
    };
    (before, after, clock)
}

#[test]
fn too_early_requires_unchanged_position_publications_and_step_clock() -> TestResult {
    let (before, after, clock) = early_step();
    verify_too_early(before, after, 42, clock)?;
    let moved = StepState {
        position: ActorPosition {
            x: 11,
            ..after.position
        },
        ..after
    };
    for (visible, result_sequence, observed_clock, reason) in [
        (moved, 42, clock, "TooEarly changed actor position"),
        (
            StepState {
                sequence: 43,
                ..after
            },
            43,
            clock,
            "TooEarly changed server-sequenced state",
        ),
        (
            after,
            42,
            RefusedStepClock {
                after_ns: 151,
                ..clock
            },
            "TooEarly changed the server step clock",
        ),
    ] {
        assert_eq!(
            verify_too_early(before, visible, result_sequence, observed_clock)
                .err()
                .map(|error| error.to_string())
                .as_deref(),
            Some(reason)
        );
    }
    Ok(())
}

#[test]
fn too_early_on_a_ready_step_cannot_retry() {
    let (before, after, clock) = early_step();
    for received_ns in [150, 151] {
        assert_eq!(
            verify_too_early(
                before,
                after,
                42,
                RefusedStepClock {
                    received_ns,
                    ..clock
                }
            )
            .err()
            .map(|error| error.to_string())
            .as_deref(),
            Some("TooEarly refused a step already ready on the server clock")
        );
    }
}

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
