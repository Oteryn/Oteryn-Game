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
#[ignore = "requires the fresh P22d capture from the live node-boot wrapper"]
fn p22d_replays_live_tracker_widget() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, CombatReport};
    use crate::play::{
        Stepper, play_channel, session_initialize::initialize, session_stepper::publish,
    };
    use oteryn_protocol_oteryn::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1;
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
    use std::time::Duration;

    // Replay the exact snapshots exposed at the native Stepper boundary.
    struct TrackerCapture {
        payload: Option<Vec<u8>>,
        selected: bool,
    }

    impl Stepper for TrackerCapture {
        fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
            self.payload
                .clone()
                .filter(|_| domain == 98 && self.selected)
        }

        fn feature_selected(&self, capability: u32) -> bool {
            capability == CAPABILITY_CYCLOPEDIA_TRACKER_V1 && self.selected
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }

        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Err(SessionError::SessionUnusable)
        }
    }
    use oteryn_client_ui::cyclopedia_tracker::bestiary_rows;
    use std::path::PathBuf;

    let directory = PathBuf::from(std::env::var("P22D_CAPTURE_DIR")?);
    let binding = std::fs::read_to_string(directory.join("binding"))?;
    assert_eq!(binding, std::env::var("P22D_CAPTURE_BINDING")?);
    let fields: Vec<_> = binding.split(':').collect();
    let [
        session,
        before_sequence,
        after_sequence,
        before,
        after,
        relog_session,
        relog_sequence,
    ] = fields.as_slice()
    else {
        return Err("malformed P22d capture binding".into());
    };
    assert_eq!(session.len(), 36);
    assert_eq!(relog_session.len(), 36);
    assert_ne!(session, relog_session);
    let _: u64 = relog_sequence.parse()?;
    assert!(before_sequence.parse::<u64>()? < after_sequence.parse::<u64>()?);
    let before = before.parse::<u32>()?;
    let after = after.parse::<u32>()?;
    assert_eq!((before, after), (0, 1));
    let offered =
        crate::play::feature_0179_hotkey_equip::view::supported_capabilities([0; 16], None);
    let selected = offered.contains(&CAPABILITY_CYCLOPEDIA_TRACKER_V1);
    assert!(
        selected,
        "native admission must offer the live-selected tracker capability"
    );

    let (link, mut commands, outbox) = play_channel();
    let rat_rows = |link: &crate::play::PlayLink| {
        bestiary_rows(&link.cyclopedia_tracker_panel())
            .into_iter()
            .filter(|row| row.creature_key == "oteryn:creature.rat")
            .map(|row| row.kill_count)
            .collect::<Vec<_>>()
    };
    let mut held = Vec::new();
    let mut capture = TrackerCapture {
        payload: None,
        selected,
    };
    initialize(&capture, &outbox)?;
    assert!(link.cyclopedia_tracker_panel().selected);
    link.cyclopedia_tracker_change(false, Intent::Add, "oteryn:creature.rat");
    let Ok(crate::combat_input::PlayCommand::Feature(request)) = commands.try_recv() else {
        return Err("tracker did not send the Add request".into());
    };
    assert_eq!(request.capability, CAPABILITY_CYCLOPEDIA_TRACKER_V1);
    assert_eq!(request.kind, 383);
    assert_eq!(request.payload, b"\x01oteryn:creature.rat");
    let before_result = std::fs::read_to_string(directory.join("before-result"))?;
    let fields: Vec<_> = before_result.split(':').collect();
    let [command_id, server_sequence, status] = fields.as_slice() else {
        return Err("malformed P22d Add result metadata".into());
    };
    assert_eq!(*server_sequence, *before_sequence);
    assert_eq!(status.parse::<u32>()?, CommandStatus::Accepted as u32);
    outbox.cyclopedia_tracker_result(&GatedCommandResult {
        command_id: command_id.parse()?,
        status: CommandStatus::Accepted,
        server_sequence: server_sequence.parse()?,
        payload: std::fs::read(directory.join("before.bin"))?,
    });
    assert_eq!(rat_rows(&link), [before]);
    assert_ne!(
        rat_rows(&link),
        [after],
        "stale widget would satisfy the post-state"
    );
    link.cyclopedia_tracker_widget_toggle(false);
    assert!(link.cyclopedia_tracker_panel().bestiary_widget_open);
    let Ok(crate::combat_input::PlayCommand::Feature(read)) = commands.try_recv() else {
        return Err("opening the tracker did not send the Read request".into());
    };
    assert_eq!(
        (read.capability, read.kind),
        (CAPABILITY_CYCLOPEDIA_TRACKER_V1, 383)
    );
    assert!(read.payload.is_empty());
    capture.payload = Some(std::fs::read(directory.join("after.bin"))?);
    assert!(!publish(&mut capture, &outbox, &mut held));
    assert_eq!(rat_rows(&link), [after]);

    let (fresh, _commands, fresh_outbox) = play_channel();
    let mut relog = TrackerCapture {
        payload: Some(std::fs::read(directory.join("relog.bin"))?),
        selected,
    };
    assert!(rat_rows(&fresh).is_empty());
    initialize(&relog, &fresh_outbox)?;
    assert!(fresh.cyclopedia_tracker_panel().selected);
    assert!(!publish(&mut relog, &fresh_outbox, &mut Vec::new()));
    assert_eq!(rat_rows(&fresh), [after]);
    Ok(())
}
