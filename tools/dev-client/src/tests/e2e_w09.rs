use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, FrameLength, MessageType, presentation, tutorial_notices,
    world_object,
};
use std::error::Error;

fn frames(mut bytes: &[u8]) -> Result<Vec<wire::WireEnvelopeView<'_>>, Box<dyn Error>> {
    let mut frames = Vec::new();
    while !bytes.is_empty() {
        let size =
            FrameLength::from_prefix(bytes.get(..4).ok_or("truncated prefix")?)?.get() as usize;
        let (frame, rest) = bytes.split_at_checked(4 + size).ok_or("truncated frame")?;
        frames.push(wire::decode_framed_envelope(frame)?);
        bytes = rest;
    }
    Ok(frames)
}

#[test]
fn e2e_w09_replays_aid_clearance() -> Result<(), Box<dyn Error>> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?,
    );
    // Keep one replay instant so a zero timer proves clearance, not elapsed local time.
    let now = std::time::Instant::now();
    let mut bar = oteryn_client_runtime::spell::ActionBar::default();
    for file in ["w09-conjure-server.bin", "w09-stance-server.bin"] {
        let bytes = std::fs::read(root.join(file)).map_err(|error| format!("{file}: {error}"))?;
        let mut updates = 0;
        for frame in frames(&bytes)? {
            if frame.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = wire::decode_state_delta(frame.payload())?;
            if delta.domain_id != presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                continue;
            }
            assert_eq!(
                delta.delta_type,
                presentation::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1
            );
            let value = presentation::decode_actor_cooldowns(delta.payload)
                .map_err(|error| format!("{error:?}"))?;
            bar.apply_cooldowns(&oteryn_client_runtime::spell::ActorCooldownUpdate {
                value,
                received_at: now,
                snapshot: false,
            });
            updates += 1;
        }
        assert_eq!(updates, 1);
    }
    let receipt = std::fs::read_to_string(root.join("w09-aid-receipt.txt"))?;
    let times = receipt
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    let [
        commit_us,
        support_deadline_us,
        publication_us,
        traced_generation,
        traced_command,
        traced_sequence,
    ] = times.as_slice()
    else {
        return Err("malformed Aid receipt times".into());
    };
    let support_changed = support_deadline_us != commit_us;
    assert!(publication_us >= commit_us);
    let inbound = std::fs::read(root.join("w09-aid-server.bin"))?;
    let outbound = std::fs::read(root.join("w09-aid-client.bin"))?;
    let session = std::fs::read(root.join("w09-aid-session.bin"))?;
    wire::GameSessionId::decode(&session)?;
    let mut outgoing = frames(&outbound)?
        .into_iter()
        .filter(|frame| frame.message_type() == MessageType::ClientCommand);
    let request = outgoing.next().ok_or("missing captured USE")?;
    assert!(
        outgoing.next().is_none(),
        "capture must contain one command"
    );
    let generation = request.connection_generation();
    assert_eq!(generation, *traced_generation);
    // V1 can omit the redundant session field. Capture metadata binds the transport.
    if let Some(wire_session) = request.client_command_session_id()? {
        assert_eq!(wire_session, session.as_slice());
    }
    let command = request.client_command(generation)?;
    assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
    assert_eq!(command.command_id, *traced_command);

    let mut result_sequence = None;
    let mut clear = false;
    let mut notice = false;
    for frame in frames(&inbound)? {
        assert_eq!(frame.connection_generation(), generation);
        match frame.message_type() {
            MessageType::CommandResult => {
                let result = wire::decode_command_result(frame.payload())?;
                assert!(result_sequence.replace(frame.server_sequence()).is_none());
                assert_eq!(result.command_id, command.command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                let (body, _) = wire::refusal_detail::split_refusal_detail(result.payload)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(
                    world_object::decode_use_result(body).map_err(|error| format!("{error:?}"))?,
                    world_object::UseDisposition::Committed
                );
            }
            MessageType::StateDelta => {
                let delta = wire::decode_state_delta(frame.payload())?;
                if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                    assert_eq!(frame.server_sequence(), *traced_sequence);
                    assert_eq!(
                        delta.delta_type,
                        presentation::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1
                    );
                    let update = presentation::decode_actor_cooldowns(delta.payload)
                        .map_err(|error| format!("{error:?}"))?;
                    assert_eq!(update.server_now_ms, 0);
                    assert_eq!(update.entries.len(), 3 + usize::from(support_changed));
                    assert!(update.entries.iter().all(|entry| entry.expires_at_ms == 0));
                    assert_eq!(
                        update
                            .entries
                            .iter()
                            .any(|entry| entry.kind == presentation::ActorCooldownKind::Group
                                && entry.id == 3),
                        support_changed
                    );
                    let keys = [(false, 36), (false, 144), (true, 3), (true, 9)];
                    for (group, id) in keys {
                        assert!(bar.cooldown_at(group, id, now).0 > 0);
                    }
                    bar.apply_cooldowns(&oteryn_client_runtime::spell::ActorCooldownUpdate {
                        value: update,
                        received_at: now,
                        snapshot: false,
                    });
                    for (group, id) in keys {
                        if (group, id) != (true, 3) || support_changed {
                            assert_eq!(bar.cooldown_at(group, id, now), (0, 0));
                        }
                    }
                    assert!(!clear);
                    clear = true;
                } else if delta.domain_id == tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES
                    && tutorial_notices::decode_tutorial_notice(delta.payload)
                        .map_err(|error| format!("{error:?}"))?
                        == tutorial_notices::TutorialNotice::StatusText(
                            "Your spells are no longer on cooldown.".into(),
                        )
                {
                    assert!(result_sequence.is_some_and(|seq| frame.server_sequence() > seq));
                    assert!(!notice);
                    notice = true;
                }
            }
            _ => {}
        }
    }
    assert!(result_sequence.is_some() && clear && notice);
    let before = gift(&root, "before", &session)?;
    let after = gift(&root, "after", &session)?;
    let relog_session = std::fs::read(root.join("w09-gift-relog-session.bin"))?;
    assert_ne!(relog_session, session);
    let relog = gift(&root, "relog", &relog_session)?;
    assert_eq!([before, after, relog], [3_600_000; 3]);
    Ok(())
}

fn gift(
    root: &std::path::Path,
    label: &str,
    expected_session: &[u8],
) -> Result<u64, Box<dyn Error>> {
    let session = std::fs::read(root.join(format!("w09-gift-{label}-session.bin")))?;
    wire::GameSessionId::decode(&session)?;
    assert_eq!(session, expected_session);
    let outgoing = std::fs::read(root.join(format!("w09-gift-{label}-client.bin")))?;
    let incoming = std::fs::read(root.join(format!("w09-gift-{label}-server.bin")))?;
    let requests = frames(&outgoing)?
        .into_iter()
        .filter(|frame| frame.message_type() == MessageType::ClientCommand)
        .collect::<Vec<_>>();
    let [request] = requests.as_slice() else {
        return Err("expected exactly one Gift status command".into());
    };
    if let Some(wire_session) = request.client_command_session_id()? {
        assert_eq!(wire_session, expected_session);
    }
    let generation = request.connection_generation();
    let command = request.client_command(generation)?;
    assert_eq!(
        command.command_type,
        wire::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
    );
    assert!(command.payload.is_empty());
    let results = frames(&incoming)?
        .into_iter()
        .filter(|frame| frame.message_type() == MessageType::CommandResult)
        .collect::<Vec<_>>();
    let [result] = results.as_slice() else {
        return Err("expected exactly one Gift status result".into());
    };
    assert_eq!(result.connection_generation(), generation);
    let result = wire::decode_command_result(result.payload())?;
    assert_eq!(result.command_id, command.command_id);
    assert_eq!(result.status, CommandStatus::Accepted);
    assert_eq!(
        result.payload.len(),
        wire::wheel_presentation::GIFT_OF_LIFE_STATUS_BYTES
    );
    assert_eq!(result.payload[0], 1);
    Ok(u64::from_le_bytes(result.payload[1..].try_into()?))
}
