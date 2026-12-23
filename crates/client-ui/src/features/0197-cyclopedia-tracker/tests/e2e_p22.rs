//! P22a-d replays: the tracker requests, replies, join snapshots and live pushes recorded from a
//! node, applied by the production tracker panel. Each step's expected rows come from the durable
//! tracker table the row read on the server side.
use super::*;
use oteryn_client_runtime::{
    CommandStatus,
    cyclopedia_tracker::{
        self as wire, TrackerAction, TrackerEntry, TrackerRequest, TrackerSnapshot,
    },
    raw_feature::GatedCommandResult,
};

type Error = Box<dyn std::error::Error>;

const RAT: &str = "oteryn:creature.rat";
const BOSS: &str = "oteryn:creature.ferumbras";
const UNKNOWN: &str = "oteryn:creature.invalid-ce2e";

fn captured(name: &str, fixture: fn() -> Result<String, Error>) -> Result<String, Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => Ok(std::fs::read_to_string(
            std::path::Path::new(&path).join(name),
        )?),
        None => fixture(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if text == "-" {
        return Ok(Vec::new());
    }
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("malformed capture hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(&text[at..at + 2], 16)?))
        .collect()
}

/// `key=count,key=count`, `-` when empty.
fn rows(panel: &CyclopediaTrackerPanel, boss: bool) -> String {
    let rows: Vec<String> = tracker_rows(panel, boss)
        .into_iter()
        .map(|entry| format!("{}={}", entry.creature_key, entry.kill_count))
        .collect();
    if rows.is_empty() {
        "-".to_owned()
    } else {
        rows.join(",")
    }
}

fn fresh_panel() -> CyclopediaTrackerPanel {
    CyclopediaTrackerPanel {
        selected: true,
        ..CyclopediaTrackerPanel::default()
    }
}

/// Apply every recorded step and return the step labels in order. A join after a new admission
/// starts from an empty panel, so its rows come from the server's snapshot alone.
fn replay(text: &str) -> Result<Vec<String>, Error> {
    let mut panel = fresh_panel();
    let mut labels = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields.as_slice() {
            ["snapshot", label, payload, bestiary, bosstiary] => {
                if label.starts_with("relog") {
                    panel = fresh_panel();
                }
                assert!(apply_snapshot(&mut panel, &unhex(payload)?), "{label}");
                assert_eq!(rows(&panel, false), *bestiary, "{label} bestiary");
                assert_eq!(rows(&panel, true), *bosstiary, "{label} bosstiary");
                labels.push((*label).to_owned());
            }
            [
                "cmd",
                label,
                boss,
                intent,
                key,
                capability,
                kind,
                sent,
                status,
                reply,
                expected,
            ] => {
                panel.boss = *boss == "1";
                panel.creature_key = (*key).to_owned();
                let intent = match *intent {
                    "read" => Intent::Read,
                    "add" => Intent::Add,
                    "remove" => Intent::Remove,
                    other => return Err(format!("unknown intent {other}").into()),
                };
                let command = request(&mut panel, intent).ok_or("tracker command")?;
                assert_eq!(command.capability, capability.parse::<u32>()?, "{label}");
                assert_eq!(command.kind, kind.parse::<u32>()?, "{label}");
                assert_eq!(command.payload, unhex(sent)?, "{label}");
                let accepted = match *status {
                    "Accepted" => true,
                    "Rejected" => false,
                    other => return Err(format!("unexpected status {other}").into()),
                };
                let result = GatedCommandResult {
                    command_id: 1,
                    status: if accepted {
                        CommandStatus::Accepted
                    } else {
                        CommandStatus::Rejected
                    },
                    server_sequence: 1,
                    payload: unhex(reply)?,
                };
                assert_eq!(apply_result(&mut panel, &result), accepted, "{label}");
                assert!(!panel.pending, "{label}");
                assert_eq!(
                    panel.feedback,
                    (!accepted).then_some("The server refused the tracker action"),
                    "{label}"
                );
                // A refusal keeps the rows the panel already had.
                assert_eq!(rows(&panel, panel.boss), *expected, "{label}");
                labels.push((*label).to_owned());
            }
            _ => return Err(format!("malformed capture line: {line}").into()),
        }
    }
    Ok(labels)
}

fn list(boss: bool, tracked: &[(&str, u32)]) -> TrackerSnapshot {
    TrackerSnapshot {
        boss,
        entries: tracked
            .iter()
            .map(|(key, kills)| TrackerEntry {
                creature_key: (*key).to_owned(),
                kill_count: *kills,
                thresholds: [10, 100, 250],
                completed: false,
            })
            .collect(),
    }
}

fn text_of(tracked: &[(&str, u32)]) -> String {
    if tracked.is_empty() {
        return "-".to_owned();
    }
    tracked
        .iter()
        .map(|(key, kills)| format!("{key}={kills}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// A fixture command line in the recorded format, used only when no capture is present.
fn command_line(
    label: &str,
    boss: bool,
    intent: &str,
    key: &str,
    accepted: bool,
    after: &[(&str, u32)],
) -> Result<String, Error> {
    let request = match intent {
        "read" => TrackerRequest::Read,
        other => TrackerRequest::Change {
            action: if other == "add" {
                TrackerAction::Add
            } else {
                TrackerAction::Remove
            },
            creature_key: key.to_owned(),
        },
    };
    let reply = if accepted {
        hex(&wire::encode_snapshot(&list(boss, after)).ok_or("encode reply")?)
    } else {
        "-".to_owned()
    };
    Ok(format!(
        "cmd {label} {} {intent} {key} 197 {} {} {} {reply} {}\n",
        u8::from(boss),
        if boss { 384 } else { 383 },
        hex(&wire::encode_request(&request).ok_or("encode request")?),
        if accepted { "Accepted" } else { "Rejected" },
        text_of(after)
    ))
}

fn snapshot_line(label: &str, bestiary: &[(&str, u32)]) -> Result<String, Error> {
    let payload = wire::encode_domain_snapshot(&list(false, bestiary), &list(true, &[]))
        .ok_or("encode domain")?;
    Ok(format!(
        "snapshot {label} {} {} -\n",
        hex(&payload),
        text_of(bestiary)
    ))
}

#[test]
fn e2e_p22a_replays_bestiary_membership() -> Result<(), Error> {
    let text = captured("p22a-exchanges.txt", || {
        let rat = [(RAT, 0)];
        Ok([
            command_line("read-baseline", false, "read", "-", true, &[])?,
            command_line("add", false, "add", RAT, true, &rat)?,
            command_line("add-unknown", false, "add", UNKNOWN, false, &rat)?,
            command_line("read", false, "read", "-", true, &rat)?,
            command_line("remove", false, "remove", RAT, true, &[])?,
            command_line("read-after-remove", false, "read", "-", true, &[])?,
        ]
        .concat())
    })?;
    assert_eq!(
        replay(&text)?,
        [
            "read-baseline",
            "add",
            "add-unknown",
            "read",
            "remove",
            "read-after-remove"
        ]
    );
    Ok(())
}

#[test]
fn e2e_p22b_replays_bosstiary_kill_gate() -> Result<(), Error> {
    let text = captured("p22b-exchanges.txt", || {
        Ok([
            command_line("read-baseline", true, "read", "-", true, &[])?,
            command_line("add", true, "add", BOSS, false, &[])?,
        ]
        .concat())
    })?;
    let labels = replay(&text)?;
    // Without a credited kill the run ends at the refusal; with one it goes on to remove.
    assert!(
        labels == ["read-baseline", "add"] || labels == ["read-baseline", "add", "relog", "remove"],
        "{labels:?}"
    );
    Ok(())
}

#[test]
fn e2e_p22c_replays_tracker_across_relog() -> Result<(), Error> {
    let text = captured("p22c-exchanges.txt", || {
        let rat = [(RAT, 0)];
        Ok([
            command_line("add", false, "add", RAT, true, &rat)?,
            snapshot_line("relog", &rat)?,
            command_line("add-unknown", false, "add", UNKNOWN, false, &rat)?,
            command_line("read", false, "read", "-", true, &rat)?,
            command_line("remove", false, "remove", RAT, true, &[])?,
            snapshot_line("relog-after-remove", &[])?,
        ]
        .concat())
    })?;
    assert_eq!(
        replay(&text)?,
        [
            "add",
            "relog",
            "add-unknown",
            "read",
            "remove",
            "relog-after-remove"
        ]
    );
    Ok(())
}

#[test]
fn e2e_p22d_replays_live_kill_refresh() -> Result<(), Error> {
    let text = captured("p22d-exchanges.txt", || {
        Ok([
            snapshot_line("join-before", &[])?,
            command_line("add", false, "add", RAT, true, &[(RAT, 0)])?,
            snapshot_line("live", &[(RAT, 1)])?,
            command_line("read", false, "read", "-", true, &[(RAT, 1)])?,
            snapshot_line("relog", &[(RAT, 1)])?,
        ]
        .concat())
    })?;
    assert_eq!(
        replay(&text)?,
        ["join-before", "add", "live", "read", "relog"]
    );
    Ok(())
}
