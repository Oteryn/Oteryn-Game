//! P12b replay: the badge requests and replies recorded from a node, applied by the production
//! Cyclopedia character panel: hide one earned badge publicly, a refused foreign query, the choice
//! after a fresh admission, and its restore.
use super::*;
use oteryn_client_runtime::{
    cyclopedia_character::{Badge, badge_visibility as wire},
    raw_feature::{CommandStatus, GatedCommandResult},
};

type Error = Box<dyn std::error::Error>;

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

/// The recorded format, used only when no capture is present.
fn fixture() -> Result<String, Error> {
    let badge = Badge::FledgelingHero;
    let reply = |hidden: Vec<Badge>| -> Result<String, Error> {
        let reply = wire::Reply {
            earned: vec![badge],
            hidden,
        };
        Ok(hex(&reply.encode().map_err(|_| "reply")?))
    };
    let line = |label: &str, request: wire::Request, reply: String| {
        let status = if reply == "-" { "Rejected" } else { "Accepted" };
        format!(
            "cmd {label} 199 387 {} {status} {reply}\n",
            hex(&request.encode())
        )
    };
    let query = wire::Request::Query(None);
    let set = |public| wire::Request::Set { badge, public };
    Ok([
        line("query", query, reply(vec![])?),
        line("hide", set(false), reply(vec![badge])?),
        line(
            "foreign",
            wire::Request::Query(Some([0xff; 16])),
            "-".into(),
        ),
        line("relog-query", query, reply(vec![badge])?),
        line("restore", set(true), reply(vec![])?),
        format!("expect badge {}\n", badge.id()),
    ]
    .concat())
}

fn own_panel() -> CyclopediaCharacterPanel {
    CyclopediaCharacterPanel {
        selected: true,
        ..CyclopediaCharacterPanel::default()
    }
}

#[test]
fn e2e_p12b_replays_badge_visibility_and_foreign_refusal() -> Result<(), Error> {
    let text = match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => {
            std::fs::read_to_string(std::path::Path::new(&path).join("p12b-exchanges.txt"))?
        }
        None => fixture()?,
    };
    let badge = text
        .lines()
        .find_map(|line| line.strip_prefix("expect badge "))
        .ok_or("expected badge line absent")?
        .parse::<u8>()?;
    let name = Badge::from_id(badge).ok_or("unknown badge")?.name();
    let hidden_row = format!("#{badge} {name} — earned; hidden publicly");
    let shown_row = format!("#{badge} {name} — earned\r\n");

    let mut panel = own_panel();
    let mut labels = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("cmd ")) {
        let ["cmd", label, capability, kind, sent, status, reply] =
            line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        // A foreign query has its own panel; a fresh admission starts from an empty one.
        let mut foreign = own_panel();
        foreign.target = Some([0xff; 16]);
        if label == "relog-query" {
            panel = own_panel();
        }
        let target = if label == "foreign" {
            &mut foreign
        } else {
            &mut panel
        };
        let intent = match label {
            "query" | "foreign" | "relog-query" => Intent::Badges,
            "hide" => Intent::SetBadgeVisibility {
                badge,
                public: false,
            },
            "restore" => Intent::SetBadgeVisibility {
                badge,
                public: true,
            },
            other => return Err(format!("unknown step {other}").into()),
        };
        let prepared = PreparedRequest::character(target, intent).ok_or("badge command")?;
        assert_eq!(
            prepared.command().capability,
            capability.parse::<u32>()?,
            "{label}"
        );
        assert_eq!(prepared.command().kind, kind.parse::<u32>()?, "{label}");
        assert_eq!(prepared.command().payload, unhex(sent)?, "{label}");
        prepared.mark_pending(target);
        let result = GatedCommandResult {
            command_id: 1,
            status: match status {
                "Accepted" => CommandStatus::Accepted,
                "Rejected" => CommandStatus::Rejected,
                other => return Err(format!("unexpected status {other}").into()),
            },
            server_sequence: 1,
            payload: unhex(reply)?,
        };
        prepared.apply_reply(target, None, &result, false);
        assert!(!target.pending, "{label}");
        if label == "foreign" {
            assert_eq!(
                target.feedback,
                Some("The server refused the character query")
            );
            assert!(target.badges.is_none(), "a foreign query shows no badges");
        } else {
            assert_eq!(target.feedback, None, "{label}");
            assert_eq!(
                target.result.as_deref(),
                Some("Server-confirmed badge visibility"),
                "{label}"
            );
            assert!(target.badge_visibility_known, "{label}");
            let shown = badge_text(target);
            let hidden = matches!(label, "hide" | "relog-query");
            assert_eq!(shown.contains(&hidden_row), hidden, "{label}: {shown}");
            assert_eq!(shown.contains(&shown_row), !hidden, "{label}: {shown}");
        }
        labels.push(label.to_owned());
    }
    assert_eq!(
        labels,
        ["query", "hide", "foreign", "relog-query", "restore"]
    );
    Ok(())
}
