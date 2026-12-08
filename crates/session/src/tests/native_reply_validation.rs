use super::*;
use oteryn_protocol_oteryn::{depot_search, guild_bank, guild_war, house, house_move_out};

#[test]
fn native_reply_house_refusal_requires_negotiation() -> Result<(), BoxError> {
    let mut reply = house::encode_house_result(house::HouseDisposition::Rejected, 0);
    reply.extend([0x78, 0x0a]);
    check_reply(&[49], 49, 56, CommandStatus::Accepted, &reply, false)?;
    check_reply(
        &[49, 66, 744],
        49,
        56,
        CommandStatus::Accepted,
        &reply,
        true,
    )?;
    if let Some(reason) = reply.last_mut() {
        *reason = 0x7f;
    }
    check_reply(
        &[49, 66, 744],
        49,
        56,
        CommandStatus::Accepted,
        &reply,
        false,
    )
}

#[test]
fn native_reply_move_out_refusal_requires_negotiation() -> Result<(), BoxError> {
    for kind in [
        house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT,
        house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
    ] {
        check_empty_body_refusal(&[59], &[59, 66, 744], 59, kind)?;
    }
    Ok(())
}

#[test]
fn native_reply_leadership_refusal_requires_negotiation() -> Result<(), BoxError> {
    check_empty_body_refusal(&[40, 49, 99], &[40, 49, 66, 99, 744], 99, 115)
}

fn check_empty_body_refusal(
    legacy: &'static [u32],
    extended: &'static [u32],
    capability: u32,
    kind: u32,
) -> Result<(), BoxError> {
    let status = CommandStatus::Rejected;
    check_reply(legacy, capability, kind, status, &[], true)?;
    check_reply(legacy, capability, kind, status, &[0x78, 0x0a], false)?;
    check_reply(extended, capability, kind, status, &[0x78, 0x0a], true)?;
    check_reply(extended, capability, kind, status, &[0x78, 0x7f], false)
}

#[test]
fn native_reply_guild_bank_validates_ledger_source() -> Result<(), BoxError> {
    let mut row = vec![8, 1, 16, 2, 24, 1, 32, 1, 40, 0, 58, 16];
    row.extend(uuid_v7(5));
    let reply = |row: &[u8]| -> Result<Vec<u8>, BoxError> {
        let mut body = vec![8, 1, 16, 0, 24, 0, 32, 0, 42, u8::try_from(row.len())?];
        body.extend(row);
        Ok(body)
    };
    let status = CommandStatus::Accepted;
    for kind in [
        guild_bank::COMMAND_TYPE_GUILD_BANK_INTENT,
        guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY,
    ] {
        check_reply(&[55], 55, kind, status, &reply(&row)?, false)?;
        check_reply(&[55, 749], 55, kind, status, &reply(&row)?, true)?;
    }
    row.extend([50, 16]);
    row.extend(uuid_v7(6));
    check_reply(&[55, 749], 55, 69, status, &reply(&row)?, false)
}

#[test]
fn native_reply_guild_war_validates_stake_pair() -> Result<(), BoxError> {
    let mut reply = guild_war::encode_guild_war_result(&guild_war::GuildWarResult {
        code: 1,
        war: uuid_v7(5),
        stakes: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let status = CommandStatus::Accepted;
    check_reply(&[103, 723], 103, 119, status, &reply, true)?;
    reply.extend([24, 1, 32, 2]);
    check_reply(&[103, 723], 103, 119, status, &reply, false)?;
    check_reply(&[103, 723, 750], 103, 119, status, &reply, true)?;
    reply.truncate(reply.len() - 2);
    check_reply(&[103, 723, 750], 103, 119, status, &reply, false)
}

#[test]
fn native_reply_depot_validates_locations() -> Result<(), BoxError> {
    let reply = |path_len| -> Result<Vec<u8>, BoxError> {
        let mut location = [24, 1].repeat(path_len);
        location.extend([32, 1]);
        let mut row = vec![
            8,
            100,
            16,
            0,
            24,
            0,
            32,
            1,
            42,
            2,
            16,
            1,
            50,
            u8::try_from(location.len())?,
        ];
        row.extend(location);
        let mut body = vec![8, 8, 26, u8::try_from(row.len())?];
        body.extend(row);
        Ok(body)
    };
    let status = CommandStatus::Accepted;
    let kind = depot_search::COMMAND_TYPE_DEPOT_SEARCH;
    check_reply(&[153], 153, kind, status, &reply(1)?, false)?;
    check_reply(&[153, 751], 153, kind, status, &reply(1)?, true)?;
    check_reply(
        &[153, 751],
        153,
        kind,
        status,
        &reply(depot_search::MAX_LOCATION_PATH + 1)?,
        false,
    )
}

#[test]
fn native_reply_use_rejects_refusal_on_commit() -> Result<(), BoxError> {
    let kind = world_object::COMMAND_TYPE_USE_INTENT;
    let status = CommandStatus::Accepted;
    check_reply(&[66, 744], 0, kind, status, &[8, 1], true)?;
    check_reply(&[66, 744], 0, kind, status, &[8, 1, 0x78, 0x0a], false)
}

#[test]
fn native_reply_use_preserves_negotiated_shrine_window() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::imbuement;
    let body = imbuement::encode_imbuement_reply(&imbuement::ImbuementReply {
        result: imbuement::ImbuementResult::Ok,
        window: Some(imbuement::ImbuementWindow {
            slot_count: 0,
            applied: Vec::new(),
            offers: Vec::new(),
            clear_gold: 15_000,
        }),
    })
    .map_err(|error| format!("{error:?}"))?;
    check_reply(
        &[4, 6, 66, 68, 744],
        0,
        world_object::COMMAND_TYPE_USE_INTENT,
        CommandStatus::Accepted,
        &body,
        true,
    )
}

fn check_reply(
    selected: &'static [u32],
    capability: u32,
    kind: u32,
    status: CommandStatus,
    reply: &[u8],
    valid: bool,
) -> Result<(), BoxError> {
    let reply = reply.to_vec();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            block_on(async move {
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer_reply = reply.clone();
                let peer = tokio::spawn(async move {
                    if selected.contains(&CAPABILITY_ITEM_VIEW_MOVE_V1) {
                        let domains = [
                            inventory_domain(1, &CharacterInventory::default())?,
                            container_domain(1, &OpenContainer::default())?,
                        ];
                        join_peer_with(
                            &mut server,
                            selected,
                            selected,
                            &[],
                            item_snapshot(Vec::new())?,
                            &domains,
                        )
                        .await?;
                    } else {
                        join_peer(&mut server, selected, selected, &[]).await?;
                    }
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, kind);
                    write_frame(
                        &mut server,
                        &encode_command_result(1, 41, command.command_id, status, &peer_reply)?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(selected)?).await?;
                assert_eq!(session.selected_capabilities(), selected);
                let result = if kind == world_object::COMMAND_TYPE_USE_INTENT {
                    let payload =
                        world_object::encode_use_intent(&world_object::WorldObjectTarget {
                            placement: vec![1; 40],
                            expected_revision: 1,
                        })
                        .map_err(SessionError::from)?;
                    session.world_context_use(&payload).await
                } else {
                    session.gated_command(capability, kind, &[]).await
                };
                peer.await??;
                if valid {
                    let result = result?;
                    assert_eq!(result.payload, reply);
                    assert_eq!(result.status, status);
                    assert!(session.is_usable());
                } else {
                    assert!(
                        result.is_err(),
                        "command {kind} exposed invalid reply: {result:?}"
                    );
                    assert!(!session.is_usable());
                    assert!(matches!(
                        session.gated_command(capability, kind, &[]).await,
                        Err(SessionError::SessionUnusable)
                    ));
                }
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "native reply session thread panicked")?
}
