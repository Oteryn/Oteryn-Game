//! Replay the live schedule through the shipped panel input and reply routing.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{mailbox::lock, play_channel};
use oteryn_client_runtime::raw_feature::CommandStatus;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_refusal_detail};

type Error = Box<dyn std::error::Error>;

struct CapturedExchange {
    wave: GatedCommandResult,
    completed: GatedCommandResult,
    refused: GatedCommandResult,
    after_refusal: GatedCommandResult,
    restored: GatedCommandResult,
}

fn captured() -> Result<CapturedExchange, Error> {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let raw = std::fs::read(std::path::Path::new(&root).join("w04-exchange.json"))?;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(&raw) {
        write!(digest, "{byte:02x}")?;
    }
    assert_eq!(digest, std::env::var("W04_CAPTURE_SHA256")?);
    let exchange: serde_json::Value = serde_json::from_slice(&raw)?;
    let session = exchange["session"]
        .as_str()
        .ok_or("missing captured session")?;
    let fresh_session = exchange["fresh_session"]
        .as_str()
        .ok_or("missing relog session")?;
    assert!(!session.is_empty());
    assert!(!fresh_session.is_empty());
    assert_ne!(session, fresh_session);
    let decode = |value: &serde_json::Value| -> Result<GatedCommandResult, Error> {
        let (command_id, server_sequence, status, payload): (u64, u64, u32, Vec<u8>) =
            serde_json::from_value(value.clone())?;
        let status = match status {
            1 => CommandStatus::Accepted,
            2 => CommandStatus::Rejected,
            _ => return Err("unexpected captured command status".into()),
        };
        Ok(GatedCommandResult {
            command_id,
            server_sequence,
            status,
            payload,
        })
    };
    let wave = decode(&exchange["wave"])?;
    let accepted = decode(&exchange["accepted"])?;
    let refused = decode(&exchange["refused"])?;
    assert_eq!(wave.status, CommandStatus::Accepted);
    assert_ne!(wave.command_id, 0);
    assert_ne!(wave.server_sequence, 0);
    assert!(wave.command_id < accepted.command_id);
    assert!(wave.server_sequence < accepted.server_sequence);
    assert_ne!(accepted.command_id, 0);
    assert_ne!(accepted.server_sequence, 0);
    assert_eq!(accepted.command_id.checked_add(1), Some(refused.command_id));
    assert!(accepted.server_sequence < refused.server_sequence);
    assert_eq!(accepted.status, CommandStatus::Accepted);
    assert_eq!(refused.status, CommandStatus::Rejected);
    assert_eq!(
        split_refusal_detail(&refused.payload),
        Ok((&[][..], Some(RefusalDetail::NotPossible)))
    );
    let after_refusal = decode(&exchange["after_refusal"])?;
    assert_eq!(
        refused.command_id.checked_add(1),
        Some(after_refusal.command_id)
    );
    assert!(refused.server_sequence < after_refusal.server_sequence);
    assert_eq!(after_refusal.status, CommandStatus::Accepted);
    assert_eq!(accepted.payload, after_refusal.payload);
    let restored = decode(&exchange["restored"])?;
    assert_eq!(restored.status, CommandStatus::Accepted);
    assert_ne!(restored.command_id, 0);
    assert_ne!(restored.server_sequence, 0);
    Ok(CapturedExchange {
        wave,
        completed: accepted,
        refused,
        after_refusal,
        restored,
    })
}

const COMPLETED_BADGER_SUMMARY: &str =
    "raid:badger | Scheduled\r\nCommitted steps: 2 | Active creatures: 100";

#[test]
#[ignore = "requires a current W04 live capture"]
fn e2e_w04_replays_raid_schedule_state_and_refusal() -> Result<(), Error> {
    let live = captured()?;
    assert_exchange(
        &live.wave,
        &live.completed,
        &live.refused,
        &live.after_refusal,
        &live.restored,
    )
}

fn assert_exchange(
    wave: &GatedCommandResult,
    accepted: &GatedCommandResult,
    refused: &GatedCommandResult,
    after_refusal: &GatedCommandResult,
    restored: &GatedCommandResult,
) -> Result<(), Error> {
    let [running, completed, refusal, unchanged] =
        replay_queries([wave, accepted, refused, after_refusal])?;
    assert_eq!(running.feedback, "Raid schedule updated");
    if running.summary != "raid:badger | Running\r\nCommitted steps: 1 | Active creatures: 100" {
        return Err(format!("unexpected running display: {:?}", running.summary).into());
    }
    assert_eq!(completed.feedback, "Raid schedule updated");
    if completed.summary != COMPLETED_BADGER_SUMMARY {
        return Err(format!("unexpected populated display: {:?}", completed.summary).into());
    }
    assert_eq!(refusal.summary, COMPLETED_BADGER_SUMMARY);
    assert_eq!(refusal.feedback, "The server refused the request");
    assert_eq!(unchanged.feedback, "Raid schedule updated");
    assert_eq!(unchanged.summary, COMPLETED_BADGER_SUMMARY);

    let [fresh] = replay_queries([restored])?;
    assert_eq!(fresh.feedback, "Raid schedule updated");
    if fresh.summary != COMPLETED_BADGER_SUMMARY {
        return Err(format!("unexpected display after relog: {:?}", fresh.summary).into());
    }
    Ok(())
}

fn replay_queries<const N: usize>(results: [&GatedCommandResult; N]) -> Result<[Panel; N], Error> {
    let (link, mut receiver, outbox) = play_channel();
    lock(&link.mailbox).properties.raid_schedule.selected = true;
    link.raid_schedule_open();
    assert!(link.raid_schedule_panel().summary.is_empty());
    let mut panels = Vec::with_capacity(N);
    for result in results {
        link.raid_schedule_request(Intent::Query);
        let PlayCommand::Feature(query) = receiver.try_recv()? else {
            return Err("raid query was not enqueued as a feature command".into());
        };
        assert_eq!(query.capability, wire::CAPABILITY_RAID_SCHEDULE_V1);
        assert_eq!(query.kind, wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY);
        assert!(query.payload.is_empty());
        assert!(link.raid_schedule_panel().pending);
        outbox.properties_result(&query, result);
        let panel = link.raid_schedule_panel();
        assert!(!panel.pending);
        assert!(panel.open);
        assert!(matches!(
            receiver.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        panels.push(panel);
    }
    panels
        .try_into()
        .map_err(|_| "raid replay did not observe every panel update".into())
}

#[test]
fn w04_rejects_empty_state_before_and_after_relog() -> Result<(), Error> {
    let populated = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: wire::encode_raid_schedule_state(&wire::RaidScheduleState {
            raid_key: "raid:badger".to_owned(),
            running: false,
            committed_steps: 2,
            active_creatures: 100,
        })
        .map_err(|error| format!("{error:?}"))?,
    };
    let running = GatedCommandResult {
        payload: wire::encode_raid_schedule_state(&wire::RaidScheduleState {
            raid_key: "raid:badger".to_owned(),
            running: true,
            committed_steps: 1,
            active_creatures: 100,
        })
        .map_err(|error| format!("{error:?}"))?,
        ..populated.clone()
    };
    let empty = GatedCommandResult {
        payload: wire::encode_raid_schedule_state(&wire::RaidScheduleState {
            raid_key: String::new(),
            running: false,
            committed_steps: 0,
            active_creatures: 0,
        })
        .map_err(|error| format!("{error:?}"))?,
        ..populated.clone()
    };
    let refused = GatedCommandResult {
        status: CommandStatus::Rejected,
        payload: Vec::new(),
        ..populated.clone()
    };
    assert_exchange(&running, &populated, &refused, &populated, &populated)?;
    let Err(wave_error) = assert_exchange(&empty, &populated, &refused, &populated, &populated)
    else {
        return Err("empty wave passed replay".into());
    };
    assert!(
        wave_error
            .to_string()
            .contains("unexpected running display")
    );
    let Err(initial_error) = assert_exchange(&running, &empty, &refused, &populated, &populated)
    else {
        return Err("empty initial state passed replay".into());
    };
    assert!(
        initial_error
            .to_string()
            .contains("unexpected populated display")
    );
    let Err(relog_error) = assert_exchange(&running, &populated, &refused, &populated, &empty)
    else {
        return Err("empty relog state passed replay".into());
    };
    assert!(
        relog_error
            .to_string()
            .contains("unexpected display after relog")
    );
    Ok(())
}

#[test]
fn w04_malformed_accepted_payload_preserves_summary() -> Result<(), Error> {
    let mut panel = Panel {
        selected: true,
        open: true,
        pending: true,
        pending_kind: wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
        summary: COMPLETED_BADGER_SUMMARY.to_owned(),
        ..Panel::default()
    };
    let query = command(&panel, Intent::Query)?;
    let malformed = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: vec![0x0a],
    };
    apply(&mut panel, &query, &malformed);
    assert!(!panel.pending);
    assert_eq!(panel.summary, COMPLETED_BADGER_SUMMARY);
    assert_eq!(panel.feedback, "Invalid raid schedule reply");
    Ok(())
}
