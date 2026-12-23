//! S14a replay: the advertisement commands and replies recorded from a node, applied by the
//! production leader panel and the applicants view that reads back what the server holds.
use super::*;
use crate::team_finder as finder;
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

type Error = Box<dyn std::error::Error>;

/// Actor, operation, whether the server accepts it, and text the panel must then show.
const STEPS: [(&str, &str, bool, &str); 13] = [
    ("advert", "remove", true, "No advertisement confirmed"),
    ("own", "applicants", true, "No active advertisement"),
    (
        "advert",
        "upsert-malformed",
        false,
        "The server refused the request",
    ),
    ("own", "applicants", true, "No active advertisement"),
    (
        "advert",
        "upsert-first",
        true,
        "Level 11–1234; vocations 63; 5 slots, 4 initially free",
    ),
    (
        "own",
        "applicants",
        true,
        "Advertisement: level 11–1234, vocations 63, 5 slots, target Boss #1, start 1",
    ),
    (
        "advert",
        "upsert-edited",
        true,
        "Target: Quest(7); start: 2; include party members: yes",
    ),
    (
        "own",
        "applicants",
        true,
        "Advertisement: level 22–1500, vocations 15, 4 slots, target Quest #7, start 2",
    ),
    ("advert", "remove", true, "No advertisement confirmed"),
    ("own", "applicants", true, "No active advertisement"),
    ("advert", "upsert-first", true, "Advertisement confirmed"),
    ("own", "applicants", true, "No active advertisement"),
    ("advert", "remove", true, "No advertisement confirmed"),
];

fn first() -> LeaderListing {
    LeaderListing {
        min_level: 11,
        max_level: 1_234,
        vocation_mask: 0x3f,
        slots: 5,
        free_slots: 4,
        party_members_join: false,
        timestamp: 1,
        target: TeamTarget::Boss(1),
    }
}

fn edited() -> LeaderListing {
    LeaderListing {
        min_level: 22,
        max_level: 1_500,
        vocation_mask: 0x0f,
        slots: 4,
        free_slots: 2,
        party_members_join: true,
        timestamp: 2,
        target: TeamTarget::Quest(7),
    }
}

fn hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "-".to_owned();
    }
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

fn panels() -> (Panel, finder::Panel) {
    (
        Panel {
            selected: true,
            ..Panel::default()
        },
        finder::Panel {
            selected: true,
            ..finder::Panel::default()
        },
    )
}

/// The fixture has no recorded panel text (`*`); a capture must carry it.
fn replay(text: &str, captured: bool) -> Result<(), Error> {
    let (mut advert, mut own) = panels();
    let mut steps = STEPS.iter();
    let mut relogged = false;
    for line in text.lines() {
        if line == "relog" {
            // The relog follows the last advertisement made before logout.
            assert_eq!(steps.len(), 2, "relog position");
            (advert, own) = panels();
            relogged = true;
            continue;
        }
        let [actor, op, _, capability, kind, sent, status, reply, shown] =
            line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        let &(want_actor, want_op, accepted, visible) = steps.next().ok_or("extra step")?;
        assert_eq!((actor, op), (want_actor, want_op));
        let command = match (actor, op) {
            ("advert", "remove") => protocol::request(&mut advert, None),
            ("advert", "upsert-first") => protocol::request(&mut advert, Some(first())),
            ("advert", "upsert-edited") => protocol::request(&mut advert, Some(edited())),
            ("advert", "upsert-malformed") => {
                protocol::request(&mut advert, Some(first())).map(|mut command| {
                    command.payload = vec![0xff];
                    command
                })
            }
            _ => finder::query(&mut own, true, false),
        }
        .ok_or("command")?;
        assert_eq!(command.capability, capability.parse::<u32>()?, "{op}");
        assert_eq!(command.command_type, kind.parse::<u32>()?, "{op}");
        assert_eq!(hex(&command.payload), sent, "{op}");
        assert_eq!(
            status,
            if accepted { "Accepted" } else { "Rejected" },
            "{op}"
        );
        let response = ServerMechanicResponse {
            command_id: 1,
            status: if accepted {
                CommandStatus::Accepted
            } else {
                CommandStatus::Rejected
            },
            server_sequence: 1,
            payload: unhex(reply)?,
        };
        let now = if actor == "advert" {
            protocol::apply_result(&mut advert, &response);
            view::panel_text(&advert)
        } else {
            assert!(finder::apply_result(&mut own, &response), "{op}");
            finder::panel_text(&own)
        };
        assert!(now.contains(visible), "{op}: {now}");
        if captured {
            assert_eq!(hex(now.as_bytes()), shown, "{op}");
        }
    }
    assert!(relogged && steps.next().is_none(), "incomplete journey");
    Ok(())
}

fn fixture() -> Result<String, Error> {
    let (mut advert, mut own) = panels();
    let mut text = String::new();
    for (at, (actor, op, accepted, _)) in STEPS.iter().enumerate() {
        if at == 11 {
            text.push_str("relog\n");
        }
        let (command, reply) = if *actor == "advert" {
            let listing = match *op {
                "remove" => None,
                "upsert-edited" => Some(edited()),
                _ => Some(first()),
            };
            let mut command = protocol::request(&mut advert, listing).ok_or("command")?;
            if *op == "upsert-malformed" {
                command.payload = vec![0xff];
            }
            advert.pending = false;
            (command, Vec::new())
        } else {
            let command = finder::query(&mut own, true, false).ok_or("command")?;
            own.pending = None;
            let held = match at {
                5 => Some(first()),
                7 => Some(edited()),
                _ => None,
            };
            let reply = finder::encode_result(&finder::TeamFinderResult::Applicants {
                listing: held,
                occupied_slots: 0,
                members: Vec::new(),
                next: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            (command, reply)
        };
        text.push_str(&format!(
            "{actor} {op} 0 {} {} {} {} {} *\n",
            command.capability,
            command.command_type,
            hex(&command.payload),
            if *accepted { "Accepted" } else { "Rejected" },
            hex(&reply)
        ));
    }
    Ok(text)
}

#[test]
fn e2e_s14a_client_replays_advertisement_lifecycle() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(
            &std::fs::read_to_string(std::path::Path::new(&path).join("s14a-exchanges.txt"))?,
            true,
        ),
        None => replay(&fixture()?, false),
    }
}
