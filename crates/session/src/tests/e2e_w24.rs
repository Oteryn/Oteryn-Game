//! W24 replays captured admission and ambient envelopes, preserving wire metadata.
use super::*;
use crate::tests::{BoxError, join_peer_with};
use oteryn_protocol_oteryn::encode_state_delta;
use oteryn_protocol_oteryn::presentation::{
    PresentationEvent, PresentationEventKind, STATE_DOMAIN_AMBIENT_SOUND,
    decode_presentation_batch, encode_presentation_batch,
};

struct Capture {
    outside: Vec<u8>,
    city: Vec<u8>,
    expected: String,
}

fn fixture() -> Result<Capture, BoxError> {
    let batch = |cue_id| {
        encode_presentation_batch(&[PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::AmbientSound { cue_id },
        }])
        .map_err(|error| BoxError::from(format!("{error:?}")))
    };
    Ok(Capture {
        outside: batch(0)?,
        city: batch(25)?,
        expected: "outside=0\ncity=25\n".into(),
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, BoxError> {
    expected
        .lines()
        .find_map(|line| {
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
        })
        .ok_or_else(|| format!("w24 expected lacks {key}").into())
}

fn cue_of(event: SessionEvent) -> Result<u32, BoxError> {
    let SessionEvent::Presentation(delta) = event else {
        return Err("ambient delta did not apply as a Presentation event".into());
    };
    match delta.value.as_slice() {
        [
            PresentationEvent {
                kind: PresentationEventKind::AmbientSound { cue_id },
                ..
            },
        ] => Ok(*cue_id),
        other => Err(format!("unexpected ambient batch {other:?}").into()),
    }
}

type Cue = (u32, u64);
type ReplayStream = tokio::io::Join<std::io::Cursor<Vec<u8>>, tokio::io::Sink>;

fn cue_record(line: &str) -> Result<Cue, BoxError> {
    let (cue, sequence) = line.split_once(' ').ok_or("invalid W24 cue record")?;
    Ok((cue.parse()?, sequence.parse()?))
}

fn observed_cue(event: SessionEvent) -> Result<Option<Cue>, BoxError> {
    match &event {
        SessionEvent::Presentation(delta)
            if delta
                .value
                .iter()
                .any(|event| matches!(event.kind, PresentationEventKind::AmbientSound { .. })) =>
        {
            let sequence = delta.server_sequence;
            Ok(Some((cue_of(event)?, sequence)))
        }
        _ => Ok(None),
    }
}

fn reject_spatial_movement(event: &SessionEvent, position: ActorPosition) -> Result<(), BoxError> {
    let observed = match event {
        SessionEvent::WorldSpatial(delta) => delta.value.actor_position,
        SessionEvent::WorldSpatialEntities(delta) => delta.value.actor_position,
        _ => return Ok(()),
    };
    if observed != position {
        return Err("W24 unexpected spatial movement".into());
    }
    Ok(())
}

fn check_step_event(
    event: &SessionEvent,
    from: ActorPosition,
    landing: &AppliedDelta<WorldSpatialObservation>,
) -> Result<(), BoxError> {
    let sequence = match event {
        SessionEvent::WorldSpatial(delta) => delta.server_sequence,
        SessionEvent::WorldSpatialEntities(delta) => delta.server_sequence,
        _ => return Ok(()),
    };
    let expected = if sequence < landing.server_sequence {
        from
    } else {
        landing.value.actor_position
    };
    reject_spatial_movement(event, expected)
}

fn drain_cues(session: &mut Session<ReplayStream>) -> Result<Vec<Cue>, BoxError> {
    let position = session.world_spatial().actor_position;
    session
        .take_events()
        .into_iter()
        .try_fold(Vec::new(), |mut cues, event| {
            reject_spatial_movement(&event, position)?;
            cues.extend(observed_cue(event)?);
            Ok(cues)
        })
}

async fn read_cue(session: &mut Session<ReplayStream>, expected: Cue) -> Result<(), BoxError> {
    let position = session.world_spatial().actor_position;
    let mut cues = drain_cues(session)?;
    while session.last_server_sequence() < expected.1 {
        let (kind, sequence, payload) = session.read_sequenced_push("W24 ambient").await?;
        assert_eq!(kind, MessageType::StateDelta);
        let event = session.apply_state_delta(sequence, &payload)?;
        reject_spatial_movement(&event, position)?;
        cues.extend(observed_cue(event)?);
    }
    require_cue(&cues, expected)
}

async fn read_period(
    session: &mut Session<ReplayStream>,
    expected: Cue,
    minute: u16,
) -> Result<(), BoxError> {
    let position = session.world_spatial().actor_position;
    let mut clock_seen = false;
    let mut cues = Vec::new();
    let mut events = session.take_events().into_iter();
    loop {
        let event = if let Some(event) = events.next() {
            event
        } else {
            let (kind, sequence, payload) = session.read_sequenced_push("W24 period").await?;
            assert_eq!(kind, MessageType::StateDelta);
            session.apply_state_delta(sequence, &payload)?
        };
        reject_spatial_movement(&event, position)?;
        if let SessionEvent::WorldClock(delta) = &event {
            clock_seen |= delta.value.tibian_minute == minute;
        }
        cues.extend(observed_cue(event)?);
        if !cues.is_empty() {
            require_cue(&cues, expected)?;
            if clock_seen {
                for pending in events {
                    reject_spatial_movement(&pending, position)?;
                    require_no_cues(observed_cue(pending)?.as_slice(), "period tail")?;
                }
                return Ok(());
            }
        }
    }
}

fn require_cue(cues: &[Cue], expected: Cue) -> Result<(), BoxError> {
    if cues == [expected] {
        Ok(())
    } else {
        Err(format!("expected W24 cue {expected:?}, observed {cues:?}").into())
    }
}

fn require_after_crossing(expected: Cue, spatial_sequence: u64) -> Result<(), BoxError> {
    if expected.1 > spatial_sequence {
        Ok(())
    } else {
        Err("W24 cue preceded the boundary spatial delta".into())
    }
}

fn require_no_cues(cues: &[Cue], phase: &str) -> Result<(), BoxError> {
    if cues.is_empty() {
        Ok(())
    } else {
        Err(format!("unexpected W24 cues during {phase}: {cues:?}").into())
    }
}

fn require_ordinary_step(
    from: ActorPosition,
    to: ActorPosition,
    direction: StepDirection,
) -> Result<(), BoxError> {
    let (dx, dy) = direction.delta();
    if from.x.checked_add(dx) == Some(to.x)
        && from.y.checked_add(dy) == Some(to.y)
        && from.floor == to.floor
    {
        Ok(())
    } else {
        Err("W24 step landed beyond the adjacent tile".into())
    }
}

#[test]
fn w24_rejects_false_boundary_evidence() -> Result<(), BoxError> {
    let from = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    let adjacent = ActorPosition { x: 11, ..from };
    let teleported = ActorPosition { x: 50, ..from };
    let pushed_position = |actor_position| {
        SessionEvent::WorldSpatial(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position,
            },
        })
    };
    let SessionEvent::WorldSpatial(mut landing) = pushed_position(adjacent) else {
        unreachable!()
    };
    landing.server_sequence = 3;
    check_step_event(&pushed_position(from), from, &landing)?;
    assert!(check_step_event(&pushed_position(adjacent), from, &landing).is_err());
    check_step_event(&SessionEvent::WorldSpatial(landing.clone()), from, &landing)?;
    // Returning to the saved tile cannot erase the earlier unsolicited movement.
    let events = [pushed_position(adjacent), pushed_position(from)];
    assert!(
        events
            .iter()
            .try_for_each(|event| reject_spatial_movement(event, from))
            .is_err()
    );
    require_ordinary_step(from, adjacent, StepDirection::East)?;
    assert!(require_ordinary_step(from, teleported, StepDirection::East).is_err());

    require_after_crossing((25, 12), 11)?;
    assert!(require_after_crossing((25, 9), 11).is_err());
    assert!(require_after_crossing((25, 11), 11).is_err());

    require_cue(&[(0, 12)], (0, 12))?;
    assert!(require_cue(&[], (0, 12)).is_err());
    assert!(require_cue(&[(25, 12)], (0, 12)).is_err());

    require_cue(&[(28, 2)], (28, 2))?;
    assert!(require_cue(&[], (28, 2)).is_err());
    assert!(require_cue(&[(25, 2)], (28, 2)).is_err());

    require_no_cues(&[], "logout")?;
    assert!(require_no_cues(&[(0, 13)], "logout").is_err());
    Ok(())
}

#[derive(Clone, Copy)]
enum Action {
    Boundary { silent: bool },
    Approach,
    Blocked,
    Period,
}

fn direction(letter: char) -> Result<StepDirection, BoxError> {
    match letter {
        'N' => Ok(StepDirection::North),
        'E' => Ok(StepDirection::East),
        'S' => Ok(StepDirection::South),
        'W' => Ok(StepDirection::West),
        _ => Err("invalid W24 replay direction".into()),
    }
}

async fn replay_walk(
    session: &mut Session<ReplayStream>,
    path: &str,
    crossing: bool,
) -> Result<u64, BoxError> {
    let mut directions = path.chars().peekable();
    let mut sequence = None;
    while let Some(letter) = directions.next() {
        let direction = direction(letter)?;
        let from = session.world_spatial().actor_position;
        let reply = session.step(direction).await?;
        assert_eq!(reply.disposition, StepDisposition::Moved);
        let delta = reply
            .world_spatial_delta
            .ok_or("missing replay spatial delta")?;
        assert!(delta.server_sequence > reply.result_server_sequence);
        require_ordinary_step(from, delta.value.actor_position, direction)?;
        let mut cues = Vec::new();
        for event in session.take_events() {
            check_step_event(&event, from, &delta)?;
            cues.extend(observed_cue(event)?);
        }
        let phase = if crossing && directions.peek().is_none() {
            "boundary STEP before landing"
        } else {
            "walking approach"
        };
        require_no_cues(&cues, phase)?;
        sequence = Some(delta.server_sequence);
    }
    sequence.ok_or_else(|| "missing W24 replay STEP".into())
}

async fn replay_connection(
    root: &std::path::Path,
    name: &str,
    initial_silent: bool,
    actions: &[Action],
) -> Result<(String, ActorPosition, ActorPosition), BoxError> {
    let metadata = std::fs::read_to_string(root.join(format!("{name}.txt")))?;
    let mut lines = metadata.lines().peekable();
    let id = lines.next().ok_or("missing replay session ID")?;
    let initial = cue_record(lines.next().ok_or("missing admission cue")?)?;
    assert_eq!(initial.0 == 0, initial_silent);
    let bytes = std::fs::read(root.join(format!("{name}.bin")))?;
    let stream = tokio::io::join(std::io::Cursor::new(bytes), tokio::io::sink());
    let mut session =
        Session::admit(stream, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?).await?;
    assert_eq!(format!("{:?}", session.join_snapshot().game_session_id), id);
    let before = session.world_spatial().actor_position;
    read_cue(&mut session, initial).await?;
    let mut exit_from = None;
    let mut previous_cue = initial;
    for action in actions {
        match *action {
            Action::Period => {
                let (cue, minute) = lines
                    .next()
                    .and_then(|line| line.strip_prefix("T "))
                    .and_then(|record| record.rsplit_once(' '))
                    .ok_or("missing in-place period replacement")?;
                let expected = cue_record(cue)?;
                assert_ne!(expected.0, 0);
                assert_ne!(expected.0, previous_cue.0);
                assert!(expected.1 > previous_cue.1);
                read_period(&mut session, expected, minute.parse()?).await?;
                previous_cue = expected;
            }
            Action::Approach => {
                if let Some(path) = lines.peek().and_then(|line| line.strip_prefix("W ")) {
                    replay_walk(&mut session, path, false).await?;
                    lines.next();
                }
            }
            Action::Blocked => {
                let letter = lines
                    .next()
                    .and_then(|line| line.strip_prefix("B "))
                    .and_then(|letter| letter.chars().next())
                    .ok_or("missing blocked STEP")?;
                let before = session.world_spatial().actor_position;
                let reply = session.step(direction(letter)?).await?;
                assert_eq!(reply.disposition, StepDisposition::Blocked);
                assert!(reply.world_spatial_delta.is_none());
                assert_eq!(session.world_spatial().actor_position, before);
                require_no_cues(&drain_cues(&mut session)?, "blocked STEP")?;
            }
            Action::Boundary { silent } => {
                let (path, cue) = lines
                    .next()
                    .and_then(|line| line.split_once(' '))
                    .ok_or("missing boundary route and cue")?;
                let expected = cue_record(cue)?;
                assert_eq!(expected.0 == 0, silent);
                let sequence = replay_walk(&mut session, path, true).await?;
                require_after_crossing(expected, sequence)?;
                read_cue(&mut session, expected).await?;
                previous_cue = expected;
                let at = session.world_spatial().actor_position;
                if silent {
                    let direction = direction(path.chars().last().ok_or("missing exit STEP")?)?;
                    let (dx, dy) = direction.delta();
                    exit_from = Some(ActorPosition {
                        x: at.x - dx,
                        y: at.y - dy,
                        floor: at.floor,
                    });
                } else if let Some(inside) = exit_from.take() {
                    assert_eq!(at, inside, "reentry must use the recorded exit boundary");
                }
            }
        }
    }
    assert!(lines.next().is_none(), "unexpected replay action");
    let after = session.world_spatial().actor_position;
    let logout = session.logout().await?;
    assert_eq!(logout.result, Some(logout::LogoutResult::Accepted));
    assert_eq!(session.world_spatial().actor_position, after);
    require_no_cues(&drain_cues(&mut session)?, "logout")?;
    session.drain_through_logout(logout).await?;
    Ok((id.to_owned(), before, after))
}

async fn replay_live(path: &std::path::Path) -> Result<(), BoxError> {
    let mode = std::env::var("E2E_ALL_W24_MODE").unwrap_or_else(|_| "client".to_owned());
    if !matches!(mode.as_str(), "full" | "client") {
        return Err("unknown W24 replay mode".into());
    }
    let root = path.join(mode);
    let path = root.as_path();
    let entry = Action::Boundary { silent: false };
    let exit = Action::Boundary { silent: true };
    let actions = &[
        entry,
        Action::Approach,
        Action::Blocked,
        exit,
        entry,
        Action::Period,
        Action::Period,
    ];
    let (exit_id, _, exit_position) = replay_connection(path, "w24-exit", false, &[exit]).await?;
    let (entry_id, outside, inside) = replay_connection(path, "w24-entry", true, actions).await?;
    assert_ne!(exit_id, entry_id);
    assert_eq!(exit_position, outside);
    let (relog_id, relog_position, _) = replay_connection(path, "w24-relog", false, &[]).await?;
    assert_ne!(relog_id, entry_id);
    assert_ne!(outside, inside);
    assert_eq!(relog_position, inside);
    Ok(())
}

fn assert_invalid_ambient_unchanged<S: SessionStream>(
    session: &mut Session<S>,
) -> Result<(), BoxError> {
    let domain = STATE_DOMAIN_AMBIENT_SOUND;
    let revision = session
        .gated_revisions
        .iter()
        .find(|(id, _)| *id == domain)
        .map(|(_, revision)| *revision)
        .ok_or("missing ambient revision")?;
    let batch = fixture()?.city;
    for (base, new, payload) in [
        (revision - 1, revision, batch.as_slice()),
        (revision, revision + 1, &[0xff]),
    ] {
        let sequence = session.last_server_sequence() + 1;
        let frame = encode_state_delta(
            session.connection_generation,
            sequence,
            domain,
            base,
            new,
            1,
            payload,
        )?;
        assert!(
            session
                .apply_state_delta(sequence, decode_wire_envelope(&frame)?.payload())
                .is_err()
        );
        assert_eq!(
            session.gated_revisions.iter().find(|(id, _)| *id == domain),
            Some(&(domain, revision))
        );
        assert!(session.take_events().is_empty());
    }
    Ok(())
}

#[test]
fn w24_logout_rejects_an_open_peer_and_trailing_data() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let (send, receive) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            join_peer_with(&mut server, &[6], &[6], &[], entity_snapshot(vec![]), &[]).await?;
            receive.await?;
            server.write_all(&[1]).await?;
            Ok::<_, BoxError>(())
        });
        let mut session = Session::admit(client, admission_with(&[6])?).await?;
        session.deadline = Duration::from_millis(20);
        assert!(matches!(
            session.wait_for_logout_eof().await,
            Err(SessionError::Timeout("logout EOF"))
        ));
        send.send(()).map_err(|_| "test peer closed early")?;
        peer.await??;
        assert!(session.wait_for_logout_eof().await.is_err());
        session.wait_for_logout_eof().await?;
        Ok(())
    })?
}

#[test]
#[ignore = "requires fresh live capture"]
fn e2e_w24_ambient_zone_sound_replay() -> Result<(), BoxError> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .filter(|path| !path.is_empty())
        .ok_or("W24 Session replay requires a fresh live capture directory")?;
    block_on(replay_live(std::path::Path::new(&path)))?
}

#[test]
fn w24_ambient_sound_codec_regression() -> Result<(), BoxError> {
    block_on(async {
        let capture = fixture()?;
        let expected = capture.expected.as_str();
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                &[6, 288],
                &[6, 288],
                &[],
                entity_snapshot(vec![]),
                &[(STATE_DOMAIN_AMBIENT_SOUND, 0, 1, Vec::new())],
            )
            .await?;
            let mut rest = Vec::new();
            let _ = server.read_to_end(&mut rest).await;
            Ok::<_, BoxError>(())
        });
        let mut session = Session::admit(client, admission_with(&[6, 288])?).await?;
        let apply = |session: &mut Session<_>, sequence, base, new, payload: &[u8]| {
            let frame = encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_AMBIENT_SOUND,
                base,
                new,
                1,
                payload,
            )?;
            session
                .apply_state_delta(sequence, decode_wire_envelope(&frame)?.payload())
                .map_err(BoxError::from)
        };
        let outside = cue_of(apply(&mut session, 41, 0, 1, &capture.outside)?)?;
        assert_eq!(outside.to_string(), value(expected, "outside")?);
        let city = cue_of(apply(&mut session, 42, 1, 2, &capture.city)?)?;
        assert_eq!(city.to_string(), value(expected, "city")?);
        assert_ne!(city, outside);
        assert_eq!(
            decode_presentation_batch(&capture.city)
                .map_err(|e| format!("{e:?}"))?
                .len(),
            1
        );
        assert_invalid_ambient_unchanged(&mut session)?;
        drop(session);
        peer.await??;
        Ok(())
    })?
}
