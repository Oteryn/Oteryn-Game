//! Replay the switch to a real Primal Instance, then project its wave cue on reentry.
use crate::capture_test_support::{self as replay, Capture, Command, Epoch, Error};
use oteryn_client::play::{PlayEvent, PlayView, play_channel};
use oteryn_protocol_oteryn::{boss_encounter as boss, native_map_cues, presentation};
use oteryn_session::{CommandStatus, PresentationEventKind, Session, SessionError};
use std::time::Duration;
use tokio::io::DuplexStream;

#[test]
fn q04_native_cue_renders_at_the_current_epoch_after_reentry() -> Result<(), Error> {
    let Some(capture) = Capture::load("Q04_NATIVE_CUE_CAPTURE_PATH")? else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(replay_entry(&capture))
        })?
        .join()
        .map_err(|_| "Q04 native cue replay panicked")???;
    eprintln!("Q04_NATIVE_CUE_REPLAY_COMPLETED");
    Ok(())
}

fn assert_basis(session: &Session<DuplexStream>) {
    assert!(session.is_selected(native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1));
    assert_eq!(
        session
            .gated_snapshot(presentation::STATE_DOMAIN_WORLD_PRESENTATION)
            .map(|snapshot| snapshot.snapshot_type),
        Some(native_map_cues::SNAPSHOT_TYPE_NATIVE_MAP_CUE_BASIS_V1)
    );
}

async fn replay_entry(capture: &Capture) -> Result<(), Error> {
    let command = Command::read(&capture.value["command"])?;
    assert_eq!(command.kind, boss::COMMAND_TYPE_BOSS_LEVER);
    let (initial, frames) = replay::split_initial(&capture.frames("frames")?)?;
    let Epoch {
        mut session,
        trigger,
        peer,
    } = replay::epoch(
        capture.value["admission"].clone(),
        capture.character,
        initial,
        Some(command.clone()),
        frames,
    )
    .await?;
    assert_basis(&session);
    let origin = *session.join_snapshot().game_session_id.as_bytes();
    let reply = session
        .gated_command(
            boss::CAPABILITY_BOSS_ENCOUNTER_V1,
            command.kind,
            &command.payload,
        )
        .await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    assert!(matches!(
        boss::decode_boss_activity_reply(&reply.payload)
            .map_err(|error| format!("captured boss reply: {error:?}"))?,
        boss::BossActivityReply::Accepted { .. }
    ));
    let expected = replay::hex(&capture.value["successor"]["game_session_id"])?;
    let successor = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(current) = session
                .activity_scope()
                .filter(|scope| scope.session.as_slice() == expected)
            {
                assert_eq!(current.source_session, origin);
                assert_ne!(current.session, origin);
                assert!(matches!(
                    current.scope,
                    oteryn_session::activity_scope::ActivityScope::Instance { .. }
                ));
                assert_basis(&session);
                return Ok::<_, Error>(current.clone());
            }
            match session.wait_for_events(Duration::from_secs(5)).await {
                Ok(_) | Err(SessionError::ScopeChanged | SessionError::ActivityScopeChanged) => {}
                Err(error) => return Err(error.into()),
            }
        }
    })
    .await??;
    trigger.send(()).await?;
    peer.await??;

    let (at, floor) = replay::position(&capture.value["destination"])?;
    let (initial, frames) = replay::split_initial(&capture.frames("reentry")?)?;
    let Epoch {
        mut session,
        trigger,
        peer,
    } = replay::epoch(
        capture.value["successor"].clone(),
        capture.character,
        initial,
        None,
        frames,
    )
    .await?;
    assert_basis(&session);
    let current = session.activity_scope().ok_or("reentered Instance scope")?;
    assert_eq!(
        (current.session, &current.scope),
        (successor.session, &successor.scope)
    );
    assert_eq!(
        current.connection_generation,
        successor.connection_generation
    );
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_live_map(&session.world_map_snapshot().ok_or("reentered native map")?)?;
    assert_eq!((view.own(), view.floor()), (at, floor));

    let (link, _commands, outbox) = play_channel();
    trigger.send(()).await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            outbox.push(session.wait_for_events(Duration::from_secs(5)).await?);
            let Some(PlayEvent::Pushed(mut pushed)) = link.poll() else {
                continue;
            };
            let visuals = std::mem::take(&mut pushed.visuals);
            let mut quiet = view.clone();
            quiet.apply_pushed(&pushed)?;
            pushed.visuals = visuals;
            view.apply_pushed(&pushed)?;
            if pushed.visuals.is_empty() {
                continue;
            }
            assert!(pushed.visuals.iter().any(|cue| matches!(cue,
                PresentationEventKind::MagicEffect { position, effect_id: 11, .. }
                    if position.floor == floor && view.scene().view().contains(
                        oteryn_renderer::TileCoord::new(position.x, position.y)
                    )
            )));
            assert_eq!((view.own(), view.floor()), (at, floor));
            assert!(view.scene().sprites().len() > quiet.scene().sprites().len());
            return Ok::<(), Error>(());
        }
    })
    .await??;
    trigger.send(()).await?;
    peer.await??;
    Ok(())
}
