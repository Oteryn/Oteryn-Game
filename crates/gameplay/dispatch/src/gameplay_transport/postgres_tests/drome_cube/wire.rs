//! The real connection owns sequencing, USE routing, refreshed inventory and status text.
use super::*;
use oteryn_protocol_oteryn::tutorial_notices::{
    STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice, decode_tutorial_notice,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) struct Exchange {
    pub results: Vec<UseDisposition>,
    pub statuses: Vec<crate::foundation::CommandStatus>,
    pub notices: Vec<TutorialNotice>,
    pub retained: AdmittedSession,
}

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payloads: &[Vec<u8>],
) -> TestResult<Exchange> {
    exchange_commands(
        owner,
        admitted,
        (admitted.continuity.next_command_id..).zip(payloads),
        false,
    )
    .await
}

pub(super) async fn exchange_commands<'a>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: impl IntoIterator<Item = (u64, &'a Vec<u8>)>,
    with_ledger: bool,
) -> TestResult<Exchange> {
    let (retained, output) = command_frames(owner, admitted, 2, commands, with_ledger).await?;
    let mut cursor = 0;
    let mut results = Vec::new();
    let mut statuses = Vec::new();
    let mut notices = Vec::new();
    while cursor < output.len() {
        let prefix = output.get(cursor..cursor + 4).ok_or("short frame length")?;
        let length = usize::try_from(u32::from_be_bytes(prefix.try_into()?))?;
        let end = cursor
            .checked_add(4)
            .and_then(|n| n.checked_add(length))
            .ok_or("frame overflow")?;
        let frame = crate::foundation::decode_wire_envelope(
            output.get(cursor + 4..end).ok_or("short frame")?,
        )?;
        match frame.message_type() {
            crate::foundation::MessageType::CommandResult => {
                let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
                statuses.push(result.status);
                results.push(
                    oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                        .map_err(debug)?,
                );
            }
            crate::foundation::MessageType::StateDelta => {
                let delta = oteryn_protocol_oteryn::decode_state_delta(frame.payload())?;
                if delta.domain_id == STATE_DOMAIN_TUTORIAL_NOTICES {
                    notices.push(decode_tutorial_notice(delta.payload).map_err(debug)?);
                }
            }
            _ => {}
        }
        cursor = end;
    }
    Ok(Exchange {
        results,
        statuses,
        notices,
        retained,
    })
}

async fn command_frames<'a>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_type: u32,
    commands: impl IntoIterator<Item = (u64, &'a Vec<u8>)>,
    with_ledger: bool,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut expected_results = 0;
    for (command_id, payload) in commands {
        expected_results += 1;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type,
                payload,
            },
        )?;
        client
            .write_all(&u32::try_from(frame.len())?.to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
    }
    if !with_ledger {
        client.shutdown().await?;
    }
    let wire_owner = WireOwner(owner, with_ledger);
    let serving = async {
        let end = crate::gameplay_transport::connection::serve_admitted(
            &mut server,
            admitted,
            &wire_owner,
            crate::gameplay_transport::connection::IDLE_LIVENESS,
        )
        .await;
        drop(server);
        end
    };
    let receiving = async move {
        let mut output = Vec::new();
        // A retained command may park while resolving its receipt. Closing the
        // write half before its reply can cancel the parked transport turn.
        if with_ledger {
            for _ in 0..expected_results {
                loop {
                    let first = match client.read_u8().await {
                        Ok(first) => first,
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                            return Ok(output);
                        }
                        Err(error) => return Err(error.into()),
                    };
                    let mut prefix = [first, 0, 0, 0];
                    client.read_exact(&mut prefix[1..]).await?;
                    let mut frame = vec![0; usize::try_from(u32::from_be_bytes(prefix))?];
                    client.read_exact(&mut frame).await?;
                    let envelope = crate::foundation::decode_wire_envelope(&frame)?;
                    output.extend_from_slice(&prefix);
                    output.extend_from_slice(&frame);
                    if envelope.message_type() == crate::foundation::MessageType::CommandResult {
                        break;
                    }
                }
            }
        }
        if with_ledger {
            client.shutdown().await?;
        }
        client.read_to_end(&mut output).await?;
        Ok::<_, Box<dyn std::error::Error>>(output)
    };
    let (end, output) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, receiving)
    })
    .await?;
    let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(retained) =
        end
    else {
        return Err(format!("{end:?}").into());
    };
    Ok((retained, output?))
}

pub(super) async fn item_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::action_bar_cooldowns as cooldowns;
    let payload = cooldowns::encode_query(&[definition.get()]).ok_or("cooldown query")?;
    let (_, output) = command_frames(
        owner,
        admitted,
        cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY,
        [(admitted.continuity.next_command_id, &payload)],
        false,
    )
    .await?;
    let mut bytes = output.as_slice();
    while !bytes.is_empty() {
        let length = usize::try_from(u32::from_be_bytes(
            bytes.get(..4).ok_or("frame size")?.try_into()?,
        ))?;
        let (frame, following) = bytes
            .get(4..)
            .and_then(|bytes| bytes.split_at_checked(length))
            .ok_or("short frame")?;
        bytes = following;
        let frame = crate::foundation::decode_wire_envelope(frame)?;
        if frame.message_type() != crate::foundation::MessageType::CommandResult {
            continue;
        }
        let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
        assert_eq!(result.status, crate::foundation::CommandStatus::Accepted);
        let items = cooldowns::decode_reply(result.payload).ok_or("cooldown reply")?;
        let [item] = items.as_slice() else {
            return Err("expected one cooldown".into());
        };
        assert_eq!(item.definition, definition.get());
        return Ok(item.remaining_ms);
    }
    Err("missing cooldown command result".into())
}
