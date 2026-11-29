//! Replays the recorded C16b reply at the session boundary of the shipped play loop.
use super::*;
use oteryn_session::condition_status::ConditionStatus;

#[test]
#[ignore = "requires the live C16b capture from node boot"]
fn replay_paralyze_condition_payload() -> Result<(), Error> {
    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C16b live capture required")?;
    let path = std::path::Path::new(&path);
    let capture = std::fs::read(path.join("c16b-condition.bin"))?;
    let digest = std::env::var("OTERYN_C16B_CAPTURE_SHA256")?;
    let id = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture id missing")?;
    let reply = captured_reply(&capture, &digest, id)?;
    let decoded = ConditionStatus::decode(&reply.payload).ok_or("invalid captured condition")?;
    let [condition] = decoded.conditions.as_slice() else {
        return Err("expected exactly one captured condition".into());
    };
    assert_eq!((condition.icon, condition.sub_id), (14, 0));
    assert!((1..=6_000).contains(&condition.remaining_ms));
    let expected = format!("≪ Paralysed: {}s", (condition.remaining_ms + 999) / 1000);
    exercise_native_path(reply, decoded, expected)?;
    println!("C16B_NATIVE_REPLAY sha256={digest}");
    Ok(())
}

fn exercise_native_path(
    reply: GatedCommandResult,
    decoded: ConditionStatus,
    expected: String,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let calls = Arc::new(Mutex::new(0));
                let release = Arc::new(Notify::new());
                let peer = Peer {
                    selected: true,
                    capability: 276,
                    kind: 492,
                    replies: VecDeque::new(),
                    capture: Some(reply),
                    calls: Arc::clone(&calls),
                    release: Arc::clone(&release),
                    served: Arc::default(),
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(|| link.condition_status_panel().selected).await?;
                let mut view =
                    crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 0, &[])
                        .map_err(|error| format!("view setup: {error:?}"))?;
                view.tick(&link)
                    .map_err(|error| format!("pre-query tick: {error:?}"))?;
                assert!(view.special_condition_rows(false).is_empty());
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                let event = NormalizedInputEvent::Key {
                    code: KeyCode::new(6)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control)
                        .with(Modifier::Alt)
                        .with(Modifier::Shift),
                    repeat: false,
                };
                assert!(link.window_toggle("0276-condition-status-open", &[event]));
                assert!(link.condition_status_panel().pending);
                release.notify_one();
                ready(|| !link.condition_status_panel().pending).await?;
                let panel = link.condition_status_panel();
                assert!(panel.open && panel.error.is_none());
                assert_eq!(panel.snapshot, Some(decoded));
                view.tick(&link)
                    .map_err(|error| format!("post-query tick: {error:?}"))?;
                assert_eq!(
                    view.special_condition_rows(false),
                    [("Paralysed".into(), "≪".into(), expected)]
                );
                assert_eq!(*calls.lock().unwrap_or_else(PoisonError::into_inner), 1);
                link.request_logout();
                task.await?;
                assert_eq!(link.condition_status_panel(), Default::default());
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "C16b native replay thread panicked")?
}

fn captured_reply(capture: &[u8], digest: &str, id: &str) -> Result<GatedCommandResult, Error> {
    if capture_sha256(capture) != digest {
        return Err("capture digest differs from the live server log".into());
    }
    let boundary = capture
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("capture header missing")?;
    let header = &capture[..boundary];
    let payload = &capture[boundary + 1..];
    let fields = std::str::from_utf8(header)?
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    let [capture_id, session, command, sequence] = fields.as_slice() else {
        return Err("capture identity incomplete".into());
    };
    if *capture_id != id
        || session.len() != 36
        || command.parse::<std::num::NonZeroU64>().is_err()
        || sequence.parse::<std::num::NonZeroU64>().is_err()
    {
        return Err("capture identity differs from this journey".into());
    }
    Ok(GatedCommandResult {
        command_id: command.parse()?,
        server_sequence: sequence.parse()?,
        status: CommandStatus::Accepted,
        payload: payload.to_vec(),
    })
}

fn capture_sha256(capture: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn paralyze_capture_rejects_stale_run_and_changed_reply() {
    let capture = b"c16b.fresh 01234567-89ab-cdef-0123-456789abcdef 2 5\nreply";
    let digest = capture_sha256(capture);
    assert!(captured_reply(capture, &digest, "c16b.fresh").is_ok());
    assert!(captured_reply(capture, &digest, "c16b.stale").is_err());
    assert!(captured_reply(&capture[..capture.len() - 1], &digest, "c16b.fresh").is_err());
}

#[test]
fn paralyze_native_display_dispatches_and_projects() -> Result<(), Error> {
    let status = ConditionStatus {
        conditions: vec![oteryn_session::condition_status::ActiveCondition {
            icon: 14,
            sub_id: 0,
            remaining_ms: 5_400,
        }],
    };
    let reply = GatedCommandResult {
        command_id: 17,
        status: CommandStatus::Accepted,
        server_sequence: 35,
        payload: status.encode().ok_or("condition test encode failed")?,
    };
    exercise_native_path(reply, status, "≪ Paralysed: 6s".into())
}
