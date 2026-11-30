use super::*;

#[test]
fn forge_world_open_gated_command_requires_both_capabilities() -> Result<(), BoxError> {
    use forge_world_open::{
        CAPABILITY_FORGE_WORLD_OPEN_V1 as WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, Request,
        Status,
    };
    use item_forge::CAPABILITY_ITEM_FORGE_V1 as ITEM_FORGE;
    const CAPABILITIES: &[u32] = &[ITEM_FORGE, WORLD_OPEN];
    assert!(
        CAPABILITIES
            .iter()
            .all(|id| CLIENT_SUPPORTED_CAPABILITIES.contains(id))
    );

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let request = Request {
                    x: 0x8123,
                    y: 0x8245,
                    z: 7,
                    stack_index: 3,
                    item_type_id: 37122,
                };
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, CAPABILITIES, CAPABILITIES, &[]).await?;
                    for (id, sequence, status) in [(7, 41, Status::Busy), (8, 42, Status::Opened)] {
                        let frame = read_frame(&mut server).await?;
                        let command = decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(command.command_id, id);
                        assert_eq!(command.command_type, COMMAND_TYPE_FORGE_WORLD_OPEN);
                        assert_eq!(Request::decode(command.payload), Some(request));
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1,
                                sequence,
                                id,
                                CommandStatus::Accepted,
                                &status.encode(),
                            )?,
                        )
                        .await?;
                    }
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(CAPABILITIES)?).await?;
                for status in [Status::Busy, Status::Opened] {
                    let reply = session
                        .gated_command(WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, &request.encode())
                        .await?;
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    assert_eq!(reply.payload, status.encode());
                }
                peer.await??;

                // Admission forbids selecting world-open alone. Exercise the command's own
                // prerequisite check independently of that admission check.
                for (selected, missing) in [(WORLD_OPEN, ITEM_FORGE), (ITEM_FORGE, WORLD_OPEN)] {
                    session.selected_capabilities = vec![selected];
                    assert!(matches!(
                        session
                            .gated_command(WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, &request.encode())
                            .await,
                        Err(SessionError::CapabilityNotSelected { capability }) if capability == missing
                    ));
                    assert_eq!(session.next_command_id(), 9);
                }
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "Forge world-open session test panicked")?
}
