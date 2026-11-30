//! W17 client replay: the Svargrond catalogue, the arena status, the `WrongState` Advance refusal
//! and the Tibiadrome status/enter replies the server sent enter the native arena panel through
//! `request` and `apply_result` (`protocol.rs`), which decode them with the production arena
//! codecs and store them in `ArenaPanel`. A refused or malformed reply leaves the panel unchanged.
use super::*;
use oteryn_client_runtime::arena::{
    self, ArenaAction, ArenaChallenge, ArenaDisposition, ArenaRank, ArenaResult, ArenaState,
    DromeResult,
};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_protocol_oteryn::{Direction, MessageType, decode_command_result, decode_wire_envelope};

type BoxError = Box<dyn std::error::Error>;

struct Capture {
    rotation_ends: u32,
    catalogue: GatedCommandResult,
    status: GatedCommandResult,
    advance: GatedCommandResult,
    arena_after: GatedCommandResult,
    drome_status: GatedCommandResult,
    drome_enter: GatedCommandResult,
    drome_after: GatedCommandResult,
    relog_status: GatedCommandResult,
    relog_drome: GatedCommandResult,
}

fn capture_digest(root: &std::path::Path) -> Result<String, Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for name in [
        "w17-advance.bin",
        "w17-catalogue.bin",
        "w17-drome-after-refusal.bin",
        "w17-drome-clock.bin",
        "w17-drome-enter.bin",
        "w17-drome-status.bin",
        "w17-relog-drome.bin",
        "w17-relog-status.bin",
        "w17-status.bin",
        "w17-status-after-refusal.bin",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn capture() -> Result<Capture, BoxError> {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = std::path::Path::new(&root);
        if capture_digest(root)? != std::env::var("OTERYN_W17_CAPTURE_DIGEST")? {
            return Err("W17 live capture digest mismatch".into());
        }
        let expected_session = std::env::var("OTERYN_W17_CAPTURE_SESSION")?.replace('-', "");
        let mut previous = None;
        let mut read = |step, relog: bool| -> Result<GatedCommandResult, BoxError> {
            let bytes = std::fs::read(root.join(format!("w17-{step}.bin")))?;
            let (session, exchange) = bytes
                .split_first_chunk::<16>()
                .ok_or("truncated W17 session id")?;
            let (length, exchange) = exchange
                .split_first_chunk::<4>()
                .ok_or("truncated W17 exchange length")?;
            let (sent, received) = exchange
                .split_at_checked(u32::from_be_bytes(*length) as usize)
                .ok_or("truncated W17 command envelope")?;
            let sent = decode_wire_envelope(sent)?;
            sent.validate(Direction::ClientToServer, true)?;
            let received = decode_wire_envelope(received)?;
            received.validate(Direction::ServerToClient, true)?;
            if sent.message_type() != MessageType::ClientCommand
                || received.message_type() != MessageType::CommandResult
                || sent.connection_generation() != received.connection_generation()
            {
                return Err(format!("invalid W17 exchange envelope: {step}").into());
            }
            let command = sent.client_command(received.connection_generation())?;
            let reply = decode_command_result(received.payload())?;
            let command_id = reply.command_id;
            let server_sequence = received.server_sequence();
            let expected_command: (u32, &[u8]) = match step {
                "catalogue" => (240, &[]),
                "status" | "status-after-refusal" | "relog-status" => (436, &[8, 1]),
                "advance" => (436, &[8, 3]),
                "drome-status" | "drome-after-refusal" | "relog-drome" => (436, &[8, 6, 16, 1]),
                "drome-enter" => (436, &[8, 6, 16, 2]),
                _ => return Err(format!("unknown W17 exchange: {step}").into()),
            };
            if command.command_id != command_id
                || (command.command_type, command.payload) != expected_command
            {
                return Err(format!("wrong W17 live command: {step}").into());
            }
            let session = *session;
            let session_hex = u128::from_be_bytes(session);
            if (format!("{session_hex:032x}") == expected_session) == relog
                || session_hex == 0
                || command_id == 0
                || server_sequence == 0
                || reply.status != CommandStatus::Accepted
                || previous.is_some_and(|(id, command, sequence)| {
                    if step == "relog-status" {
                        session == id
                    } else {
                        session != id || command_id <= command || server_sequence <= sequence
                    }
                })
            {
                return Err(format!("invalid W17 result identity: {step}").into());
            }
            previous = Some((session, command_id, server_sequence));
            Ok(GatedCommandResult {
                command_id,
                status: CommandStatus::Accepted,
                server_sequence,
                payload: reply.payload.to_vec(),
            })
        };
        let catalogue = read("catalogue", false)?;
        let status = read("status", false)?;
        let advance = read("advance", false)?;
        let arena_after = read("status-after-refusal", false)?;
        assert_eq!(arena_after.payload, status.payload);
        let drome_status = read("drome-status", false)?;
        let drome_enter = read("drome-enter", false)?;
        let drome_after = read("drome-after-refusal", false)?;
        assert_eq!(drome_after.payload, drome_status.payload);
        // The next capture starts a new admission and a new sequence space.
        let relog_status = read("relog-status", true)?;
        let relog_drome = read("relog-drome", true)?;
        assert_eq!(relog_status.payload, status.payload);
        assert_eq!(relog_drome.payload, drome_status.payload);
        let clock: [u8; 16] = std::fs::read(root.join("w17-drome-clock.bin"))?
            .try_into()
            .map_err(|_| "invalid W17 Drome clock evidence length")?;
        let before = i64::from_be_bytes(clock[..8].try_into()?);
        let after = i64::from_be_bytes(clock[8..].try_into()?);
        let rotation_ends = global_rotation_end(before)?;
        if before > after || global_rotation_end(after)? != rotation_ends {
            return Err("W17 Drome Status clock samples do not establish one rotation".into());
        }
        return Ok(Capture {
            rotation_ends,
            catalogue,
            status,
            advance,
            arena_after,
            drome_status,
            drome_enter,
            drome_after,
            relog_status,
            relog_drome,
        });
    }
    Err("W17 live capture directory absent".into())
}

fn global_rotation_end(unix_seconds: i64) -> Result<u32, BoxError> {
    // https://tibia.fandom.com/wiki/Tibiadrome/Rotation
    // The Global table anchors the fortnight to July 14, 2021, 10:00 CEST.
    const ANCHOR: i64 = 1_626_249_600;
    const FORTNIGHT: i64 = 14 * 24 * 60 * 60;
    let now = i64::from(u32::try_from(unix_seconds)?);
    Ok(u32::try_from(
        now + FORTNIGHT - (now - ANCHOR).rem_euclid(FORTNIGHT),
    )?)
}

fn request_action(panel: &mut ArenaPanel, action: ArenaAction) -> Result<(), BoxError> {
    let command = request(panel, Intent::Action(action)).ok_or("W17 action request refused")?;
    assert_eq!((command.capability, command.kind), (170, 436));
    assert_eq!(
        arena::decode_match_request(&command.payload).ok(),
        Some(action)
    );
    assert_eq!(
        command.payload,
        match action {
            ArenaAction::Status => &[8, 1][..],
            ArenaAction::Advance => &[8, 3],
            ArenaAction::Drome(arena::DromeAction::Status) => &[8, 6, 16, 1],
            ArenaAction::Drome(arena::DromeAction::Enter) => &[8, 6, 16, 2],
            _ => return Err("unexpected W17 action".into()),
        }
    );
    Ok(())
}

fn global_catalogue(rows: &[ArenaChallenge]) -> Result<(), BoxError> {
    let expected = [
        ArenaRank::Greenhorn,
        ArenaRank::Scrapper,
        ArenaRank::Warlord,
    ]
    .into_iter()
    .zip([1000, 5000, 10_000])
    .map(|(rank, fee)| ArenaChallenge {
        rank,
        fee,
        rooms: 10,
        room_seconds: 360,
    })
    .collect::<Vec<_>>();
    if rows != expected {
        return Err(
            format!("Global arena catalogue expected={expected:?} observed={rows:?}").into(),
        );
    }
    Ok(())
}

#[test]
fn global_catalogue_rejects_ten_minute_timer() -> Result<(), BoxError> {
    let bytes = arena::encode_catalogue().map_err(|error| format!("{error:?}"))?;
    let mut rows = arena::decode_catalogue(&bytes).map_err(|error| format!("{error:?}"))?;
    for row in &mut rows {
        row.room_seconds = 600;
    }
    assert!(global_catalogue(&rows).is_err());
    for row in &mut rows {
        row.room_seconds = 360;
    }
    global_catalogue(&rows)
}

#[test]
#[ignore = "requires fresh W17 live captures"]
fn e2e_w17_arena_replies_replay_into_the_arena_panel() -> Result<(), BoxError> {
    let capture = capture()?;
    let mut panel = ArenaPanel {
        selected: true,
        ..ArenaPanel::default()
    };

    let command = request(&mut panel, Intent::Catalogue).ok_or("catalogue request refused")?;
    assert_eq!((command.capability, command.kind), (170, 240));
    assert!(command.payload.is_empty());
    assert!(apply_result(&mut panel, &capture.catalogue));
    global_catalogue(&panel.challenges)?;
    assert!(panel_text(&panel).starts_with(concat!(
        "Svargrond Arena\r\n",
        "Greenhorn: 1000 gold, 10 pits, 360 seconds per pit\r\n",
        "Scrapper: 5000 gold, 10 pits, 360 seconds per pit\r\n",
        "Warlord: 10000 gold, 10 pits, 360 seconds per pit\r\n",
    )));

    request_action(&mut panel, ArenaAction::Status)?;
    assert!(apply_result(&mut panel, &capture.status));
    let want_status = ArenaResult {
        disposition: ArenaDisposition::Applied,
        state: ArenaState::default(),
    };
    assert_eq!(panel.result, Some(want_status));

    request_action(&mut panel, ArenaAction::Advance)?;
    assert!(apply_result(&mut panel, &capture.advance));
    let want_refusal = ArenaResult {
        disposition: ArenaDisposition::WrongState,
        ..want_status
    };
    assert_eq!(panel.result, Some(want_refusal));
    assert_eq!(want_refusal.state, want_status.state);
    assert!(panel_text(&panel).contains("Action unavailable in the current state\r\n"));

    request_action(&mut panel, ArenaAction::Status)?;
    assert!(apply_result(&mut panel, &capture.arena_after));
    assert_eq!(panel.result, Some(want_status));
    assert!(!panel_text(&panel).contains("Action unavailable in the current state"));

    request_action(&mut panel, ArenaAction::Drome(arena::DromeAction::Status))?;
    assert!(apply_result(&mut panel, &capture.drome_status));
    let status = assert_initial_drome_status(&panel, capture.rotation_ends).map_err(|error| {
        format!(
            "W17 Drome Status command_id={} server_sequence={}: {error}",
            capture.drome_status.command_id, capture.drome_status.server_sequence
        )
    })?;
    let hazards = panel.hazards.clone();
    assert!(hazards.entries.is_empty());
    let hazard_clock = panel.hazards_received_at;
    request_action(&mut panel, ArenaAction::Drome(arena::DromeAction::Enter))?;
    assert!(apply_result(&mut panel, &capture.drome_enter));
    assert_eq!(
        panel.drome,
        Some(DromeResult {
            disposition: 3,
            ..status
        })
    );
    assert!(panel_text(&panel).contains(concat!(
        "Premium and level 50 required\r\n",
        "Idle: wave 0. Rotation level: 0. Starting level: 0\r\n",
        "Drome points: 0. Rank: Unranked. Unclaimed potions: 0\r\n",
        "Server time remaining: 0 seconds. Re-entry cooldown: 0 seconds\r\n",
    )));

    assert_eq!(panel.hazards, hazards);
    assert_eq!(panel.hazards_received_at, hazard_clock);
    request_action(&mut panel, ArenaAction::Drome(arena::DromeAction::Status))?;
    assert!(apply_result(&mut panel, &capture.drome_after));
    assert_eq!(panel.drome, Some(status));
    assert!(!panel_text(&panel).contains("Premium and level 50 required"));

    let mut fresh_panel = ArenaPanel {
        selected: true,
        ..ArenaPanel::default()
    };
    request_action(&mut fresh_panel, ArenaAction::Status)?;
    assert!(apply_result(&mut fresh_panel, &capture.relog_status));
    assert_eq!(fresh_panel.result, Some(want_status));
    request_action(
        &mut fresh_panel,
        ArenaAction::Drome(arena::DromeAction::Status),
    )?;
    assert!(apply_result(&mut fresh_panel, &capture.relog_drome));
    assert_eq!(fresh_panel.drome, Some(status));
    Ok(())
}

fn assert_initial_drome_status(
    panel: &ArenaPanel,
    rotation_ends: u32,
) -> Result<DromeResult, BoxError> {
    let expected = DromeResult {
        disposition: 1,
        rotation_ends,
        ..Default::default()
    };
    match panel.drome {
        Some(status) if status == expected => Ok(status),
        observed => Err(format!("expected {expected:?}, observed {observed:?}").into()),
    }
}

#[test]
fn drome_status_rejects_the_observed_unix_epoch_deadline() -> Result<(), BoxError> {
    // Server clock from the audited Status exchange on Nov 29, 2026.
    let expected = global_rotation_end(1_795_986_532)?;
    assert_eq!(expected, 1_796_803_200);
    let mut panel = ArenaPanel {
        selected: true,
        ..Default::default()
    };
    for deadline in [1_796_256_000, expected] {
        request_action(&mut panel, ArenaAction::Drome(arena::DromeAction::Status))?;
        assert!(apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: DromeResult {
                    disposition: 1,
                    rotation_ends: deadline,
                    ..Default::default()
                }
                .encode(),
            }
        ));
        assert_eq!(
            assert_initial_drome_status(&panel, expected).is_ok(),
            deadline == expected
        );
    }
    Ok(())
}

#[test]
fn global_rotation_uses_the_wednesday_server_save() -> Result<(), BoxError> {
    // July 14 and July 28, 2021, both at 10:00 CEST.
    assert_eq!(global_rotation_end(1_626_249_599)?, 1_626_249_600);
    assert_eq!(global_rotation_end(1_626_249_600)?, 1_627_459_200);
    Ok(())
}

#[test]
fn rejected_and_malformed_replies_preserve_arena_panel() -> Result<(), BoxError> {
    let catalogue = arena::encode_catalogue().map_err(|error| format!("{error:?}"))?;
    let mut panel = ArenaPanel {
        selected: true,
        result: Some(ArenaResult {
            disposition: ArenaDisposition::Applied,
            state: ArenaState::default(),
        }),
        drome: Some(DromeResult {
            rotation_ends: 1_626_249_600,
            disposition: 1,
            ..Default::default()
        }),
        refreshed_at: Some(std::time::Instant::now()),
        hazards: arena::DromeHazards {
            selected: [5, 6],
            ..Default::default()
        },
        hazards_received_at: Some(std::time::Instant::now()),
        challenges: arena::decode_catalogue(&catalogue).map_err(|error| format!("{error:?}"))?,
        ..ArenaPanel::default()
    };
    let kept = panel.clone();
    let mutation = arena::encode_match_result(&ArenaResult {
        disposition: ArenaDisposition::Applied,
        state: ArenaState {
            completed_rank: 2,
            ..Default::default()
        },
    })
    .map_err(|error| format!("{error:?}"))?;
    for (status, payload, feedback) in [
        (
            CommandStatus::Rejected,
            mutation,
            "The server refused the arena request",
        ),
        (
            CommandStatus::Accepted,
            vec![8, 11],
            "Invalid arena reply; refresh to retry",
        ),
    ] {
        request_action(&mut panel, ArenaAction::Status)?;
        assert!(!apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status,
                payload,
            }
        ));
        assert_eq!(panel.feedback, Some(feedback));
        assert_eq!(panel.pending, None);
        assert_eq!(panel.result, kept.result);
        assert_eq!(panel.challenges, kept.challenges);
        assert_eq!(panel.drome, kept.drome);
        assert_eq!(panel.hazards, kept.hazards);
        assert_eq!(panel.hazards_received_at, kept.hazards_received_at);
        assert_eq!(panel.refreshed_at, kept.refreshed_at);
        assert!(panel_text(&panel).ends_with(feedback));
    }
    Ok(())
}
