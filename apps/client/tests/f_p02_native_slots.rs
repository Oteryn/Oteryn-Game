use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn spatial() -> Vec<u8> {
    wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: wire::world_spatial::ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
    })
}

async fn admit_peer(peer: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial(),
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit(
    client: DuplexStream,
    peer: &mut DuplexStream,
    caps: &[u32],
) -> Result<Session<DuplexStream>, Error> {
    let (admission, session) = tokio::join!(
        admit_peer(peer, caps),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"bosstiary-replay",
                client_build_id: "native-bosstiary-replay",
                supported_capabilities: caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    admission?;
    Ok(session?)
}

use oteryn_client_ui::boss_encounter::{Intent, panel_text};

// Replay payload format from the boss catalogue and detailed slot CommandResults.
// Fixed bytes keep this replay independent of the protocol encoders under test.
const BEFORE_KILL: &[u8] = b"BCP1\x00\x00\x00\x00\xa0\x05\x00\x00\x00\x00\x00\x00\x01\x16\x00oteryn:creature.oberon\x13\x00Grand Master Oberon\x02;\x00\x00\x00\x00\x00\x00\x00\x05\x00\x00\x00\x00\x00\x00\x00\x14\x00\x00\x00\x00\x00\x00\x00<\x00\x00\x00\x00\x00\x00\x00\x0a\x00(\x00d\x00\xe2\x04\x00\x00\x00";
const AFTER_KILL: &[u8] = b"BCP1\x00\x00\x00\x00\xdc\x05\x00\x00\x00\x00\x00\x00\x01\x16\x00oteryn:creature.oberon\x13\x00Grand Master Oberon\x02<\x00\x00\x00\x00\x00\x00\x00\x05\x00\x00\x00\x00\x00\x00\x00\x14\x00\x00\x00\x00\x00\x00\x00<\x00\x00\x00\x00\x00\x00\x00\x0a\x00(\x00d\x00\xe2\x04\x00\x00\x00";
// Progress reads return BD2. The refused mutation still carries a BD1 receipt.
const SLOTS: &[u8] = b"\x00\x03\x00j\x00\x00\x05\xdc\x00\x00\x00\x00\x00\x01\x86\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x16oteryn:creature.oberonBD2\x00j\x00\x00\x00\x83\x00\x00\x00\x00\x00\x00\x03\xe8\x00\x00\x00\x05\xfa\x00\x6b\x00\xfa\x03";
const REFUSED: &[u8] = b"\x04\x03\x00j\x00\x00\x05\xdc\x00\x00\x00\x00\x00\x01\x86\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x16oteryn:creature.oberonBD1\x00j\x00\x00\x00\x83\x00\x00\x00\x00\x00\x00\x03\xe8\x00";

async fn replay(
    peer: &mut DuplexStream,
    link: &PlayLink,
    intent: Intent,
    kind: u32,
    request: &[u8],
    result: &[u8],
) -> Result<(), Error> {
    link.boss_encounter_request(intent);
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!((command.command_type, command.payload), (kind, request));
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            command.command_id + 1,
            command.command_id,
            wire::CommandStatus::Accepted,
            result,
        )?,
    )
    .await?;
    while link.boss_encounter_panel().pending {
        tokio::task::yield_now().await;
    }
    Ok(())
}

#[test]
fn native_bosstiary_replays_mastery_bonus_and_preserves_slot_selection_on_removal_refusal()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let rt = oteryn_client_runtime::ClientRuntime::new()?;
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), async {
                    let (client, mut peer) = tokio::io::duplex(1 << 16);
                    let session = admit(client, &mut peer, &[117]).await?;
                    let (link, incoming, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session, incoming, outbox));
                    while !link.boss_encounter_panel().selected {
                        tokio::task::yield_now().await;
                    }
                    let catalogue = b"BCT1\0\0\0\0\0\0";
                    replay(
                        &mut peer,
                        &link,
                        Intent::Catalogue,
                        133,
                        catalogue,
                        BEFORE_KILL,
                    )
                    .await?;
                    let before = link
                        .boss_encounter_panel()
                        .catalogue
                        .ok_or("catalogue before kill")?;
                    assert_eq!(
                        (
                            before.points,
                            before.entries[0].kills,
                            before.entries[0].stage()
                        ),
                        (1440, 59, 2)
                    );
                    replay(
                        &mut peer,
                        &link,
                        Intent::CatalogueRefresh,
                        133,
                        catalogue,
                        AFTER_KILL,
                    )
                    .await?;
                    let after = link
                        .boss_encounter_panel()
                        .catalogue
                        .ok_or("catalogue after kill")?;
                    assert_eq!(
                        (
                            after.points,
                            after.entries[0].kills,
                            after.entries[0].stage()
                        ),
                        (1500, 60, 3)
                    );
                    assert_eq!(after.entries[0].earned_points(), 100);
                    replay(&mut peer, &link, Intent::SlotsDetailed, 491, &[4, 0], SLOTS).await?;
                    link.boss_slot_select_slot();
                    link.boss_slot_select_slot();
                    let before = link.boss_encounter_panel();
                    assert_eq!(&before.fields[..2], &["oteryn:creature.oberon", "2"]);
                    let slots = before.slots.as_ref().ok_or("detailed slots")?;
                    assert_eq!((slots.points, slots.unlocked, slots.bonus), (1500, 3, 106));
                    assert_eq!(
                        slots
                            .details
                            .as_ref()
                            .and_then(|details| details.progress)
                            .and_then(|progress| progress.next),
                        Some((1530, 107))
                    );
                    assert_eq!(slots.bosses, ["", "oteryn:creature.oberon"]);
                    assert_eq!(
                        slots.details.as_ref().ok_or("equipment bonus")?.bonuses,
                        [0, 131]
                    );
                    assert!(
                        panel_text(&before)
                            .contains("Slot 2: Grand Master Oberon | +131% equipment loot")
                    );
                    replay(
                        &mut peer,
                        &link,
                        Intent::SlotRemoveSelected,
                        491,
                        &[3, 2, 2],
                        REFUSED,
                    )
                    .await?;
                    let after = link.boss_encounter_panel();
                    assert_eq!(after.fields, before.fields);
                    assert_eq!(
                        after.slots,
                        Some(wire::bosstiary_slots::BossSlotReply {
                            status: 4,
                            ..slots.clone()
                        })
                    );
                    assert!(after.summary.contains("Insufficient money"));
                    drop(link);
                    task.await?;
                    Ok::<_, Error>(())
                })
                .await?
            })?
        })?
        .join()
        .map_err(|_| "native Bosstiary replay panicked")?
}
