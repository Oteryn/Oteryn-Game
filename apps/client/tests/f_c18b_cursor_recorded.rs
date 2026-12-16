//! Synthetic wire recording through native click input, the session task and the play mailbox.
//! The frozen frames were captured from the protocol-oteryn encoders.

use oteryn_client::combat_input::{CombatCommand, CombatReport, PlayCommand};
use oteryn_client::play::{PlayEvent, PlayLink, PlayView, play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, Admission, CharacterId, PresentationEventKind, Session, SpellCastDisposition,
    read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio::sync::mpsc::{
    UnboundedReceiver, UnboundedSender, error::TryRecvError, unbounded_channel,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn recorded_cursor_casts_apply_mana_and_effect_only_for_the_accepted_click() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay()).await? })
        })?
        .join()
        .map_err(|_| "cursor recording thread panicked")?
}

async fn replay() -> TestResult {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(replay_peer(server));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&[
                1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
            ])?,
            admission_material: b"cursor-recording",
            client_build_id: "cursor-recording",
            supported_capabilities: &[6, 23],
            deadline: DEADLINE,
        },
    )
    .await?;
    let (link, mut commands, outbox) = play_channel();
    let (wire_commands, receiver) = unbounded_channel();
    let task = tokio::spawn(run_session(session, receiver, outbox));
    while link.actor_vitals().is_none() {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.actor_vitals().ok_or("admitted vitals")?.mana, 30);

    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    let arm = NormalizedInputEvent::Key {
        code: KeyCode::new(30)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Shift),
        repeat: false,
    };
    view.cursor_spell_input(std::slice::from_ref(&arm));
    view.click(TileCoord::new(102, 199))?;
    view.tick(&link).map_err(|end| format!("{end:?}"))?;
    forward_cast(&mut commands, &wire_commands)?;
    let visual = PresentationEventKind::MagicEffect {
        position: ActorPosition {
            x: 102,
            y: 199,
            floor: 7,
        },
        effect_id: 6,
        source: oteryn_session::PresentationSource::Own,
    };
    observe_cast(&link, SpellCastDisposition::Cast, &[visual]).await?;
    assert_eq!(link.actor_vitals().ok_or("cast vitals")?.mana, 22);

    view.cursor_spell_input(&[arm]);
    view.click(TileCoord::new(105, 201))?;
    view.tick(&link).map_err(|end| format!("{end:?}"))?;
    forward_cast(&mut commands, &wire_commands)?;
    observe_cast(&link, SpellCastDisposition::TargetIllegal, &[]).await?;
    assert_eq!(link.actor_vitals().ok_or("refused vitals")?.mana, 22);
    drop(wire_commands);
    drop(link);
    task.await?;
    peer.await??;
    Ok(())
}

fn forward_cast(
    commands: &mut UnboundedReceiver<PlayCommand>,
    wire: &UnboundedSender<PlayCommand>,
) -> TestResult {
    let command = commands.try_recv()?;
    let PlayCommand::Combat(CombatCommand::CastAt { .. }) = command else {
        return Err("native input did not queue a position cast".into());
    };
    // Detect accidental walks and attacks even when the wire peer lacks those capabilities.
    assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));
    wire.send(command)
        .map_err(|_| "session stopped before the cast")?;
    Ok(())
}

async fn observe_cast(
    link: &PlayLink,
    disposition: SpellCastDisposition,
    expected_effects: &[PresentationEventKind],
) -> TestResult {
    let mut effects = Vec::new();
    let mut reply = None;
    loop {
        match link.poll() {
            Some(PlayEvent::Pushed(pushed)) => effects.extend(pushed.visuals),
            Some(PlayEvent::Combat(report)) => {
                assert_eq!(reply.replace(report), None, "one result per click");
            }
            Some(event) => return Err(format!("unexpected play event {event:?}").into()),
            None => {
                if let Some(report) = reply
                    && effects.len() >= expected_effects.len()
                {
                    assert_eq!(report, CombatReport::Cast(disposition));
                    assert_eq!(effects, expected_effects);
                    return Ok(());
                }
                tokio::task::yield_now().await;
            }
        }
    }
}

async fn replay_peer(mut stream: DuplexStream) -> TestResult {
    read_frame(&mut stream).await?;
    for frame in STARTUP {
        write_frame(&mut stream, frame).await?;
    }
    assert_eq!(read_frame(&mut stream).await?, CAST);
    for frame in ACCEPTED_REPLIES {
        write_frame(&mut stream, frame).await?;
    }
    assert_eq!(read_frame(&mut stream).await?, REFUSED_CAST);
    write_frame(&mut stream, REFUSAL).await?;

    // Any extra walk, attack or cast would produce bytes before EOF.
    assert_eq!(stream.read(&mut [0]).await?, 0);
    Ok(())
}

const STARTUP: &[&[u8]] = &[
    &[
        8, 2, 34, 68, 10, 16, 1, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 16, 18, 16, 1,
        2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 16, 26, 16, 1, 2, 3, 4, 5, 6, 112, 8,
        128, 10, 11, 12, 13, 14, 15, 16, 32, 1, 48, 1, 56, 1, 64, 1, 72, 1, 80, 6, 80, 23,
    ],
    &[8, 11, 16, 1, 34, 9, 8, 1, 16, 1, 24, 159, 1, 32, 10],
    &[
        8, 12, 16, 1, 34, 164, 1, 8, 1, 26, 159, 1, 10, 110, 8, 1, 16, 1, 24, 2, 34, 102, 10, 32,
        17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
        17, 17, 17, 17, 17, 17, 17, 17, 17, 18, 8, 8, 200, 1, 16, 144, 3, 24, 14, 26, 16, 5, 5, 5,
        5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 34, 38, 8, 1, 18, 16, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
        5, 5, 5, 5, 5, 5, 24, 1, 34, 8, 8, 200, 1, 16, 144, 3, 24, 14, 40, 3, 48, 1, 56, 100, 10,
        8, 8, 2, 16, 1, 24, 1, 34, 0, 10, 16, 8, 3, 16, 1, 24, 1, 34, 8, 8, 100, 16, 100, 24, 30,
        32, 30, 10, 6, 8, 19, 24, 1, 34, 0, 10, 9, 8, 20, 24, 1, 34, 3, 8, 232, 7,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
];
// Each command ends with field 16, the GameSession id from STARTUP's ServerAccepted field 1.
const CAST: &[u8] = &[
    8, 7, 16, 1, 34, 39, 8, 1, 16, 3, 34, 14, 8, 1, 16, 3, 26, 8, 8, 204, 1, 16, 142, 3, 24, 14,
    130, 1, 16, 1, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 16,
];
const REFUSED_CAST: &[u8] = &[
    8, 7, 16, 1, 34, 39, 8, 2, 16, 3, 34, 14, 8, 1, 16, 3, 26, 8, 8, 210, 1, 16, 146, 3, 24, 14,
    130, 1, 16, 1, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 16,
];
const ACCEPTED_REPLIES: &[&[u8]] = &[
    &[8, 8, 16, 1, 24, 11, 34, 8, 8, 1, 16, 1, 42, 2, 8, 1],
    &[
        8, 9, 16, 1, 24, 12, 34, 30, 8, 19, 24, 1, 32, 1, 42, 22, 10, 20, 8, 1, 16, 1, 26, 14, 10,
        8, 8, 204, 1, 16, 142, 3, 24, 14, 16, 6, 24, 1,
    ],
    &[
        8, 9, 16, 1, 24, 13, 34, 18, 8, 3, 16, 1, 24, 2, 32, 1, 42, 8, 8, 100, 16, 100, 24, 22, 32,
        30,
    ],
];
const REFUSAL: &[u8] = &[8, 8, 16, 1, 24, 14, 34, 8, 8, 2, 16, 1, 42, 2, 8, 9];
