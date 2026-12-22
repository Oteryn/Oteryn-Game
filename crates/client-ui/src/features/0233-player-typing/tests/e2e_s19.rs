//! S19 replay: the sender's transitions and the observer's deltas recorded from a node, applied
//! by the production composer, panel action and indicator panel.
use super::*;
use oteryn_client_runtime::{
    CommandStatus, WorldSpatialEntity,
    attack::{ActorPosition, EntityDetail, EntityKind, StepDirection},
    combat::EntityRef,
    player_typing,
};

type Error = Box<dyn std::error::Error>;

/// The recorded order of transitions: origin and state, with the observer's relog after the third.
const TRANSITIONS: [(&str, bool); 7] = [
    ("Manual", true),
    ("Manual", false),
    ("Manual", true),
    ("Manual", true),
    ("Manual", false),
    ("Composer", true),
    ("Composer", false),
];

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

/// The wire form of one typing update.
fn update_bytes(identity: &[u8], generation: u64, typing: bool) -> Vec<u8> {
    let mut bytes = vec![10, 16];
    bytes.extend_from_slice(identity);
    bytes.push(16);
    let mut value = generation;
    while value >= 0x80 {
        bytes.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    bytes.extend([value as u8, 24, u8::from(typing)]);
    bytes
}

fn visible(identity: [u8; 16], generation: u64) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity,
            generation,
        },
        position: ActorPosition {
            x: 1,
            y: 1,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

fn selected_panel() -> PlayerTypingPanel {
    let mut panel = PlayerTypingPanel::default();
    panel.initialize(true);
    panel
}

fn replay(text: &str, captured: bool) -> Result<(), Error> {
    let mut sender = selected_panel();
    let mut observer = selected_panel();
    let mut lines = text.lines();
    let now = std::time::Instant::now();
    for (at, (origin, typing)) in TRANSITIONS.iter().enumerate() {
        if at == 3 {
            let shown = lines
                .next()
                .and_then(|line| line.strip_prefix("relog "))
                .ok_or("relog line")?;
            observer = selected_panel();
            let now = panel_text(&observer);
            assert!(now.contains("Visible typing players: 0"), "{now}");
            if captured {
                assert_eq!(hex(now.as_bytes()), shown);
            }
        }
        let line = lines.next().ok_or("typing line")?;
        let ["typing", got_origin, got_typing, status, shown] =
            line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        assert_eq!((got_origin, got_typing == "1"), (*origin, *typing), "{at}");
        assert_eq!(status, "Accepted");
        let command = if *origin == "Composer" {
            composer(&mut sender, true, if *typing { "x" } else { "" }, now)
        } else {
            protocol::request(&mut sender, *typing)
        }
        .ok_or("no command")?;
        protocol::apply_result(
            &mut sender,
            command,
            PlayerTypingResponse {
                status: CommandStatus::Accepted,
            },
        );
        assert_eq!(sender.own_typing, *typing, "{at}");
        if captured {
            assert_eq!(hex(panel_text(&sender).as_bytes()), shown, "{at}");
        }

        let line = lines.next().ok_or("seen line")?;
        let ["seen", identity, generation, got_typing, shown] =
            line.split(' ').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed capture line: {line}").into());
        };
        assert_eq!(got_typing == "1", *typing, "{at}");
        let identity: [u8; 16] = unhex(identity)?.try_into().map_err(|_| "identity")?;
        let generation: u64 = generation.parse()?;
        let update = player_typing::decode_update(&update_bytes(&identity, generation, *typing))
            .map_err(|error| format!("{error:?}"))?;
        protocol::reduce(&mut observer, update);
        protocol::retain_visible(&mut observer, &[visible(identity, generation)]);
        let now = panel_text(&observer);
        assert_eq!(observer.indicators.len(), usize::from(*typing), "{now}");
        assert!(
            now.contains(&format!("Visible typing players: {}", u8::from(*typing))),
            "{now}"
        );
        if captured {
            assert_eq!(hex(now.as_bytes()), shown, "{at}");
        }
    }
    assert!(lines.next().is_none(), "extra capture line");
    Ok(())
}

fn fixture() -> String {
    let mut text = String::new();
    for (at, (origin, typing)) in TRANSITIONS.iter().enumerate() {
        if at == 3 {
            text.push_str("relog *\n");
        }
        let typing = u8::from(*typing);
        text.push_str(&format!("typing {origin} {typing} Accepted *\n"));
        text.push_str(&format!("seen {} 1 {typing} *\n", hex(&[7; 16])));
    }
    text
}

#[test]
fn e2e_s19_client_replays_typing_panels() -> Result<(), Error> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => replay(
            &std::fs::read_to_string(std::path::Path::new(&path).join("s19-exchanges.txt"))?,
            true,
        ),
        None => replay(&fixture(), false),
    }
}
