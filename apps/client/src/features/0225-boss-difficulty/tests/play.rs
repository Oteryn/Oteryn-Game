use oteryn_client_runtime::{
    boss_difficulty::{Reply, encode_reply},
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_client_ui::boss_difficulty::{BossDifficultyPanel, Intent, apply_result, request};
#[test]
fn controls_encode_exact_request_and_reply_and_refusal_are_visible() {
    let mut p = BossDifficultyPanel {
        selected: true,
        boss_key: "oteryn:dragon".into(),
        ..Default::default()
    };
    let c = request(&mut p, Intent::Open).unwrap_or_else(|| unreachable!());
    assert_eq!(c.payload, b"\x08\x04\x12\x0doteryn:dragon");
    let payload = encode_reply(&Reply::Window {
        context: [1; 16],
        boss_key: "oteryn:dragon".into(),
        boss_creature_key: "oteryn:dragon".into(),
        content_revision: "r1".into(),
        selected_difficulty: 2,
        personal_highest: 0,
        unlocked_max: 1,
        maximum_difficulty: 25,
    })
    .unwrap_or_default();
    let ok = GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    };
    assert!(apply_result(&mut p, &ok));
    assert_eq!(p.context, Some([1; 16]));
    let refused = GatedCommandResult {
        status: CommandStatus::Rejected,
        ..ok
    };
    assert!(!apply_result(&mut p, &refused));
    assert!(p.feedback.is_some());
}

use crate::play::feature_0225_boss_difficulty::view::native;

#[test]
fn boss_difficulty_native_controls_validate_and_send() {
    let mut p = BossDifficultyPanel {
        selected: true,
        ..Default::default()
    };
    assert!(native::submit(&mut p, Intent::Open, "oteryn:dragon", "", "2").is_some());
    assert!(p.pending);
    assert!(!native::enabled(&p));
    assert!(native::submit(&mut p, Intent::Open, "other", "", "2").is_none());
    assert_eq!(p.boss_key, "oteryn:dragon");
    p.pending = false;
    assert!(
        native::submit(
            &mut p,
            Intent::Preview,
            "oteryn:dragon",
            "éxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "2"
        )
        .is_none()
    );
    assert!(
        native::submit(
            &mut p,
            Intent::Preview,
            "oteryn:dragon",
            "01010101010101010101010101010101",
            "bad"
        )
        .is_none()
    );
    let command = native::submit(
        &mut p,
        Intent::Preview,
        "oteryn:dragon",
        "01010101010101010101010101010101",
        "2",
    );
    assert_eq!(command.map(|c| (c.capability, c.kind)), Some((225, 431)));
    assert_eq!(p.context, Some([1; 16]));
    apply_result(
        &mut p,
        &GatedCommandResult {
            command_id: 2,
            status: CommandStatus::Rejected,
            server_sequence: 2,
            payload: vec![],
        },
    );
    assert!(!p.pending);
    assert!(oteryn_client_ui::boss_difficulty::panel_text(&p).contains("refused"));
    assert!(native::enabled(&p));
    p.selected = false;
    assert!(!native::enabled(&p));
}

#[test]
fn boss_difficulty_native_actions_use_admitted_commands() {
    use crate::combat_input::PlayCommand;
    use crate::play::play_channel;
    use oteryn_client_runtime::boss_difficulty::{Request, decode_request};
    let (link, mut rx, _) = play_channel();
    let mut p = BossDifficultyPanel {
        selected: true,
        ..Default::default()
    };
    for (intent, expected) in [
        (
            Intent::Open,
            Request::OpenWithProgress {
                boss_key: "oteryn:dragon".into(),
            },
        ),
        (
            Intent::Preview,
            Request::Preview {
                context: [1; 16],
                difficulty: 2,
            },
        ),
        (
            Intent::Start,
            Request::Start {
                context: [1; 16],
                difficulty: 2,
            },
        ),
        (Intent::Cancel, Request::Cancel { context: [1; 16] }),
    ] {
        p.pending = false;
        let command = native::submit(
            &mut p,
            intent,
            "oteryn:dragon",
            "01010101010101010101010101010101",
            "2",
        );
        assert!(command.is_some());
        if let Some(command) = command {
            assert!(link.commands.send(PlayCommand::Feature(command)).is_ok());
        }
        let received = rx.try_recv();
        assert!(
            matches!(&received, Ok(PlayCommand::Feature(c)) if c.kind == 431 && c.capability == 225 && decode_request(&c.payload) == Ok(expected.clone()))
        );
    }
    for (context, difficulty) in [
        ("00000000000000000000000000000000", "2"),
        ("01010101010101010101010101010101", "29"),
    ] {
        p.pending = false;
        assert!(native::submit(&mut p, Intent::Start, "", context, difficulty).is_none());
        assert!(!p.pending);
    }
}

#[path = "context.rs"]
mod context;

#[test]
fn difficulty_dropdown_uses_the_server_confirmed_unlock_limit() {
    for maximum in [25, 28] {
        let reply = Reply::Window {
            context: [1; 16],
            boss_key: "oteryn:phosphorus".into(),
            boss_creature_key: "oteryn:phosphorus".into(),
            content_revision: "r1".into(),
            selected_difficulty: maximum,
            personal_highest: 2,
            unlocked_max: 3,
            maximum_difficulty: maximum,
        };
        assert_eq!(
            native::difficulty_levels(Some(&reply)).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }
    assert_eq!(native::difficulty_levels(None).collect::<Vec<_>>(), vec![0]);
}

#[test]
#[ignore = "requires W21 live capture from the current node-boot invocation"]
fn w21_live_boss_difficulty_replay() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use crate::play::{feature_0225_boss_difficulty::view::form, mailbox::lock, play_channel};

    const BOSS: &str = "oteryn:boss.mimar_haffar";
    let path = std::path::PathBuf::from(
        std::env::var_os("OTERYN_W21_CAPTURE_DIR").ok_or("missing W21 capture directory")?,
    );
    assert!(path.join("complete").is_file());
    let capture = std::fs::read_to_string(path.join("commands.txt"))?;
    let steps = [
        ("open", 0, "1"),
        ("preview", 1, "1"),
        ("cancel", 3, "1"),
        ("open-locked", 0, "1"),
        ("start-locked", 2, "2"),
        ("preview-retained", 1, "1"),
        ("relog-open", 0, "1"),
        ("start-unlocked", 2, "1"),
    ];
    assert_eq!(capture.lines().count(), steps.len());
    let (mut link, mut commands, mut outbox) = play_channel();
    let mut session = "";
    let mut pity = false;
    let mut previous = (0, 0);
    let mut closed_context = None;
    let mut refused_context = None;
    let mut fresh_context = None;
    for (line, (step, action, choice)) in capture.lines().zip(steps) {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let [
            actual_step,
            captured_session,
            captured_pity,
            command_id,
            sequence,
            request,
            reply,
        ] = fields.as_slice()
        else {
            return Err("invalid W21 capture record".into());
        };
        assert_eq!(*actual_step, step);
        assert_eq!(captured_session.len(), 36);
        let captured_pity = captured_pity.parse::<bool>()?;
        if step == "relog-open" {
            assert_ne!(*captured_session, session);
            (link, commands, outbox) = play_channel();
            previous = (0, 0);
        } else if step != "open" {
            assert_eq!(*captured_session, session);
            assert_eq!(captured_pity, pity);
        }
        if matches!(step, "open" | "relog-open") {
            session = captured_session;
            pity = captured_pity;
            outbox.boss_difficulty_initialize(true, pity);
        }
        let result = GatedCommandResult {
            command_id: command_id.parse()?,
            status: CommandStatus::Accepted,
            server_sequence: sequence.parse()?,
            payload: w21_decode_hex(reply)?,
        };
        assert!(result.command_id > previous.0 && result.server_sequence > previous.1);
        previous = (result.command_id, result.server_sequence);

        let form = form(&link);
        if action == 0 {
            if matches!(step, "open" | "relog-open") {
                assert!(!(form.snapshot)(&lock(&link.mailbox)).0);
            }
            use oteryn_client_ui::boss_encounter::Intent as BossIntent;
            use oteryn_protocol_oteryn::boss_encounter as wire;
            outbox.boss_encounter_initialize(true);
            link.boss_encounter_edit(0, BOSS.to_owned());
            link.boss_encounter_request(BossIntent::Enter);
            let PlayCommand::Feature(command) = commands.try_recv()? else {
                return Err("W21 lever control emitted a non-feature command".into());
            };
            assert_eq!(
                (command.capability, command.kind),
                (
                    wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                    wire::COMMAND_TYPE_BOSS_LEVER
                )
            );
            assert_eq!(command.payload, w21_decode_hex(request)?);
            assert!(commands.try_recv().is_err());
            outbox.boss_encounter_result(&result);
        } else {
            let mut mailbox = lock(&link.mailbox);
            let (_, pending, mut values, _) = (form.snapshot)(&mailbox);
            assert!(!pending);
            values[2] = choice.to_owned();
            (form.submit)(&mut mailbox, &link.commands, action, values);
            if step == "start-locked" {
                assert!(!(form.snapshot)(&mailbox).1);
                assert!(mailbox.boss_difficulty.feedback.is_none());
                assert!(commands.try_recv().is_err());
            } else {
                assert!((form.snapshot)(&mailbox).1);
            }
            drop(mailbox);

            if step == "start-locked" {
                // The live row probes the wire rule separately from the blocked control.
                use oteryn_client_runtime::boss_difficulty::{Request, decode_request};
                assert_eq!(
                    decode_request(&w21_decode_hex(request)?),
                    Ok(Request::Start {
                        context: refused_context.ok_or("missing locked draft")?,
                        difficulty: 2
                    })
                );
                let (reply, _) =
                    oteryn_client_ui::boss_difficulty_pity::decode(pity, &result.payload)
                        .ok_or("missing locked refusal")?;
                assert_eq!(
                    reply,
                    Reply::Refused {
                        context: refused_context,
                        reason: oteryn_client_runtime::boss_difficulty::Refusal::DifficultyLocked,
                    }
                );
            } else {
                let PlayCommand::Feature(command) = commands.try_recv()? else {
                    return Err("W21 form emitted a non-feature command".into());
                };
                assert_eq!((command.capability, command.kind), (225, 431));
                assert_eq!(command.payload, w21_decode_hex(request)?);
                assert!(commands.try_recv().is_err());
            }
            outbox.boss_difficulty_result(&result);
        }

        let (open, pending, fields, rendered) = (form.snapshot)(&lock(&link.mailbox));
        assert!(open && !pending);
        let panel = link.boss_difficulty_panel();
        match (step, panel.reply) {
            ("cancel" | "start-unlocked", Some(Reply::Closed { context })) => {
                assert_eq!(
                    Some(context),
                    if step == "cancel" {
                        closed_context
                    } else {
                        fresh_context
                    }
                );
                assert!(fields[1].is_empty());
                assert!(
                    rendered
                        .lines()
                        .any(|line| line == "Difficulty window closed by server")
                );
            }
            (
                _,
                Some(Reply::Window {
                    context,
                    boss_key,
                    boss_creature_key,
                    selected_difficulty,
                    personal_highest: 0,
                    unlocked_max: 1,
                    maximum_difficulty: 25,
                    ..
                }),
            ) if matches!(
                step,
                "open"
                    | "preview"
                    | "open-locked"
                    | "relog-open"
                    | "start-locked"
                    | "preview-retained"
            ) =>
            {
                assert_eq!(boss_key, BOSS);
                assert_eq!(boss_creature_key, "oteryn:creature.mimar_haffar");
                assert_eq!(selected_difficulty, 1);
                assert_eq!(fields[2], "1");
                assert_eq!(rendered.lines().next(), Some("Difficulty 1-1"));
                if step == "start-locked" {
                    assert!(
                        rendered
                            .lines()
                            .any(|line| line == "The server refused the difficulty choice")
                    );
                }
                assert_eq!(
                    rendered
                        .lines()
                        .filter(|line| line.starts_with("Selected difficulty:"))
                        .collect::<Vec<_>>(),
                    ["Selected difficulty: 1"]
                );
                match step {
                    "open" => closed_context = Some(context),
                    "preview" => assert_eq!(Some(context), closed_context),
                    "start-locked" | "preview-retained" => {
                        assert_eq!(Some(context), refused_context);
                        assert_eq!(panel.context, refused_context);
                    }
                    "open-locked" => {
                        assert_ne!(Some(context), closed_context);
                        refused_context = Some(context);
                    }
                    _ => {
                        assert_ne!(Some(context), closed_context);
                        assert_ne!(Some(context), refused_context);
                        fresh_context = Some(context);
                    }
                }
            }
            other => return Err(format!("unexpected rendered W21 outcome {other:?}").into()),
        }
    }
    Ok(())
}

fn w21_decode_hex(text: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let (pairs, remainder) = text.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("incomplete hex byte in W21 capture".into());
    }
    pairs
        .iter()
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect()
}
