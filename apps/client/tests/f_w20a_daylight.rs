use oteryn_client::combat_input::{CombatCommand, CombatReport};
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, Stepper, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{
    Admission, LogoutResult, Recovery, Session, SessionError, SessionEvent, StepDirection,
    StepOutcome, read_frame, write_frame,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[6, 19];
const DEADLINE: Duration = Duration::from_secs(5);
const SESSION: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];
// Snapshot begin/chunk/commit and StateDelta captured from the dispatch
// PostgreSQL lost-dusk case. The TCP frame lengths are added by write_frame.
const JOIN_DAY: &[&[u8]] = &[
    &[8, 11, 16, 1, 34, 6, 8, 1, 16, 1, 24, 119],
    &[
        8, 12, 16, 1, 34, 123, 8, 1, 26, 119, 10, 92, 8, 1, 16, 1, 24, 2, 34, 84, 10, 32, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 18,
        0, 26, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 34, 28,
        8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1,
        34, 0, 40, 3, 56, 100, 10, 6, 8, 2, 24, 1, 34, 0, 10, 15, 8, 18, 24, 1, 34, 9, 8, 150, 8,
        16, 250, 1, 24, 215, 1,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
];
const DUSK_DELTA: &[u8] = &[
    8, 9, 16, 1, 24, 1, 34, 17, 8, 18, 24, 1, 32, 1, 42, 9, 8, 154, 8, 16, 243, 1, 24, 215, 1,
];
const RESUME_DAWN: &[&[u8]] = &[
    &[8, 11, 16, 2, 34, 8, 8, 1, 16, 1, 24, 120, 32, 1],
    &[
        8, 12, 16, 2, 34, 124, 8, 1, 26, 120, 10, 92, 8, 1, 16, 1, 24, 2, 34, 84, 10, 32, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 18,
        0, 26, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 34, 28,
        8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243, 225, 37, 214, 24, 1,
        34, 0, 40, 3, 56, 100, 10, 6, 8, 2, 24, 1, 34, 0, 10, 16, 8, 18, 16, 1, 24, 1, 34, 8, 8,
        232, 2, 16, 47, 24, 215, 1,
    ],
    &[8, 13, 16, 2, 34, 2, 8, 1],
];

#[test]
fn w20a_wire_join_dusk_and_resume_each_update_clock_and_ambient_once() -> TestResult {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join();
    match result {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Observe the real session's dusk publication at the handoff to the mailbox.
struct ObserveClock {
    session: Session<DuplexStream>,
    clock_events: Arc<AtomicUsize>,
}

impl Stepper for ObserveClock {
    async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, SessionError> {
        Stepper::step(&mut self.session, direction).await
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.session.serve(duration).await
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        let events = self.session.drain();
        let count = events
            .iter()
            .filter(|event| matches!(event, SessionEvent::WorldClock(_)))
            .count();
        self.clock_events.fetch_add(count, Ordering::Relaxed);
        events
    }

    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        self.session.combat(command).await
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Stepper::logout(&mut self.session).await
    }

    fn feature_selected(&self, capability: u32) -> bool {
        self.session.feature_selected(capability)
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        self.session.feature_snapshot(domain)
    }
}

async fn replay() -> TestResult {
    let (session, mut peer) = admit().await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let clock_events = Arc::new(AtomicUsize::new(0));
    let observed = ObserveClock {
        session,
        clock_events: Arc::clone(&clock_events),
    };
    let play = tokio::spawn(run_session(observed, commands, outbox));
    assert_render(&mut view, &link, "17:26", 250, None).await?;
    write_frame(&mut peer, DUSK_DELTA).await?;
    assert_render(&mut view, &link, "17:30", 243, Some(peer)).await?;
    tokio::time::timeout(DEADLINE, play).await??;
    assert_eq!(
        clock_events.load(Ordering::Relaxed),
        1,
        "dusk publication count before mailbox coalescing"
    );

    // Replay the same join prefix to obtain a real RecoveryState at the cursor
    // of a peer that lost the dusk frame before applying it.
    let (before_dusk, _) = admit().await?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let response = async {
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let request = envelope.client_resume()?;
        assert_eq!(request.last_applied_server_sequence, 0);
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&SESSION)?,
                connection_generation: 2,
                current_server_sequence: 1,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        send_snapshot(&mut peer, RESUME_DAWN).await
    };
    let (resumed, response) = tokio::join!(
        Session::resume(
            client,
            before_dusk.disconnect(),
            Recovery {
                reconnect_material: b"w20a-recovery",
                schema_revision: 1,
                client_build_id: "w20a-fixture",
                deadline: DEADLINE,
                appearance_items: None,
            },
        ),
        response,
    );
    response?;
    let resumed = resumed?;
    assert_eq!(resumed.last_server_sequence(), 1);
    let (link, commands, outbox) = play_channel();
    let play = tokio::spawn(run_session(resumed, commands, outbox));
    assert_render(&mut view, &link, "06:00", 47, Some(peer)).await?;
    tokio::time::timeout(DEADLINE, play).await??;
    Ok(())
}

async fn assert_render(
    view: &mut PlayView,
    link: &PlayLink,
    time: &str,
    ambient: u8,
    mut final_peer: Option<DuplexStream>,
) -> TestResult {
    let expect_end = final_peer.is_some();
    let publications = tokio::time::timeout(DEADLINE, async {
        let mut count = 0;
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    if pushed.world_clock.is_some() {
                        count += 1;
                        assert_eq!(count, 1, "duplicate clock publication for {time}");
                        drop(final_peer.take());
                    }
                    view.apply_pushed(&pushed)?;
                }
                Some(PlayEvent::Ended(_)) if expect_end => break,
                Some(PlayEvent::Ended(class)) => {
                    return Err(format!("session ended before the dusk frame: {class:?}").into());
                }
                Some(_) => {}
                None if count > 0 && !expect_end => break,
                None => tokio::task::yield_now().await,
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(count)
    })
    .await??;
    assert_eq!(publications, 1, "clock publications for {time}");
    assert_eq!(view.scene().sprites().lighting.ambient, [ambient; 3]);
    assert!(link.poll().is_none(), "the clock delivery must be drained");
    view.tick(link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.world_clock_text().as_deref(), Some(time));
    assert_eq!(view.scene().sprites().lighting.ambient, [ambient; 3]);
    Ok(())
}

async fn admit() -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let response = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&SESSION)?,
                world_id: wire::WorldId::decode(&SESSION)?,
                channel_id: wire::ChannelId::decode(&SESSION)?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        send_snapshot(&mut peer, JOIN_DAY).await
    };
    let (session, response) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&SESSION)?,
                admission_material: b"w20a-admission",
                client_build_id: "w20a-fixture",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        ),
        response,
    );
    response?;
    Ok((session?, peer))
}

async fn send_snapshot(peer: &mut DuplexStream, frames: &[&[u8]]) -> TestResult {
    for frame in frames {
        write_frame(peer, frame).await?;
    }
    Ok(())
}
