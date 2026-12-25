//! P12a replay: server CHARACTER_INFO replies (QuerySelf, then the refused Select of an unearned
//! title) applied by the production `command` and `apply` in `protocol.rs`.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};

type Error = Box<dyn std::error::Error>;

struct Captured {
    query: Vec<u8>,
    after: Vec<u8>,
    refused: Vec<u8>,
    expected: String,
}

/// The documented CHARACTER-INFO-1 reply layout, used only when no capture is present.
fn reply(values: [i64; 8], deaths: u16, kills: u16, earned: &[u8], selected: u8) -> Vec<u8> {
    let mut bytes = vec![0];
    for value in values {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(deaths.to_le_bytes());
    bytes.extend(kills.to_le_bytes());
    bytes.push(earned.len() as u8);
    bytes.extend(earned);
    bytes.push(selected);
    bytes
}

fn fixture() -> Result<Captured, Error> {
    let query = reply([37, 120_500, 4, 6, 12, 3, 1, 0], 1, 0, &[1, 2], 2);
    let title = wire::CharacterTitle::from_id(3).ok_or("fixture title")?;
    Ok(Captured {
        refused: wire::encode_ineligible_title(title).to_vec(),
        after: query.clone(),
        query,
        expected: "values=37,120500,4,6,12,3,1,0\ndeaths=1\nkills=0\nearned=1,2\nselected=2\nrefused_title=3\nrefused_status=Rejected\n".into(),
    })
}

fn captured() -> Result<Captured, Error> {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return fixture();
    };
    let path = std::path::Path::new(&path);
    Ok(Captured {
        query: std::fs::read(path.join("p12a-query.bin"))?,
        after: std::fs::read(path.join("p12a-query-after.bin"))?,
        refused: std::fs::read(path.join("p12a-refused.bin"))?,
        expected: std::fs::read_to_string(path.join("p12a-expected.txt"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn title_name(id: u8) -> Result<&'static str, Error> {
    Ok(wire::CharacterTitle::from_id(id).ok_or("unknown title id")?.name())
}

/// The summary text the player must see, composed from the server-observed values.
fn visible(e: &str) -> Result<String, Error> {
    let v: Vec<&str> = value(e, "values")?.split(',').collect();
    let earned: Vec<&str> = value(e, "earned")?.split(',').filter(|s| !s.is_empty()).collect();
    let names = earned
        .iter()
        .map(|id| title_name(id.parse()?))
        .collect::<Result<Vec<_>, Error>>()?
        .join(", ");
    let selected = match value(e, "selected")? {
        "0" => "None",
        id => title_name(id.parse()?)?,
    };
    Ok(format!(
        "Level {} | Experience {}\r\nAchievements {} | Appearances {}\r\nInventory {} | Depot {} | Stash {} | Inbox {}\r\nPage deaths {} | PvP kills {}\r\nTitles: {names}\r\nSelected: {selected}",
        v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], value(e, "deaths")?, value(e, "kills")?
    ))
}

fn pend(panel: &mut Panel, intent: Intent) -> Result<FeatureCommand, Error> {
    let command = command(panel, intent)?;
    panel.pending = true;
    panel.pending_kind = command.kind;
    Ok(command)
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload: payload.to_vec(),
    }
}

#[test]
fn character_info_applies_replies_with_unknown_titles() -> Result<(), Error> {
    let mut panel = Panel::default();
    panel.fields[2] = "01020304-0506-7008-800a-0b0c0d0e0f01".into();
    let known = wire::CharacterTitle::AdeptArmorer;
    let unknown = u8::MAX;
    for intent in [Intent::Query, Intent::Visible, Intent::Look] {
        for (selected, name) in [
            (0, "None"),
            (known.id(), known.name()),
            (unknown, "Unknown title"),
        ] {
            let command = pend(&mut panel, intent)?;
            let bytes = reply(
                [37, 120_500, 4, 6, 12, 3, 1, 0],
                0,
                0,
                &[known.id(), unknown],
                selected,
            );
            apply(&mut panel, &command, &result(CommandStatus::Accepted, &bytes));
            assert_eq!(panel.feedback, "Character information updated");
            assert!(panel.summary.contains("Level 37"));
            assert!(panel.summary.ends_with(&format!("Titles: Adept Armorer\r\nSelected: {name}")));
        }
    }
    let own = panel.own_titles.ok_or("self query title state")?;
    assert_eq!(own.earned, [known]);
    assert_eq!(own.selected, None);
    Ok(())
}

#[test]
fn e2e_p12a_replays_titles_and_refused_unearned_select() -> Result<(), Error> {
    let captured = captured()?;
    let e = captured.expected.as_str();
    let mut panel = Panel {
        selected: true,
        title_refusal_selected: true,
        ..Panel::default()
    };

    let query = pend(&mut panel, Intent::Query)?;
    assert_eq!(query.payload, [0, 0, 0, 50]);
    apply(&mut panel, &query, &result(CommandStatus::Accepted, &captured.query));
    assert_eq!(panel.feedback, "Character information updated");
    let confirmed = visible(e)?;
    assert_eq!(panel.summary, confirmed);

    // Selecting a title the character has not earned is refused and the summary is untouched.
    panel.fields[3] = value(e, "refused_title")?.to_owned();
    let select = pend(&mut panel, Intent::Select)?;
    assert_eq!(select.payload, [3, value(e, "refused_title")?.parse()?]);
    assert_eq!(value(e, "refused_status")?, "Rejected");
    apply(
        &mut panel,
        &select,
        &result(CommandStatus::Rejected, &captured.refused),
    );
    assert_eq!(panel.feedback, "Locked or ineligible");
    assert_eq!(panel.summary, confirmed);
    assert!(!panel.pending);

    // The follow-up query shows the same earned set and selected title.
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &result(CommandStatus::Accepted, &captured.after));
    assert_eq!(panel.summary, confirmed);

    // A reply with trailing bytes is rejected and the confirmed summary stays.
    let mut trailing = captured.query.clone();
    trailing.push(0);
    let query = pend(&mut panel, Intent::Query)?;
    apply(&mut panel, &query, &result(CommandStatus::Accepted, &trailing));
    assert_eq!(panel.feedback, "Invalid character information reply");
    assert_eq!(panel.summary, confirmed);
    Ok(())
}

#[test]
fn e2e_p12a_typed_refusal_names_the_unearned_select() -> Result<(), Error> {
    let mut panel = Panel {
        selected: true,
        title_refusal_selected: true,
        summary: "Previously loaded character information".into(),
        ..Panel::default()
    };
    let title = wire::CharacterTitle::AdeptArmorer;
    let other = wire::CharacterTitle::AdeptEnhancer;
    for (payload, message) in [
        (
            wire::encode_ineligible_title(title).to_vec(),
            "Locked or ineligible",
        ),
        (
            wire::encode_ineligible_title(other).to_vec(),
            "The server refused the request",
        ),
        (Vec::new(), "The server refused the request"),
    ] {
        panel.fields[3] = title.id().to_string();
        let select = pend(&mut panel, Intent::Select)?;
        apply(&mut panel, &select, &result(CommandStatus::Rejected, &payload));
        assert_eq!(panel.feedback, message);
        assert!(!panel.pending);
        assert_eq!(panel.summary, "Previously loaded character information");
    }
    // A typed title refusal on a non-Select command is not a title refusal.
    panel.fields[2] = "0123456789abcdef0123456789abcdef".into();
    let visible = pend(&mut panel, Intent::Visible)?;
    let typed = wire::encode_ineligible_title(title);
    apply(&mut panel, &visible, &result(CommandStatus::Rejected, &typed));
    assert_eq!(panel.feedback, "The server refused the request");
    Ok(())
}

#[test]
fn p12a_typed_refusal_requires_negotiation_and_accepts_a_duplicate_reply() -> Result<(), Error> {
    let title = wire::CharacterTitle::Globetrotter;
    let typed = wire::encode_ineligible_title(title);
    let mut panel = Panel {
        selected: true,
        summary: "Previously loaded character information".into(),
        ..Panel::default()
    };
    panel.fields[3] = title.id().to_string();
    for (selected, status, feedback) in [
        (false, CommandStatus::Rejected, "The server refused the request"),
        (true, CommandStatus::DuplicateReplay, "Locked or ineligible"),
        (true, CommandStatus::Accepted, "Invalid character information reply"),
    ] {
        panel.title_refusal_selected = selected;
        let select = pend(&mut panel, Intent::Select)?;
        apply(&mut panel, &select, &result(status, &typed));
        assert_eq!(panel.feedback, feedback);
        assert_eq!(panel.summary, "Previously loaded character information");
        assert!(!panel.pending);
    }
    Ok(())
}
