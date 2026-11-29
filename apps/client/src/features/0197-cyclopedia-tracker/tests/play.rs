use oteryn_client_runtime::{
    cyclopedia_tracker::{TrackerEntry, TrackerSnapshot, encode_snapshot},
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_client_ui::cyclopedia_tracker::{CyclopediaTrackerPanel, Intent, apply_result, request};
#[test]
fn controls_encode_exact_request_and_reply_and_refusal_are_visible() {
    let mut p = CyclopediaTrackerPanel {
        selected: true,
        creature_key: "oteryn:dragon".into(),
        ..Default::default()
    };
    let c = request(&mut p, Intent::Add).unwrap_or_else(|| unreachable!());
    assert_eq!(c.payload, b"\x01oteryn:dragon");
    let payload = encode_snapshot(&TrackerSnapshot {
        boss: false,
        entries: vec![TrackerEntry {
            creature_key: "oteryn:dragon".into(),
            kill_count: 4,
            thresholds: [5, 20, 60],
            completed: false,
        }],
    })
    .unwrap_or_default();
    let ok = GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    };
    assert!(apply_result(&mut p, &ok));
    assert_eq!(p.snapshot.as_ref().map(|v| v.entries.len()), Some(1));
    let refused = GatedCommandResult {
        status: CommandStatus::Rejected,
        ..ok
    };
    assert!(!apply_result(&mut p, &refused));
    assert!(p.feedback.is_some());
}

#[test]
fn tracker_widgets_round_trip_admitted_commands_and_keep_independent_state()
-> Result<(), &'static str> {
    use crate::combat_input::PlayCommand;
    use crate::play::{mailbox, play_channel};
    use oteryn_client_ui::cyclopedia_tracker::{
        TrackerSort, bestiary_rows, tracker_rows, tracker_selection,
    };
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_tracker_initialize(true);
    {
        let mut m = mailbox::lock(&outbox.0);
        m.cyclopedia_tracker.sort = TrackerSort::Remaining;
        m.cyclopedia_tracker.hide_completed = true;
    }
    let entry = |key: &str, kills, completed| TrackerEntry {
        creature_key: key.into(),
        kill_count: kills,
        thresholds: [5, 10, 20],
        completed,
    };
    for (boss, kind, entries) in [
        (
            false,
            383,
            vec![
                entry("oteryn:rat", 9, false),
                entry("oteryn:bear", 18, false),
            ],
        ),
        (
            true,
            384,
            vec![
                entry("oteryn:boss_a", 20, true),
                entry("oteryn:boss_b", 4, false),
            ],
        ),
    ] {
        mailbox::lock(&outbox.0).cyclopedia_tracker.boss = boss;
        link.cyclopedia_tracker_request(Intent::Read);
        let Ok(PlayCommand::Feature(command)) = commands.try_recv() else {
            return Err("tracker command");
        };
        assert_eq!((command.capability, command.kind), (197, kind));
        assert!(command.payload.is_empty());
        outbox.cyclopedia_tracker_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_snapshot(&TrackerSnapshot { boss, entries }).ok_or("snapshot")?,
        });
        assert!(!link.cyclopedia_tracker_panel().pending);
    }
    {
        let mut m = mailbox::lock(&outbox.0);
        m.cyclopedia_tracker.boss_sort = TrackerSort::Kills;
        m.cyclopedia_tracker.boss_search = "boss".into();
    }
    let p = link.cyclopedia_tracker_panel();
    assert_eq!(bestiary_rows(&p)[0].creature_key, "oteryn:rat");
    assert_eq!(tracker_rows(&p, true)[0].creature_key, "oteryn:boss_a");
    assert_eq!(tracker_selection(&p, true, "oteryn:boss_b"), Some(1));
    outbox.cyclopedia_tracker_push(
        encode_snapshot(&TrackerSnapshot {
            boss: false,
            entries: vec![],
        })
        .ok_or("push")?,
    );
    assert!(bestiary_rows(&link.cyclopedia_tracker_panel()).is_empty());
    assert_eq!(
        tracker_rows(&link.cyclopedia_tracker_panel(), true).len(),
        2
    );
    Ok(())
}

#[test]
#[ignore = "requires a fresh P22a node-boot capture"]
fn e2e_p22a_replays_live_tracker_controls() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        combat_input::PlayCommand,
        play::{Stepper, play_channel},
    };
    use oteryn_client_ui::cyclopedia_tracker::{panel_text, widget_rows};
    use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerRefusal, decode_refusal};
    use oteryn_session::qualification_replay::replay_production_path;
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, LogoutResult};
    use std::time::Duration;

    const RAT: &str = "oteryn:creature.rat";
    const UNKNOWN: &str = "oteryn:creature.no-such-race-p22a";
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let directory = std::path::Path::new(&directory);
    let character = std::fs::read(directory.join("p22a-character.bin"))?;
    let character: [u8; 16] = character
        .try_into()
        .map_err(|_| "invalid captured character id")?;
    let mut capabilities = CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    capabilities.sort_unstable();
    capabilities.dedup();

    let expected_sessions: &[&[(bool, Intent, &str, bool)]] = &[
        &[
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
            (false, Intent::Add, RAT, true),
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
            (false, Intent::Add, UNKNOWN, true),
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
        ],
        &[
            (false, Intent::Read, "", true),
            (true, Intent::Read, "", true),
            (false, Intent::Remove, RAT, false),
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
        ],
        &[
            (false, Intent::Read, "", false),
            (true, Intent::Read, "", false),
        ],
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for (phase, expected) in expected_sessions.iter().enumerate() {
            let phase = phase + 1;
            let incoming = std::fs::read(directory.join(format!("p22a-{phase}-server.bin")))?;
            let outgoing = std::fs::read(directory.join(format!("p22a-{phase}-commands.bin")))?;
            let admission = Admission {
                schema_revision: 1,
                character_id: CharacterId::decode(&character).map_err(|e| format!("{e:?}"))?,
                // The replay compares all bytes following ClientBootstrap. No credentials are saved.
                admission_material: b"p22a-wire-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: &capabilities,
                appearance_items: None,
                deadline: Duration::from_secs(2),
            };
            replay_production_path(&incoming, &outgoing, admission, async |session| {
                let (link, mut commands, outbox) = play_channel();
                assert!(session.feature_selected(197));
                outbox.cyclopedia_tracker_initialize(session.feature_selected(197));
                for (index, &(boss, intent, key, rat)) in expected.iter().enumerate() {
                    if index < 2 {
                        link.cyclopedia_tracker_widget_toggle(boss);
                    } else {
                        link.cyclopedia_tracker_change(boss, intent, key);
                    }
                    let PlayCommand::Feature(command) = commands.try_recv()? else {
                        return Err("tracker control did not emit a feature command".into());
                    };
                    assert_eq!(command.capability, 197);
                    assert_eq!(command.kind, if boss { 384 } else { 383 });
                    assert!(commands.try_recv().is_err());

                    let reply = Stepper::feature(session, &command).await?;
                    let refused = key == UNKNOWN;
                    assert_eq!(
                        reply.status,
                        if refused {
                            CommandStatus::Rejected
                        } else {
                            CommandStatus::Accepted
                        }
                    );
                    if refused {
                        assert_eq!(
                            decode_refusal(&reply.payload),
                            Some(TrackerRefusal::UnknownCreature)
                        );
                    }
                    outbox.cyclopedia_tracker_result(&reply);

                    let panel = link.cyclopedia_tracker_panel();
                    assert!(!panel.pending);
                    let expected_rows: Vec<_> = rat
                        .then(|| (RAT.to_owned(), "rat: 0/250 kills".to_owned()))
                        .into_iter()
                        .collect();
                    assert_eq!(widget_rows(&panel, false), expected_rows);
                    assert!(widget_rows(&panel, true).is_empty());
                    assert!(panel.bestiary_widget_open);
                    assert_eq!(panel.bosstiary_widget_open, index > 0);
                    assert_eq!(
                        panel.widget_feedback[usize::from(boss)],
                        refused.then_some("The server refused the tracker action")
                    );
                    if !refused {
                        let mut expected_text = if boss {
                            "Bosstiary tracker\n".to_owned()
                        } else {
                            "Bestiary tracker\n".to_owned()
                        };
                        if !boss && rat {
                            expected_text
                                .push_str("oteryn:creature.rat: 0 kills (10 / 100 / 250)\n");
                        }
                        assert_eq!(panel_text(&panel), expected_text);
                    }
                }
                let logout = session.logout().await?;
                assert_eq!(logout.status, CommandStatus::Accepted);
                assert_eq!(logout.result, Some(LogoutResult::Accepted));
                session.drain_through_logout(logout).await?;
                Ok(())
            })
            .await?;
        }
        Ok(())
    })
}
