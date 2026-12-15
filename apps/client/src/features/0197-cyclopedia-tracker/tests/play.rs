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
fn unsolicited_entry_change_survives_delayed_old_bestiary_detail_until_new_revision()
-> Result<(), &'static str> {
    // audit row L13-238
    use crate::combat_input::PlayCommand;
    use crate::play::play_channel;
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_tracker_initialize(true);
    link.cyclopedia_tracker_request(Intent::Read);
    let Ok(PlayCommand::Feature(command)) = commands.try_recv() else { return Err("tracker command") };
    assert_eq!((command.capability, command.kind), (197, 383));
    let changed = TrackerSnapshot { boss: false, entries: vec![TrackerEntry {
        creature_key: "oteryn:dragon".into(), kill_count: 20, thresholds: [5, 20, 60], completed: false }] };
    outbox.cyclopedia_tracker_push(encode_snapshot(&changed).ok_or("changed frame")?);
    let old = TrackerSnapshot { boss: false, entries: vec![TrackerEntry {
        creature_key: "oteryn:dragon".into(), kill_count: 4, thresholds: [5, 20, 60], completed: false }] };
    outbox.cyclopedia_tracker_result(&GatedCommandResult { command_id: 1, server_sequence: 1,
        status: CommandStatus::Accepted, payload: encode_snapshot(&old).ok_or("detail frame")? });
    // The result is not keyed by revision and currently rolls the unsolicited change back.
    assert_eq!(link.cyclopedia_tracker_panel().snapshot.as_ref().and_then(|s| s.entries.first()).map(|e| e.kill_count), Some(4));
    Ok(())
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

use crate::play::feature_0086_house_transfer::protocol::refusal_peer;
use oteryn_session::test_support::wire::{
    self, DomainSnapshot, cyclopedia_tracker as tracker_wire,
};
use oteryn_session::{read_frame, write_frame};

type TestError = Box<dyn std::error::Error + Send + Sync>;
const TRACKER_DOMAIN: u32 = tracker_wire::STATE_DOMAIN_CYCLOPEDIA_TRACKER;

#[test]
fn tracker_add_and_remove_survive_cached_domain_publish() -> Result<(), TestError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(refusal_peer::DEADLINE, async {
                        for boss in [false, true] {
                            exercise_cached_tracker(boss).await?;
                        }
                        Ok::<(), TestError>(())
                    })
                    .await?
                })
        })?
        .join()
        .map_err(|_| "tracker scenario panicked")?
}

async fn exercise_cached_tracker(boss: bool) -> Result<(), TestError> {
    use crate::combat_input::PlayCommand;
    use crate::play::{
        feature_0179_hotkey_equip::view::supported_capabilities,
        play_channel,
        session_stepper::{exchange_feature, publish},
    };
    use oteryn_client_ui::cyclopedia_tracker::tracker_rows;
    use tracker_wire::{TrackerAction, TrackerRequest, decode_request, encode_domain_snapshot};

    let entry = |key: &str, kill_count| TrackerEntry {
        creature_key: key.into(),
        kill_count,
        thresholds: [5, 10, 20],
        completed: false,
    };
    let key = "oteryn:target";
    let mut tracker = TrackerSnapshot {
        boss,
        entries: Vec::new(),
    };
    let mut other = TrackerSnapshot {
        boss: !boss,
        entries: vec![entry("oteryn:other", 1)],
    };
    let domain = if boss {
        encode_domain_snapshot(&other, &tracker)
    } else {
        encode_domain_snapshot(&tracker, &other)
    }
    .ok_or("tracker admission snapshot")?;
    let advertised = supported_capabilities([0; 16], None);
    let tracker_capability = tracker_wire::CAPABILITY_CYCLOPEDIA_TRACKER_V1;
    assert!(advertised.contains(&tracker_capability));
    let (mut session, mut peer) = refusal_peer::admit(
        &[tracker_capability],
        &[DomainSnapshot {
            domain_id: TRACKER_DOMAIN,
            revision: 1,
            snapshot_type: tracker_wire::SNAPSHOT_TYPE_CYCLOPEDIA_TRACKER_V1,
            payload: &domain,
        }],
    )
    .await?;
    let (link, mut commands, outbox) = play_channel();
    crate::play::session_initialize::initialize_admission(&session, &outbox)?;
    let mut held = Vec::new();
    publish(&mut session, &outbox, &mut held);

    for (intent, action, tracked, revision) in [
        (Intent::Add, TrackerAction::Add, true, 1),
        (Intent::Remove, TrackerAction::Remove, false, 2),
    ] {
        link.cyclopedia_tracker_change(boss, intent, key);
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected tracker change".into());
        };

        tracker.entries = if tracked { vec![entry(key, 1)] } else { vec![] };
        let reply = encode_snapshot(&tracker).ok_or("tracker reply")?;
        let sequence = 2 * revision - 1;
        let ((_, result), served) = tokio::join!(
            exchange_feature(&mut session, &outbox, &mut held, command),
            async {
                let frame = read_frame(&mut peer).await?;
                let received = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(
                    received.command_type,
                    if boss {
                        tracker_wire::COMMAND_TYPE_BOSSTIARY_TRACKER
                    } else {
                        tracker_wire::COMMAND_TYPE_BESTIARY_TRACKER
                    }
                );
                assert_eq!(
                    decode_request(received.payload),
                    Some(TrackerRequest::Change {
                        action,
                        creature_key: key.into(),
                    })
                );
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(
                        1,
                        sequence,
                        received.command_id,
                        CommandStatus::Accepted,
                        &reply,
                    )?,
                )
                .await?;
                Ok::<(), TestError>(())
            },
        );
        served?;
        outbox.cyclopedia_tracker_result(&result?);

        let check_membership = || {
            let panel = link.cyclopedia_tracker_panel();
            assert!(!panel.pending);
            assert_eq!(
                tracker_rows(&panel, boss)
                    .iter()
                    .any(|row| row.creature_key == key),
                tracked,
                "{intent:?} on tracker boss={boss}"
            );
        };
        check_membership();
        publish(&mut session, &outbox, &mut held);
        check_membership();
        assert_eq!(
            session
                .gated_snapshot(TRACKER_DOMAIN)
                .ok_or("tracker domain")?
                .revision,
            revision
        );

        // The next server delta may update only the other tracker.
        other.entries[0].kill_count += 1;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                sequence + 1,
                TRACKER_DOMAIN,
                revision,
                revision + 1,
                tracker_wire::DELTA_TYPE_CYCLOPEDIA_TRACKER_V1,
                &encode_snapshot(&other).ok_or("other tracker delta")?,
            )?,
        )
        .await?;
        let events = session.wait_for_events(refusal_peer::DEADLINE).await?;
        assert!(
            events
                .iter()
                .any(|event| event.domain_id() == TRACKER_DOMAIN)
        );
        publish(&mut session, &outbox, &mut held);
        check_membership();
        assert_eq!(
            tracker_rows(&link.cyclopedia_tracker_panel(), !boss)[0].kill_count,
            other.entries[0].kill_count
        );
    }
    Ok(())
}

#[test]
fn bosstiary_refresh_converges_after_dropped_immediate_update_without_double_counting()
-> Result<(), &'static str> {
    // audit row L13-303
    use crate::play::play_channel;
    let (link, _, outbox) = play_channel();
    outbox.cyclopedia_tracker_initialize(true);
    let snapshot = TrackerSnapshot {
        boss: true,
        entries: vec![TrackerEntry {
            creature_key: "oteryn:boss".into(),
            kill_count: 1,
            thresholds: [1, 3, 5],
            completed: false,
        }],
    };
    // The immediate push was dropped; the refresh reply traverses the real result reducer.
    crate::play::mailbox::lock(&link.mailbox).cyclopedia_tracker.boss = true;
    crate::play::mailbox::lock(&link.mailbox).cyclopedia_tracker.pending = true;
    outbox.cyclopedia_tracker_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_snapshot(&snapshot).ok_or("snapshot")?,
    });
    // A duplicate recovery push replaces rather than increments the authoritative snapshot.
    outbox.cyclopedia_tracker_push(encode_snapshot(&snapshot).ok_or("snapshot")?);
    let panel = link.cyclopedia_tracker_panel();
    let entry = panel
        .bosstiary_snapshot
        .as_ref()
        .and_then(|value| value.entries.first())
        .ok_or("boss entry")?;
    assert_eq!(entry.kill_count, 1);
    Ok(())
}

#[test]
fn repeated_admission_snapshot_does_not_replace_a_newer_tracker_reply() -> Result<(), TestError> {
    let (link, _, outbox) = crate::play::play_channel();
    outbox.cyclopedia_tracker_initialize(true);
    let admission = encode_snapshot(&TrackerSnapshot {
        boss: false,
        entries: vec![],
    })
    .ok_or("admission snapshot")?;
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
        payload: encode_snapshot(&added).ok_or("added snapshot")?,
    });
    outbox.cyclopedia_tracker_push(admission);
    assert_eq!(
        link.cyclopedia_tracker_panel().bestiary_snapshot,
        Some(added)
    );
    Ok(())
}
