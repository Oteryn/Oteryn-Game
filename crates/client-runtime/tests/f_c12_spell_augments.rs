// Reuse the wire and inventory helpers from this broader item fixture.
#[allow(dead_code)]
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::{
    hotkey_equip,
    spell::{self, ActionBar, SpellFeedback},
};
use oteryn_session::{
    Admission, CharacterId, ItemMoveOutcome, Session, SessionEvent, SpellCastDisposition,
    hotkey_equip as equip_wire,
    item_view::{self, ItemMoveDestination, ItemMoveIntent},
    read_frame, write_frame,
};
use std::{num::NonZeroU32, time::Duration};
use support::{
    BoxError, GAME_SESSION, OWN, envelope, field, handle, inventory, message, run, scalar,
};
use tokio::io::DuplexStream;

#[test]
fn equip_cast_and_unequip_replay_updates_vitals_and_releases_each_command() -> Result<(), BoxError>
{
    run(|| async {
        let (mut session, mut peer) = joined().await?;
        let spell_id = NonZeroU32::MIN;
        let unequip = ItemMoveIntent {
            source: handle(2),
            destination: ItemMoveDestination::MainBackpack,
        };
        let move_payload = item_view::encode_item_move_intent_with_equip_drop(&unequip, true)
            .map_err(|error| format!("{error:?}"))?;
        let fixture = tokio::spawn(async move {
            expect_command(
                &mut peer,
                7,
                equip_wire::COMMAND_TYPE_HOTKEY_EQUIP,
                &equip_wire::Request {
                    definition: NonZeroU32::MIN,
                }
                .encode(),
            )
            .await?;
            delta(&mut peer, 41, 9, 1, &equipped_inventory()?).await?;
            reply(&mut peer, 42, 7).await?;
            expect_command(&mut peer, 8, 3, &[8, 1, 16, 1]).await?;
            reply(&mut peer, 43, 8).await?;
            // Wire payloads for the enhanced cast: 1000 -> 1500 ms and HP/mana 145/70.
            delta(
                &mut peer,
                44,
                20,
                0,
                &[8, 232, 7, 34, 7, 8, 1, 16, 1, 24, 220, 11],
            )
            .await?;
            delta(
                &mut peer,
                45,
                3,
                0,
                &[8, 145, 1, 16, 185, 1, 24, 70, 32, 90, 40, 100],
            )
            .await?;

            expect_command(
                &mut peer,
                9,
                item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                &move_payload,
            )
            .await?;
            delta(&mut peer, 46, 9, 2, &inventory(None)?).await?;
            reply(&mut peer, 47, 9).await?;
            expect_command(&mut peer, 10, 3, &[8, 1, 16, 1]).await?;
            reply(&mut peer, 48, 10).await?;
            // Base cast: 3000 -> 4000 ms and HP/mana 160/50.
            delta(
                &mut peer,
                49,
                20,
                1,
                &[8, 184, 23, 34, 7, 8, 1, 16, 1, 24, 160, 31],
            )
            .await?;
            delta(
                &mut peer,
                50,
                3,
                1,
                &[8, 160, 1, 16, 185, 1, 24, 50, 32, 90, 40, 100],
            )
            .await?;
            Ok::<_, BoxError>(())
        });
        let mut feedback = SpellFeedback::default();
        let mut bar = ActionBar::default();
        let driving = async {
            assert_eq!(
                hotkey_equip::equip_definition(&mut session, NonZeroU32::MIN).await?,
                ItemMoveOutcome::Moved
            );
            assert_eq!(session.inventory().ok_or("inventory")?.equipment.len(), 1);
            session.take_events();

            for (command, health, mana, cooldown) in [(8, 145, 70, 500), (10, 160, 50, 1000)] {
                if command == 10 {
                    assert_eq!(
                        session.move_item(&unequip).await?.outcome,
                        ItemMoveOutcome::Moved
                    );
                    assert!(session.inventory().ok_or("inventory")?.equipment.is_empty());
                    session.take_events();
                }
                let cast =
                    spell::cast_selected(&mut session, &mut feedback, spell_id, false).await?;
                assert_eq!(
                    (cast.command_id, cast.disposition),
                    (command, SpellCastDisposition::Cast)
                );
                let delivered = cast.actor_vitals_delta.ok_or("claimed spell vitals")?.value;
                assert_eq!((delivered.health, delivered.mana), (health, mana));
                assert_eq!(session.actor_vitals(), Some(&delivered));
                assert_eq!(session.next_command_id(), command + 1);
                let events = session.take_events();
                let [SessionEvent::ActorCooldowns(update)] = events.as_slice() else {
                    return Err(format!("expected one cooldown update, got {events:?}").into());
                };
                bar.apply_cooldowns(&update.value);
                assert_eq!(
                    bar.remaining_ms_at(spell_id, &[], update.value.received_at),
                    cooldown
                );
            }
            Ok::<_, BoxError>(())
        };
        tokio::time::timeout(Duration::from_secs(5), driving).await??;
        fixture.await??;
        Ok(())
    })
}

async fn expect_command(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), BoxError> {
    let command = message(&[
        scalar(1, id),
        scalar(2, u64::from(kind)),
        field(4, payload),
        field(16, &GAME_SESSION),
    ]);
    assert_eq!(read_frame(peer).await?, envelope(7, 1, 0, &command));
    Ok(())
}

async fn reply(peer: &mut DuplexStream, sequence: u64, id: u64) -> Result<(), BoxError> {
    let result = message(&[scalar(1, id), scalar(2, 1), field(5, &[8, 1])]);
    write_frame(peer, &envelope(8, 1, sequence, &result)).await?;
    Ok(())
}

async fn delta(
    peer: &mut DuplexStream,
    sequence: u64,
    domain: u64,
    revision: u64,
    payload: &[u8],
) -> Result<(), BoxError> {
    let state = message(&[
        scalar(1, domain),
        scalar(2, revision),
        scalar(3, revision + 1),
        scalar(4, 1),
        field(5, payload),
    ]);
    write_frame(peer, &envelope(9, 1, sequence, &state)).await?;
    Ok(())
}

async fn joined() -> Result<(Session<DuplexStream>, DuplexStream), BoxError> {
    const SELECTED: &[u32] = &[4, 6, 12, 14, 23, 179];
    let uuid = |marker| {
        let mut bytes = [marker; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    };
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let mut accepted = message(&[
        field(1, &GAME_SESSION),
        field(2, &uuid(2)),
        field(3, &uuid(3)),
        scalar(4, 1),
        scalar(6, 7),
        scalar(7, 1),
        scalar(8, 1),
        scalar(9, 1),
    ]);
    for &capability in SELECTED {
        accepted.extend(scalar(10, u64::from(capability)));
    }
    write_frame(&mut peer, &envelope(2, 0, 0, &accepted)).await?;
    let actor = message(&[
        scalar(1, 1),
        field(2, &OWN.identity),
        scalar(3, OWN.generation),
        field(4, &[]),
        scalar(5, 1),
        scalar(6, 1),
        scalar(7, 100),
    ]);
    let spatial = message(&[
        field(1, &[1; 32]),
        field(2, &[]),
        field(3, &OWN.identity),
        field(4, &actor),
    ]);
    let mut body = Vec::new();
    for (domain, revision, kind, payload) in [
        (1, 1, 2, spatial.as_slice()),
        (2, 1, 1, &[]),
        (3, 0, 1, &[8, 80, 16, 185, 1, 24, 90, 32, 90, 40, 100]),
        (9, 1, 1, &inventory(None)?),
        (14, 1, 1, &[]),
        (19, 0, 1, &[]),
        (20, 0, 1, &[]),
    ] {
        body.extend(field(
            1,
            &message(&[
                scalar(1, domain),
                scalar(2, revision),
                scalar(3, kind),
                field(4, payload),
            ]),
        ));
    }
    let begin = message(&[
        scalar(1, 1),
        scalar(2, 1),
        scalar(3, body.len() as u64),
        scalar(4, 40),
    ]);
    for (kind, payload) in [
        (11, begin),
        (12, message(&[scalar(1, 1), field(3, &body)])),
        (13, scalar(1, 1)),
    ] {
        write_frame(&mut peer, &envelope(kind, 1, 0, &payload)).await?;
    }
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&uuid(4))?,
            admission_material: b"fixture-grant",
            client_build_id: "c12-spell-augments",
            supported_capabilities: SELECTED,
            deadline: Duration::from_secs(1),
        },
    )
    .await?;
    read_frame(&mut peer).await?;
    Ok((session, peer))
}

fn equipped_inventory() -> Result<Vec<u8>, BoxError> {
    let mut view = item_view::decode_character_inventory_with_equip_drop(&inventory(None)?, true)
        .map_err(|error| format!("{error:?}"))?;
    let sword = view.entries.pop().ok_or("backpack sword")?;
    view.equipment.push(item_view::EquippedItem {
        slot: item_view::EquipmentSlot::RightHand,
        item: sword,
    });
    item_view::encode_character_inventory_with_equip_drop(&view, true)
        .map_err(|error| format!("{error:?}").into())
}
