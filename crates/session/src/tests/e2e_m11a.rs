//! Replay the captured admission, speech replies, and state publications through Session.
use super::*;
use std::path::Path;

const MAX_TRANSCRIPT_BYTES: u64 = 16 * 1024 * 1024;

#[test]
#[ignore = "requires a live M11a capture"]
fn e2e_m11a_replays_levitate_deltas_and_refuses_invalid_payload() -> Result<(), BoxError> {
    block_on(async {
        let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
            .ok_or("M11a replay requires its live capture directory")?;
        let directory = Path::new(&directory).join("m11a");
        let manifest_path = directory.join("manifest");
        let age = std::fs::metadata(&manifest_path)?.modified()?.elapsed()?;
        if age > Duration::from_secs(30 * 60) {
            return Err("M11a capture is older than the replay window".into());
        }
        let manifest = std::fs::read_to_string(manifest_path)?;
        let (character, session_id, markers) = parse_manifest(
            &manifest,
            &std::env::var("OTERYN_M11A_CAPTURE_RUN")?,
            &std::env::var("OTERYN_M11A_CAPTURE_HEAD")?,
        )?;
        let (client, mut peer) = tokio::io::duplex(MAX_TRANSCRIPT_BYTES as usize);
        feed(&mut peer, &directory, "admission").await?;
        let mut session = Session::admit(
            client,
            Admission {
                character_id: CharacterId::decode(&character)?,
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                ..admission()?
            },
        )
        .await?;
        assert_eq!(
            session.join_snapshot().game_session_id.as_bytes(),
            &session_id
        );
        assert!(
            session.take_events().is_empty(),
            "admission queued gameplay updates"
        );

        let mut previous_displacement = None;
        for ((name, floor_delta), marker) in [("up", -1), ("down", 1)].into_iter().zip(markers) {
            feed(&mut peer, &directory, name).await?;
            let before = session.world_spatial().actor_position;
            let before_vitals = *session.actor_vitals().ok_or("missing admission vitals")?;
            let reply = session
                .chat(&ChatIntent::Say {
                    mode: ChatSpeechMode::Say,
                    text: format!("exani hur {name}"),
                })
                .await?;
            assert_eq!(reply.status, CommandStatus::Accepted);
            assert_eq!(reply.disposition, chat::ChatDisposition::Ok);
            assert_eq!(reply.command_id, marker.0);
            session.service_liveness(Duration::from_millis(25)).await?;
            assert_eq!(session.last_server_sequence(), marker.1);
            let events = session.take_events();
            let spatial: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    SessionEvent::WorldSpatial(delta) => {
                        Some((delta.server_sequence, delta.value.actor_position))
                    }
                    SessionEvent::WorldSpatialEntities(delta) => {
                        Some((delta.server_sequence, delta.value.actor_position))
                    }
                    _ => None,
                })
                .filter(|(_, position)| *position != before)
                .collect();
            let vitals: Vec<_> = events
                .iter()
                .filter_map(SessionEvent::actor_vitals)
                .map(|delta| (delta.server_sequence, delta.value))
                .collect();
            let after = session.world_spatial().actor_position;
            let after_vitals = *session.actor_vitals().ok_or("missing settled vitals")?;
            let displacement = validate_publications(
                before,
                before_vitals,
                after,
                after_vitals,
                reply.result_server_sequence,
                &spatial,
                &vitals,
                floor_delta,
            )?;
            if let Some(previous) = previous_displacement {
                assert_eq!(displacement, previous, "changed heading between casts");
            }
            previous_displacement = Some(displacement);
            assert!(!events.iter().any(|event| matches!(
                event,
                SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
            )));
        }
        feed(&mut peer, &directory, "logout").await?;
        assert_eq!(
            session.logout().await?.result,
            Some(logout::LogoutResult::Accepted)
        );
        assert!(
            session.take_events().is_empty(),
            "unexpected publications before logout"
        );
        peer.shutdown().await?;
        let mut trailing = [0];
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut session.stream, &mut trailing).await?,
            0
        );
        Ok(())
    })?
}

#[allow(clippy::too_many_arguments)]
fn validate_publications(
    before: ActorPosition,
    before_vitals: ActorVitals,
    after: ActorPosition,
    after_vitals: ActorVitals,
    reply_sequence: u64,
    spatial: &[(u64, ActorPosition)],
    vitals: &[(u64, ActorVitals)],
    floor_delta: i16,
) -> Result<(i64, i64), BoxError> {
    if !matches!(spatial, [(sequence, position)] if *sequence > reply_sequence && *position == after)
        || !matches!(vitals, [(sequence, value)] if *sequence > reply_sequence && *value == after_vitals)
    {
        return Err("expected one exact position and vitals publication after the reply".into());
    }
    let dx = i64::from(after.x) - i64::from(before.x);
    let dy = i64::from(after.y) - i64::from(before.y);
    if before.floor.checked_add(floor_delta) != Some(after.floor)
        || dx.abs() + dy.abs() != 1
        || before_vitals.mana.checked_sub(50) != Some(after_vitals.mana)
        || after_vitals
            != (ActorVitals {
                mana: after_vitals.mana,
                ..before_vitals
            })
    {
        return Err("Levitate position or vitals violate the Global spell contract".into());
    }
    Ok((dx, dy))
}

type Markers = [(u64, u64); 2];

fn parse_manifest(
    text: &str,
    run: &str,
    head: &str,
) -> Result<([u8; 16], [u8; 16], Markers), BoxError> {
    let mut lines = text.lines();
    if run.is_empty() || head.len() != 40 || lines.next() != Some(run) || lines.next() != Some(head)
    {
        return Err("M11a capture belongs to a different invocation or head".into());
    }
    let mut identity = || -> Result<[u8; 16], BoxError> {
        let hex = lines
            .next()
            .ok_or("missing capture identity")?
            .replace('-', "");
        if hex.len() != 32 || !hex.is_ascii() {
            return Err("invalid capture identity".into());
        }
        let mut id = [0; 16];
        for (index, value) in id.iter_mut().enumerate() {
            *value = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)?;
        }
        Ok(id)
    };
    let character = identity()?;
    let session = identity()?;
    let mut markers: Markers = [(0, 0); 2];
    for marker in &mut markers {
        let (command, sequence) = lines
            .next()
            .and_then(|line| line.split_once(' '))
            .ok_or("missing replay marker")?;
        *marker = (command.parse()?, sequence.parse()?);
    }
    if lines.next().is_some()
        || markers[0].0 == 0
        || markers[0].0.checked_add(1) != Some(markers[1].0)
        || markers[0].1 >= markers[1].1
    {
        return Err("invalid replay markers".into());
    }
    Ok((character, session, markers))
}

async fn feed(peer: &mut DuplexStream, directory: &Path, name: &str) -> Result<(), BoxError> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(directory.join(format!("{name}.wire")))?
        .take(MAX_TRANSCRIPT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_TRANSCRIPT_BYTES {
        return Err("missing or oversized M11a wire segment".into());
    }
    tokio::time::timeout(DEADLINE, peer.write_all(&bytes)).await??;
    Ok(())
}

#[test]
fn m11a_rejects_other_runs_and_wrong_head() {
    let head = "a".repeat(40);
    let id = "01a2292d-ae3b-7cf9-a36d-52eaa7215f56";
    let manifest = format!("current\n{head}\n{id}\n{id}\n4 7\n5 9\n");
    assert!(parse_manifest(&manifest, "current", &head).is_ok());
    assert!(parse_manifest(&manifest, "previous", &head).is_err());
    assert!(parse_manifest(&manifest, "current", &"b".repeat(40)).is_err());
}

#[test]
fn m11a_rejects_pre_reply_duplicate_and_wrong_cost_publications() {
    let before = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let after = ActorPosition {
        x: 101,
        floor: 6,
        ..before
    };
    let initial = vitals(150, 100);
    let paid = ActorVitals {
        mana: 50,
        ..initial
    };
    let validate = |position, result, spatial: &[_], vitals: &[_]| {
        validate_publications(before, initial, position, result, 5, spatial, vitals, -1)
    };
    assert!(validate(after, paid, &[(6, after)], &[(7, paid)]).is_ok());
    assert!(validate(after, paid, &[(4, after)], &[(7, paid)]).is_err());
    assert!(validate(after, paid, &[(6, after), (8, after)], &[(7, paid)]).is_err());
    assert!(validate(after, initial, &[(6, after)], &[(7, initial)]).is_err());
    let injured = ActorVitals {
        health: paid.health - 1,
        ..paid
    };
    assert!(validate(after, injured, &[(6, after)], &[(7, injured)]).is_err());
    let below = ActorPosition { floor: 8, ..after };
    assert!(validate(below, paid, &[(6, below)], &[(7, paid)]).is_err());
}
