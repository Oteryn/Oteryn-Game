use super::*;
use oteryn_protocol_oteryn::{
    arena, boss_encounter, boss_rewards, guild_war, personal_map_marks, player_report, world_map,
};

#[test]
fn player_report_reaches_the_peer() -> Result<(), BoxError> {
    let payload =
        player_report::encode_player_report_request(&player_report::PlayerReportRequest {
            kind: player_report::KIND_BUG,
            category: player_report::BUG_CATEGORY_MAP,
            reason: 0,
            action: 0,
            target: String::new(),
            comment: "The bridge is missing from the map".into(),
            map_x: 100,
            map_y: 100,
            map_floor: 7,
        })
        .map_err(|error| format!("{error:?}"))?;
    exchange(
        &[player_report::CAPABILITY_PLAYER_REPORT_V1],
        player_report::COMMAND_TYPE_PLAYER_REPORT,
        payload,
    )
}

#[test]
fn guild_war_reaches_the_peer() -> Result<(), BoxError> {
    let payload =
        guild_war::encode_guild_war_intent(&guild_war::GuildWarIntent::Accept { war: uuid_v7(5) })
            .map_err(|error| format!("{error:?}"))?;
    exchange(
        &[guild_war::CAPABILITY_GUILD_WAR_V1],
        guild_war::COMMAND_TYPE_GUILD_WAR_INTENT,
        payload,
    )
}

#[test]
fn arena_catalogue_reaches_the_peer() -> Result<(), BoxError> {
    exchange(
        &[arena::CAPABILITY_ARENA_V1],
        arena::COMMAND_TYPE_ARENA_CATALOGUE,
        Vec::new(),
    )
}

#[test]
fn boss_reward_browse_reaches_the_peer() -> Result<(), BoxError> {
    let payload = boss_rewards::encode_browse_request(&boss_rewards::BrowseRequest {
        death: uuid_v7(5),
        after_ordinal: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    exchange(
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
        ],
        boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
        payload,
    )
}

#[test]
fn personal_map_marks_query_reaches_the_peer() -> Result<(), BoxError> {
    exchange(
        &[
            npc_service::CAPABILITY_NPC_SERVICE_V1,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            personal_map_marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
        ],
        personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY,
        Vec::new(),
    )
}

fn exchange(selected: &'static [u32], kind: u32, payload: Vec<u8>) -> Result<(), BoxError> {
    let capability = *selected.last().ok_or("missing command capability")?;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            block_on(async move {
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let expected_payload = payload.clone();
                let peer = tokio::spawn(async move {
                    let mut snapshots = Vec::new();
                    let spatial = if selected.contains(&CAPABILITY_ITEM_VIEW_MOVE_V1) {
                        snapshots.push(inventory_domain(1, &CharacterInventory::default())?);
                        snapshots.push(container_domain(1, &OpenContainer::default())?);
                        item_snapshot(Vec::new())?
                    } else {
                        (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0))
                    };
                    if selected.contains(&world_map::CAPABILITY_WORLD_MAP_VIEW_V1) {
                        let map = world_map::encode_world_map_snapshot(
                            &world_map::WorldMapViewSnapshot {
                                header: world_map::MapViewHeader {
                                    content_generation: CONTENT_GENERATION,
                                    bundle_digest: [0x22; 32],
                                    reset_epoch: 0,
                                    origin: at(0, 0),
                                    first_visible_floor: 0,
                                },
                                tiles: Vec::new(),
                            },
                        )
                        .map_err(|error| format!("{error:?}"))?;
                        snapshots.push((
                            world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                            1,
                            world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                            map,
                        ));
                    }
                    join_peer_with(&mut server, selected, selected, &[], spatial, &snapshots)
                        .await?;
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, kind);
                    assert_eq!(command.payload, expected_payload);
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            41,
                            command.command_id,
                            CommandStatus::Rejected,
                            &[],
                        )?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(selected)?).await?;
                assert!(session.is_selected(capability));
                let result = session.gated_command(capability, kind, &payload).await?;
                assert_eq!(result.status, CommandStatus::Rejected);
                peer.await??;
                assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "gated command session thread panicked")?
}

#[test]
fn npc_shop_receipt_accepts_maximum_hireling_sale() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::npc_shop as wire;

    let selected = &[
        npc_service::CAPABILITY_NPC_SERVICE_V1,
        wire::CAPABILITY_NPC_SHOP_V1,
        wire::CAPABILITY_NPC_SHOP_RECEIPT_V1,
    ];
    // The authored hireling buy-loot quote for item 43963.
    let sale = wire::ReceiptReply::Sold {
        units: 1,
        gold: 5_400_000,
    };
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                selected,
                selected,
                &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)),
                &[],
            )
            .await?;
            let frame = read_frame(&mut server).await?;
            let request = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(request.command_type, wire::COMMAND_TYPE_NPC_SHOP);
            assert!(wire::decode_receipt_query(request.payload).is_some());
            write_frame(
                &mut server,
                &encode_command_result(
                    1,
                    41,
                    request.command_id,
                    CommandStatus::Accepted,
                    &sale.encode(),
                )?,
            )
            .await?;
            Ok::<(), BoxError>(())
        });
        let mut session = Session::admit(client, admission_with(selected)?).await?;
        let key = session.next_command_receipt_key()?;
        let result = session.npc_shop_receipt(key).await;
        peer.await??;
        assert_eq!(result?, Some(sale));
        assert!(session.next_command_receipt_key().is_ok());
        Ok::<(), BoxError>(())
    })?
}
