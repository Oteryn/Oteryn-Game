//! Replay the live schedule through the shipped panel input and reply routing.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{feature_0115_mail::view::form::FeatureForm, mailbox::lock, play_channel};
use oteryn_client_runtime::raw_feature::CommandStatus;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_refusal_detail};

type Error = Box<dyn std::error::Error>;

struct CapturedExchange {
    pre_wave: GatedCommandResult,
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
    let pre_wave = decode(&exchange["pre_wave"])?;
    let wave = decode(&exchange["wave"])?;
    assert_eq!(pre_wave.status, CommandStatus::Accepted);
    assert_ne!(pre_wave.command_id, 0);
    assert_ne!(pre_wave.server_sequence, 0);
    assert!(pre_wave.command_id < wave.command_id);
    assert!(pre_wave.server_sequence < wave.server_sequence);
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
        pre_wave,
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
        &live.pre_wave,
        &live.wave,
        &live.completed,
        &live.refused,
        &live.after_refusal,
        &live.restored,
    )
}

fn assert_exchange(
    pre_wave: &GatedCommandResult,
    wave: &GatedCommandResult,
    accepted: &GatedCommandResult,
    refused: &GatedCommandResult,
    after_refusal: &GatedCommandResult,
    restored: &GatedCommandResult,
) -> Result<(), Error> {
    for result in [pre_wave, wave, accepted, after_refusal, restored] {
        wire::decode_raid_schedule_state(&result.payload)
            .map_err(|error| format!("malformed accepted raid reply: {error:?}"))?;
    }
    let [pre_wave, running, completed, refusal, unchanged] =
        replay_queries([pre_wave, wave, accepted, refused, after_refusal])?;
    assert_eq!(pre_wave.feedback, "Raid schedule updated");
    assert_eq!(
        pre_wave.summary,
        "raid:badger | Running\r\nCommitted steps: 0 | Active creatures: 0"
    );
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
    if unchanged.feedback != "Raid schedule updated"
        || unchanged.summary != COMPLETED_BADGER_SUMMARY
    {
        return Err(format!("unexpected display after refusal: {}", unchanged.feedback).into());
    }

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
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Raid schedule")
        .ok_or("missing registered raid schedule form")?;
    link.raid_schedule_open();
    let initial = link.feature_form_view(form);
    assert!(initial.open);
    assert_eq!(initial.buttons, ["Refresh"]);
    assert_eq!(initial.text, "Raid schedule\r\n\r\n");
    let mut panels = Vec::with_capacity(N);
    for result in results {
        link.feature_form_submit(form, 0, Vec::new());
        let PlayCommand::Feature(query) = receiver.try_recv()? else {
            return Err("raid query was not enqueued as a feature command".into());
        };
        assert_eq!(query.capability, wire::CAPABILITY_RAID_SCHEDULE_V1);
        assert_eq!(query.kind, wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY);
        assert!(query.payload.is_empty());
        assert!(link.feature_form_view(form).pending);
        outbox.properties_result(&query, result);
        let view = link.feature_form_view(form);
        let panel = link.raid_schedule_panel();
        assert!(!view.pending);
        assert!(view.open);
        assert_eq!(
            view.text,
            format!("Raid schedule\r\n{}\r\n{}", panel.summary, panel.feedback)
        );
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
    let pre_wave = GatedCommandResult {
        payload: wire::encode_raid_schedule_state(&wire::RaidScheduleState {
            raid_key: "raid:badger".to_owned(),
            running: true,
            committed_steps: 0,
            active_creatures: 0,
        })
        .map_err(|error| format!("{error:?}"))?,
        ..populated.clone()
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
    assert_exchange(
        &pre_wave, &running, &populated, &refused, &populated, &populated,
    )?;
    let malformed = GatedCommandResult {
        payload: vec![0x0a],
        ..populated.clone()
    };
    let [_, invalid] = replay_queries([&populated, &malformed])?;
    assert_eq!(invalid.summary, COMPLETED_BADGER_SUMMARY);
    assert_eq!(invalid.feedback, "Invalid raid schedule reply");
    for index in [0, 1, 2, 4, 5] {
        let mut replies = [
            &pre_wave, &running, &populated, &refused, &populated, &populated,
        ];
        replies[index] = &malformed;
        let [
            pre_wave,
            running,
            completed,
            refused,
            after_refusal,
            restored,
        ] = replies;
        let error = assert_exchange(
            pre_wave,
            running,
            completed,
            refused,
            after_refusal,
            restored,
        )
        .err()
        .ok_or("malformed reply passed the live replay assertions")?;
        assert!(error.to_string().contains("malformed accepted raid reply"));
    }
    let Err(wave_error) = assert_exchange(
        &pre_wave, &empty, &populated, &refused, &populated, &populated,
    ) else {
        return Err("empty wave passed replay".into());
    };
    assert!(
        wave_error
            .to_string()
            .contains("unexpected running display")
    );
    let Err(initial_error) = assert_exchange(
        &pre_wave, &running, &empty, &refused, &populated, &populated,
    ) else {
        return Err("empty initial state passed replay".into());
    };
    assert!(
        initial_error
            .to_string()
            .contains("unexpected populated display")
    );
    let Err(relog_error) = assert_exchange(
        &pre_wave, &running, &populated, &refused, &populated, &empty,
    ) else {
        return Err("empty relog state passed replay".into());
    };
    assert!(
        relog_error
            .to_string()
            .contains("unexpected display after relog")
    );
    Ok(())
}
