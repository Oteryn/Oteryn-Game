//! Replays the battle frames around each rat kill of the W06 client row through the panel.
use super::*;
use oteryn_client_runtime::attack::{ActorPosition, EntityDetail, StepDirection};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn unhex(hex: &str) -> TestResult<Vec<u8>> {
    if hex == "-" {
        return Ok(Vec::new());
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| {
            let pair = hex.get(at..at + 2).ok_or("odd hex")?;
            Ok(u8::from_str_radix(pair, 16)?)
        })
        .collect()
}

fn utf8(hex: &str) -> TestResult<String> {
    Ok(String::from_utf8(unhex(hex)?)?)
}

fn row(fields: &[&str]) -> TestResult<(WorldSpatialEntity, String)> {
    let [kind, identity, generation, health, x, y, floor, text] = fields else {
        return Err(format!("row line: {fields:?}").into());
    };
    let entity = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: match *kind {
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
            health_percent: health.parse()?,
        },
    };
    Ok((entity, utf8(text)?))
}

fn replay(capture: &str) -> TestResult {
    let mut panel = BattlePanel::default();
    let mut floor = None;
    let mut rows = Vec::new();
    let (mut present, mut absent) = (0, 0);
    for line in capture.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields.as_slice() {
            ["frame", value] => {
                floor = Some(value.parse()?);
                rows.clear();
            }
            ["row", rest @ ..] => rows.push(row(rest)?),
            ["target", identity, state] => {
                let entities: Vec<_> = rows.iter().map(|(entity, _)| *entity).collect();
                panel.replace_entities(&entities, floor);
                assert_eq!(panel.rows.len(), rows.len());
                for (entity, text) in &rows {
                    let shown = panel
                        .rows
                        .iter()
                        .find(|shown| shown.entity == entity.entity)
                        .ok_or("row absent from the panel")?;
                    assert_eq!(row_text(shown), *text);
                }
                let target = unhex(identity)?;
                let listed = panel
                    .rows
                    .iter()
                    .any(|shown| shown.entity.identity[..] == target[..]);
                assert_eq!(listed, *state == "present", "{line}");
                if listed {
                    present += 1;
                } else {
                    absent += 1;
                }
            }
            _ => return Err(format!("capture line: {line}").into()),
        }
    }
    assert!(present > 0 && absent > 0, "no kill in the capture");
    Ok(())
}

fn fixture() -> String {
    let rat = "02".repeat(16);
    format!(
        "frame 7\nrow Creature {rat} 1 100 100 200 7 43726561747572652030323032303230323032303230323032303230323032303230323032303230323a3120e28094203130302520283130302c203230302c203729\ntarget {rat} present\nframe 7\ntarget {rat} absent\n"
    )
}

#[test]
fn e2e_w06_replays_the_client_row() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w06-exchanges.txt"),
        )?),
        None => replay(&fixture()),
    }
}
