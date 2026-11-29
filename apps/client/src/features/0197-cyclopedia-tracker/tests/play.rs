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
fn repeated_admission_snapshot_does_not_replace_a_newer_tracker_reply() {
    let (link, _, outbox) = crate::play::play_channel();
    outbox.cyclopedia_tracker_initialize(true);
    let admission = encode_snapshot(&TrackerSnapshot {
        boss: false,
        entries: vec![],
    })
    .unwrap();
    outbox.cyclopedia_tracker_push(admission.clone());
    let added = TrackerSnapshot {
        boss: false,
        entries: vec![TrackerEntry {
            creature_key: "oteryn:creature.rat".into(),
            kill_count: 0,
            thresholds: [10, 100, 500],
            completed: false,
        }],
    };
    outbox.cyclopedia_tracker_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: encode_snapshot(&added).unwrap(),
    });
    outbox.cyclopedia_tracker_push(admission);
    assert_eq!(
        link.cyclopedia_tracker_panel().bestiary_snapshot,
        Some(added)
    );
}

#[test]
#[ignore = "requires the fresh P22d capture from the live node-boot wrapper"]
#[cfg(bevy_shell)]
fn p22d_replays_live_tracker_widget() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{
        play_channel, session_initialize::initialize_admission, session_loop::exchange_feature,
        session_stepper::publish,
    };
    use crate::{bevy_shell::TrackerReplayWindow, combat_input::PlayCommand};
    use oteryn_client_ui::cyclopedia_tracker::bestiary_rows;
    use oteryn_protocol_oteryn::{
        MessageType, actor_spell, attack, cyclopedia_character as character,
        cyclopedia_tracker as tracker, decode_wire_envelope, world_spatial,
    };
    use oteryn_session::{Admission, CharacterId, Session, read_frame};
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use std::time::Duration;
    use tokio::io::{AsyncRead, ReadBuf};

    const RAT: &str = "oteryn:creature.rat";

    // Keep the replay transport open at the end of the capture. The real Session
    // services idle pushes until its deadline, with no synthetic EOF or frames.
    struct CapturedInput<'a>(&'a [u8]);
    impl AsyncRead for CapturedInput<'_> {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let input = &mut self.get_mut().0;
            if input.is_empty() {
                return Poll::Pending;
            }
            let length = input.len().min(buf.remaining());
            buf.put_slice(&input[..length]);
            *input = &input[length..];
            Poll::Ready(Ok(()))
        }
    }

    fn drive<T>(task: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("P22d replay runtime")
            .block_on(task)
    }

    let directory = std::path::PathBuf::from(std::env::var("P22D_CAPTURE_DIR")?);
    let binding = std::fs::read_to_string(directory.join("binding"))?;
    assert_eq!(binding, std::env::var("P22D_CAPTURE_BINDING")?);
    let fields: Vec<_> = binding.split(':').collect();
    let [
        live_id,
        add_sequence,
        refresh_sequence,
        "0",
        "1",
        relog_id,
        relog_sequence,
        seal,
    ] = fields.as_slice()
    else {
        return Err("malformed P22d capture binding".into());
    };
    let add_sequence: u64 = add_sequence.parse()?;
    let refresh_sequence: u64 = refresh_sequence.parse()?;
    let relog_sequence: u64 = relog_sequence.parse()?;
    assert!(add_sequence < refresh_sequence);
    assert_ne!(live_id, relog_id);
    let live_server = std::fs::read(directory.join("live-server.bin"))?;
    let live_client = std::fs::read(directory.join("live-client.bin"))?;
    let relog_server = std::fs::read(directory.join("relog-server.bin"))?;
    let relog_client = std::fs::read(directory.join("relog-client.bin"))?;
    let character = std::fs::read(directory.join("character.bin"))?;
    use sha2::{Digest, Sha256};
    let mut computed = Sha256::new();
    for bytes in [
        &live_server,
        &live_client,
        &relog_server,
        &relog_client,
        &character,
    ] {
        computed.update((bytes.len() as u64).to_le_bytes());
        computed.update(bytes);
    }
    let computed: String = computed
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(computed, *seal);
    let character_id = CharacterId::decode(&character)?;
    let offered = crate::play::feature_0179_hotkey_equip::view::supported_capabilities(
        *character_id.as_bytes(),
        None,
    );
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id,
        admission_material: b"offline-replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: &offered,
        deadline: Duration::from_secs(1),
    };
    let rat_rows = |panel: &CyclopediaTrackerPanel| {
        bestiary_rows(panel)
            .into_iter()
            .map(|row| (row.creature_key.clone(), row.kill_count))
            .collect::<Vec<_>>()
    };

    drive(async {
        for (id, relog, server, client) in [
            (*live_id, false, live_server, live_client),
            (*relog_id, true, relog_server, relog_client),
        ] {
            assert!(!server.is_empty() && !client.is_empty());
            let mut input = CapturedInput(&server);
            let mut output = Vec::new();
            let transport = tokio::io::join(&mut input, &mut output);
            let mut session = Session::admit(transport, admission).await?;
            let admitted_id = session.join_snapshot().game_session_id;
            let admitted_hex: String = admitted_id
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(admitted_hex, id.replace('-', ""));
            assert!(session.is_selected(tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1));
            let (link, mut commands, outbox) = play_channel();
            let mut held = Vec::new();
            initialize_admission(&session, &outbox)?;
            publish(&mut session, &outbox, &mut held);
            assert!(link.cyclopedia_tracker_panel().selected);
            assert_eq!(
                rat_rows(&link.cyclopedia_tracker_panel()),
                if relog {
                    vec![(RAT.to_owned(), 1)]
                } else {
                    vec![]
                }
            );
            let mut window = TrackerReplayWindow::new(link)?;
            let mut captured = client.as_slice();
            let mut tracker_commands = 0;
            while !captured.is_empty() {
                let frame = read_frame(&mut captured).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() != MessageType::ClientCommand {
                    // Native Session mirrors captured liveness probes on its own.
                    continue;
                }
                let command = envelope.client_command(envelope.connection_generation())?;
                let payload = command.payload;
                match command.command_type {
                    tracker::COMMAND_TYPE_BESTIARY_TRACKER => {
                        tracker_commands += 1;
                        let request = match (relog, tracker_commands) {
                            (false, 2) => {
                                window.add(RAT)?;
                                let PlayCommand::Feature(request) = commands.try_recv()? else {
                                    return Err(
                                        "tracker Add did not enqueue a feature command".into()
                                    );
                                };
                                request
                            }
                            (false, 1 | 3) | (true, 1) => {
                                window.open()?;
                                assert!(window.panel().bestiary_widget_open);
                                let PlayCommand::Feature(request) = commands.try_recv()? else {
                                    return Err(
                                        "opening tracker did not enqueue a Read command".into()
                                    );
                                };
                                request
                            }
                            _ => return Err("unexpected tracker command in capture".into()),
                        };
                        assert_eq!(request.kind, command.command_type);
                        assert_eq!(request.payload, payload);
                        let reply = exchange_feature(&mut session, &outbox, &request).await?;
                        assert_eq!(reply.command_id, command.command_id);
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        if !relog && tracker_commands == 2 {
                            assert_eq!(reply.server_sequence, add_sequence);
                        }
                        assert_eq!(
                            rat_rows(&window.panel()),
                            if relog {
                                vec![(RAT.to_owned(), 1)]
                            } else if tracker_commands == 1 {
                                vec![]
                            } else {
                                vec![(RAT.to_owned(), 0)]
                            },
                        );
                        window.assert_rat_count(if relog {
                            Some(1)
                        } else if tracker_commands == 1 {
                            None
                        } else {
                            Some(0)
                        });
                        if !relog && tracker_commands == 2 {
                            window.close()?;
                        }
                    }
                    character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB => {
                        session
                            .gated_command(
                                character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                                command.command_type,
                                payload,
                            )
                            .await?;
                    }
                    world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                        let direction = world_spatial::decode_step_intent_selected(
                            session.selected_capabilities(),
                            payload,
                        )
                        .map_err(|error| format!("{error:?}"))?;
                        session.step(direction).await?;
                    }
                    attack::COMMAND_TYPE_ATTACK_TARGET_INTENT => {
                        session
                            .attack_target(
                                attack::decode_attack_target_intent(payload)
                                    .map_err(|error| format!("{error:?}"))?
                                    .as_ref(),
                            )
                            .await?;
                    }
                    attack::COMMAND_TYPE_FIGHT_MODES_INTENT => {
                        session
                            .set_fight_modes(
                                &attack::decode_fight_modes_intent(payload)
                                    .map_err(|error| format!("{error:?}"))?,
                            )
                            .await?;
                    }
                    actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT => {
                        let cast = actor_spell::decode_spell_cast_intent(payload)
                            .map_err(|error| format!("{error:?}"))?;
                        session
                            .cast_spell(cast.spell, cast.target, cast.aim_at_target)
                            .await?;
                    }
                    _ => {
                        return Err(
                            format!("unexpected replay command {}", command.command_type).into(),
                        );
                    }
                }
                publish(&mut session, &outbox, &mut held);
            }
            assert_eq!(tracker_commands, if relog { 1 } else { 3 });
            session.service_liveness(Duration::from_millis(100)).await?;
            publish(&mut session, &outbox, &mut held);
            assert_eq!(rat_rows(&window.panel()), [(RAT.to_owned(), 1)]);
            assert!(window.panel().bestiary_widget_open);
            window.assert_rat_count(Some(1));
            if relog {
                assert!(session.last_server_sequence() >= relog_sequence);
                assert!(session.raw_cyclopedia_tracker_delta().is_none());
            } else {
                assert_eq!(
                    session
                        .raw_cyclopedia_tracker_delta()
                        .map(|delta| delta.server_sequence),
                    Some(refresh_sequence)
                );
            }
            drop(session);
            assert!(input.0.is_empty());
            let mut sent = output.as_slice();
            read_frame(&mut sent).await?; // Offline bootstrap; no live grant is copied.
            assert_eq!(sent, client);
        }
        Ok(())
    })
}
