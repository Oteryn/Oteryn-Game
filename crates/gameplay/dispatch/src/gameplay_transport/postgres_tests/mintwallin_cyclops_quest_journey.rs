use super::TestResult;
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};

#[test]
fn mintwallin_cyclops_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("mintwallin-cyclops-quest", || {
        run_journey(
            Route {
                name: "mintwallin_cyclops_quest",
                quest: "oteryn:quest.mintwallin_cyclops_quest",
                claim: "oteryn:reward-claim.kv.mintwallincyclops",
                reward: ("oteryn:item.tibia.i3028", 1),
                bounds: [cell(32585, 32081, -15), cell(32604, 32108, -14)],
                start: cell(32590, 32105, -14),
                ground_loot: &[
                    ("oteryn:item.tibia.i236", 2),
                    ("oteryn:item.tibia.i3276", 1),
                    ("oteryn:item.tibia.i3352", 1),
                    ("oteryn:item.tibia.i3358", 1),
                ],
                level: None,
                tools: &[],
            },
            play,
        )
    })
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let lever = cell(32600, 32105, -14);
    let wall = cell(32600, 32104, -14);
    let western_passage = cell(32592, 32105, -14);
    assert!(j.world.enterable(western_passage));
    assert!(!j.world.enterable(wall));
    j.walk(&[East; 9]).await?;
    j.assert_at(cell(32599, 32105, -14)).await?;
    j.use_at(lever, 1, Committed).await?;
    assert!(!j.world.enterable(western_passage));
    assert!(j.world.enterable(wall));
    j.checkpoint(false).await?;

    j.walk(&[East, North, North, North, North, North]).await?;
    j.assert_at(cell(32600, 32100, -14)).await?;
    j.walk(&[West; 7]).await?;
    j.walk(&[North, North]).await?;
    let approach = cell(32593, 32098, -14);
    j.assert_at(approach).await?;
    let chest = cell(32591, 32097, -14);
    let loot = cell(32592, 32098, -14);
    for appearance in [236, 3276, 3352, 3358] {
        pick_up(j, loot, appearance).await?;
    }
    // The source loot tile is blocked. Reach the chest from its south side.
    j.walk(&[South, West, West, North]).await?;
    let approach = cell(32591, 32098, -14);
    j.assert_at(approach).await?;
    j.use_at(chest, 1, Committed).await?;
    j.checkpoint(true).await?;

    j.reconnect().await?;
    j.assert_at(approach).await?;
    j.checkpoint(true).await?;
    j.use_at(chest, 1, NothingToUse).await?;
    j.checkpoint(true).await?;

    // The northeast passage leads to the exit hole above the minotaur room.
    j.walk(&[South, East, East, North, North]).await?;
    j.walk(&[East; 8]).await?;
    j.walk(&[North; 10]).await?;
    j.walk(&[East, North, North, West]).await?;
    j.assert_at(cell(32601, 32085, -14)).await?;
    j.walk(&[North; 3]).await?;
    j.assert_at(cell(32601, 32082, -15)).await
}

async fn pick_up(
    j: &mut Journey<'_, '_, '_>,
    at: crate::map::overlay::TilePos,
    appearance: u16,
) -> TestResult {
    use super::fixture::debug;
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
        encode_client_command,
        item_view::{
            COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
            ItemMoveSelection, decode_item_move_result, encode_item_move_intent_for,
        },
        world_map::{MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot},
    };
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let admitted = j.admitted;
    let command_id = admitted.continuity.next_command_id;
    let client_task = async move {
        let mut source = None;
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            let message = decode_wire_envelope(&frame)?;
            if message.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(message.payload())?;
                for domain in domains
                    .iter()
                    .filter(|d| d.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
                {
                    let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    source = map
                        .tiles
                        .iter()
                        .find(|tile| {
                            tile.position.x == i32::from(at.x)
                                && tile.position.y == i32::from(at.y)
                                && tile.position.floor == -i16::from(at.floor)
                        })
                        .and_then(|tile| {
                            tile.items.iter().find_map(|item| match item.origin {
                                MapOrigin::Handle(handle) if item.appearance_id == appearance => {
                                    Some(handle)
                                }
                                _ => None,
                            })
                        });
                }
            }
            if message.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: source
                    .ok_or_else(|| format!("no native loot handle for {appearance} at {at:?}"))?,
                destination: ItemMoveDestination::MainBackpack,
            },
            ItemMoveSelection {
                world_interaction: true,
                ..ItemMoveSelection::default()
            },
        )
        .map_err(debug)?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            let message = decode_wire_envelope(&frame)?;
            if message.message_type() == MessageType::CommandResult {
                let result = decode_command_result(message.payload())?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_item_move_result(result.payload).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
        }
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(
            serve_admitted(&mut server, admitted, &j.owner, IDLE_LIVENESS),
            client_task
        )
    })
    .await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
        return Err(format!("MOVE connection ended: {end:?}").into());
    };
    j.admitted = admitted;
    Ok(())
}
