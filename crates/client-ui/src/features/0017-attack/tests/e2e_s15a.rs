//! S15a replay: the own and rat rows recorded from a node at admission, at the end of the login
//! protection window and after the first monster damage, fed back into the production battle
//! panel.
use super::*;
use oteryn_client_runtime::attack::{ActorPosition, EntityDetail, StepDirection};

type Error = Box<dyn std::error::Error>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("malformed capture hex".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(&text[at..at + 2], 16)?))
        .collect()
}

/// The entity of one recorded row, its phase and the recorded row text.
fn parse(line: &str) -> Result<(String, WorldSpatialEntity, u8, String), Error> {
    let [
        "row",
        phase,
        kind,
        identity,
        generation,
        health,
        x,
        y,
        floor,
        text,
    ] = line.split(' ').collect::<Vec<_>>()[..]
    else {
        return Err(format!("malformed capture line: {line}").into());
    };
    let health: u8 = health.parse()?;
    let entity = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: match kind {
            "Player" => EntityKind::Player,
            "Creature" => EntityKind::Creature,
            other => return Err(format!("unexpected kind {other}").into()),
        },
        entity: EntityRef {
            identity: unhex(identity)?.try_into().map_err(|_| "identity")?,
            generation: generation.parse()?,
        },
        position: ActorPosition {
            x: x.parse()?,
            y: y.parse()?,
            floor: floor.parse()?,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: health,
        },
    };
    Ok((phase.to_owned(), entity, health, text.to_owned()))
}

fn replay(text: &str) -> Result<(), Error> {
    let mut panel = BattlePanel::default();
    let mut lines = text.lines();
    let mut own_health = Vec::new();
    for phase in ["admitted", "window-end", "damaged"] {
        let own = parse(lines.next().ok_or("own row")?)?;
        let rat = parse(lines.next().ok_or("rat row")?)?;
        assert_eq!((own.0.as_str(), rat.0.as_str()), (phase, phase));
        assert_eq!(own.1.kind, EntityKind::Player);
        assert_eq!(rat.1.kind, EntityKind::Creature);
        panel.replace_entities(&[own.1, rat.1], Some(own.1.position.floor));
        assert_eq!(panel.rows.len(), 2, "{phase}");
        for (_, entity, _, shown) in [&own, &rat] {
            let row = panel
                .rows
                .iter()
                .find(|row| row.entity == entity.entity)
                .ok_or("row absent")?;
            assert_eq!(&hex(row_text(row).as_bytes()), shown, "{phase}");
        }
        own_health.push(own.2);
    }
    let elapsed: u64 = lines
        .next()
        .and_then(|line| line.strip_prefix("damaged-after-ms "))
        .ok_or("elapsed line")?
        .parse()?;
    assert!(lines.next().is_none());
    assert_eq!(own_health[1], own_health[0], "lost health while protected");
    assert!(own_health[2] < own_health[1], "no loss after the window");
    assert!(elapsed >= 10_000, "damage inside the window: {elapsed}");
    Ok(())
}

fn fixture() -> Result<String, Error> {
    let mut text = String::new();
    for (phase, health) in [("admitted", 100_u8), ("window-end", 100), ("damaged", 96)] {
        for (kind, identity, percent, x) in [
            ("Player", [1_u8; 16], health, 10),
            ("Creature", [2; 16], 100, 11),
        ] {
            let line = format!(
                "row {phase} {kind} {} 1 {percent} {x} 20 7 ",
                hex(&identity)
            );
            let shown = format!("{kind} {}:1 — {percent}% ({x}, 20, 7)", hex(&identity));
            text.push_str(&line);
            text.push_str(&hex(shown.as_bytes()));
            text.push('\n');
        }
    }
    text.push_str("damaged-after-ms 11000\n");
    Ok(text)
}

#[test]
fn e2e_s15a_client_replays_login_protection_rows() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(&std::fs::read_to_string(
            std::path::Path::new(&path).join("s15a-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
