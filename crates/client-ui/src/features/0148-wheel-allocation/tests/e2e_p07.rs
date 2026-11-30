//! P07 replay: server Atelier current-state frames (gems, quotes, balances) and a stale-revision
//! Reveal refusal, applied through the production `request` and `apply_result`; the visible text
//! comes from `panel_text`.
use super::*;
use atelier::v2;

type Error = Box<dyn std::error::Error>;

struct Frames {
    receipt: Vec<u8>,
    wheel: Vec<u8>,
    atelier: Vec<u8>,
    resources: Option<Vec<u8>>,
}

struct Captured {
    query: Frames,
    stale: Frames,
    relog: Frames,
    expected: String,
    stale_command: Vec<u8>,
}

fn occurrence(byte: u8) -> [u8; 16] {
    let mut id = [byte; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn wire<T>(result: Result<T, impl std::fmt::Debug>) -> Result<T, Error> {
    result.map_err(|error| format!("{error:?}").into())
}

fn captured() -> Result<Captured, Error> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P07 live capture directory absent")?;
    let path = std::path::Path::new(&path);
    let invocation = std::env::var("P07_CAPTURE_INVOCATION")?;
    if invocation.len() != 64
        || !invocation.bytes().all(|byte| byte.is_ascii_hexdigit())
        || std::fs::read_to_string(path.join("p07-invocation.txt"))? != invocation
    {
        return Err("P07 capture belongs to another invocation".into());
    }
    let frames = |name: &str| -> Result<Frames, Error> {
        Ok(Frames {
            receipt: std::fs::read(path.join(format!("p07-{name}-receipt.bin")))?,
            wheel: std::fs::read(path.join(format!("p07-{name}-wheel.bin")))?,
            atelier: std::fs::read(path.join(format!("p07-{name}-atelier.bin")))?,
            resources: Some(std::fs::read(
                path.join(format!("p07-{name}-resources.bin")),
            )?),
        })
    };
    Ok(Captured {
        query: frames("query")?,
        stale: frames("stale")?,
        relog: frames("relog")?,
        expected: std::fs::read_to_string(path.join("p07-expected.txt"))?,
        stale_command: std::fs::read(path.join("p07-stale-command.bin"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn response(kind: u32, frames: &Frames) -> WheelResponse {
    WheelResponse {
        kind,
        status: CommandStatus::Accepted,
        payload: frames.receipt.clone(),
        wheel: Some(frames.wheel.clone()),
        atelier: Some(frames.atelier.clone()),
        gift_activation: None,
        resources: frames.resources.clone(),
    }
}

#[test]
#[ignore = "requires a fresh live P07 capture; run via the qualification runner"]
fn e2e_p07_replays_atelier_state_and_stale_reveal() -> Result<(), Error> {
    let captured = captured()?;
    let e = captured.expected.as_str();
    let revision: u64 = value(e, "revision")?.parse()?;
    let mut panel = WheelPanel {
        selected: true,
        atelier_v2: true,
        ..WheelPanel::default()
    };
    let view = wire(wheel::decode_wheel_reply(&captured.query.wheel))?;
    let receipt = wire(wheel::decode_wheel_reply(&captured.query.receipt))?;
    assert!(!receipt.refused);
    assert_eq!(receipt, view);
    assert_eq!(captured.query.wheel, captured.stale.wheel);
    assert_eq!(captured.query.atelier, captured.stale.atelier);
    assert_eq!(captured.query.resources, captured.stale.resources);
    assert_eq!(captured.query.receipt, captured.relog.receipt);
    assert_eq!(captured.query.wheel, captured.relog.wheel);
    assert_eq!(captured.query.atelier, captured.relog.atelier);
    assert_eq!(captured.query.resources, captured.relog.resources);
    let balance = wire(atelier::resources::decode_reply(
        captured
            .query
            .resources
            .as_deref()
            .ok_or("query resources")?,
    ))?;
    assert!(balance.lesser_gems > 0);
    assert!(balance.carried_gold.saturating_add(balance.bank_gold) >= 125_000);
    request(&mut panel, Intent::Refresh, occurrence(1)).ok_or("refresh")?;
    assert!(apply_result(&mut panel, &response(161, &captured.query)));
    assert_eq!(panel.feedback, Some("The server confirmed the request"));
    assert_eq!(panel.confirmed_wheel.as_ref(), Some(&view));
    assert_eq!(panel.confirmed_resources, Some(balance));
    let board = panel
        .vessel_board
        .clone()
        .ok_or("initial vessel board absent")?;
    let state = panel.confirmed_atelier.clone().ok_or("atelier state")?;
    assert_eq!(state.revision, revision);
    assert_eq!(state.gems.len().to_string(), value(e, "gems")?);
    assert_eq!(state.grades.len().to_string(), value(e, "grades")?);
    let quote = state
        .quality_quotes
        .iter()
        .find(|q| q.quality == 0)
        .ok_or("quote")?;
    assert_eq!(quote.reveal_gold, 125_000);
    let text = panel_text(&panel);
    let lines: Vec<&str> = text.split("\r\n").collect();
    let reveal = format!(
        "Reveal Lesser gem: {} gold and one matching unrevealed gem.",
        value(e, "reveal_gold_q0")?
    );
    assert!(lines.contains(&reveal.as_str()));
    let carried = panel
        .confirmed_resources
        .map(|b| b.carried_gold.to_string());
    assert_eq!(carried.as_deref(), Some(value(e, "carried_gold")?));
    let gold = lines
        .iter()
        .find(|l| l.starts_with("Gold: "))
        .ok_or("gold line")?;
    assert!(gold.starts_with(&format!("Gold: {} carried;", value(e, "carried_gold")?)));

    // Reveal carries the confirmed revision; the server refuses the stale one and nothing moves.
    let reveal = request(&mut panel, Intent::Reveal, occurrence(2)).ok_or("reveal")?;
    assert_eq!(reveal.kind, v2::COMMAND_TYPE_ATELIER_V2_MUTATE);
    let sent = wire(v2::decode_mutate(&reveal.payload))?;
    assert_eq!(sent.expected_revision, revision);
    let live = wire(v2::decode_mutate(&captured.stale_command))?;
    assert_eq!(live.mutation, sent.mutation);
    assert_eq!(
        live.expected_revision,
        revision.checked_add(99).ok_or("revision overflow")?
    );
    assert!(apply_result(
        &mut panel,
        &response(v2::COMMAND_TYPE_ATELIER_V2_MUTATE, &captured.stale)
    ));
    assert_eq!(value(e, "stale_refused")?, "true");
    assert_eq!(
        panel.feedback,
        Some("The server refused the change; check Premium, points, location and resources")
    );
    let after = panel.confirmed_atelier.clone().ok_or("atelier state")?;
    assert_eq!(
        after.revision.to_string(),
        value(e, "stale_current_revision")?
    );
    assert_eq!(after, state);
    assert_eq!(panel.confirmed_wheel.as_ref(), Some(&view));
    assert_eq!(panel.confirmed_resources, Some(balance));
    assert_eq!(panel.vessel_board.as_ref(), Some(&board));
    assert_eq!(
        panel
            .confirmed_resources
            .map(|b| b.carried_gold.to_string())
            .as_deref(),
        Some(value(e, "carried_gold")?)
    );

    // A receipt of the wrong command kind is not applied to the confirmed Atelier state.
    request(&mut panel, Intent::Reveal, occurrence(3)).ok_or("reveal")?;
    assert!(!apply_result(
        &mut panel,
        &response(v2::COMMAND_TYPE_ATELIER_V2_SET_LOCK, &captured.stale)
    ));
    assert_eq!(
        panel.feedback,
        Some("The response did not match this request; refresh and retry")
    );
    assert_eq!(panel.confirmed_atelier.as_ref(), Some(&after));
    Ok(())
}
