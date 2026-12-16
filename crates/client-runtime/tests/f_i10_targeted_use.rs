//! Wire replays for the production native targeted-use caller and Session view stores.
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::world_interaction::{self, Action, Command, Selection, Target};
use oteryn_session::{Session, container_tree, item_view, read_frame, world_map, write_frame};
use std::time::Duration;
use support::{
    BoxError, GAME_SESSION, ORIGIN, envelope, field, handle, joined, message, run, scalar,
};
use tokio::io::DuplexStream;

fn delta(domain: u64, sequence: u64, base: u64, payload: &[u8]) -> Vec<u8> {
    envelope(
        9,
        1,
        sequence,
        &message(&[
            scalar(1, domain),
            scalar(2, base),
            scalar(3, base + 1),
            scalar(4, 1),
            field(5, payload),
        ]),
    )
}

async fn replay(
    session: &mut Session<DuplexStream>,
    mut peer: DuplexStream,
    command: &Command,
    target_handle: u8,
    deltas: Vec<Vec<u8>>,
) -> Result<DuplexStream, BoxError> {
    let result_sequence = session.last_server_sequence() + 1;
    let sequence = result_sequence + u64::try_from(deltas.len())?;
    let server = tokio::spawn(async move {
        let payload = [18, 2, 8, 2, 34, 4, 26, 2, 8, target_handle];
        assert_eq!(
            read_frame(&mut peer).await?,
            envelope(
                7,
                1,
                0,
                &message(&[
                    scalar(1, 7),
                    scalar(2, 2),
                    field(4, &payload),
                    field(16, &GAME_SESSION),
                ])
            ),
        );
        // Command 7, Accepted, USE disposition Committed.
        write_frame(
            &mut peer,
            &envelope(8, 1, result_sequence, &[8, 7, 16, 1, 42, 2, 8, 1]),
        )
        .await?;
        for frame in deltas {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, BoxError>(peer)
    });
    assert_eq!(
        world_interaction::send(session, command).await?,
        "Use with: completed",
    );
    let peer = server.await??;
    tokio::time::timeout(Duration::from_secs(2), async {
        while session.last_server_sequence() < sequence {
            session.wait_for_events(Duration::from_secs(1)).await?;
        }
        Ok::<_, BoxError>(())
    })
    .await??;
    Ok(peer)
}

#[test]
fn targeted_destroy_replaces_the_old_map_item_after_the_committed_reply() -> Result<(), BoxError> {
    run(|| async {
        let (mut session, peer) = joined().await?;
        let mut map = session.world_map_snapshot().ok_or("baseline map")?;
        let tile = map.tiles.first_mut().ok_or("target tile")?;
        let item = tile.items.first_mut().ok_or("destroy target")?;
        assert_eq!(item.origin, world_map::MapOrigin::Handle(handle(40)));
        let mut remains = *item;
        remains.definition = world_map::MapDefinition::Item(
            std::num::NonZeroU32::new(2).ok_or("residue definition")?,
        );
        remains.appearance_id = 3146;
        remains.origin = world_map::MapOrigin::Handle(handle(41));
        tile.items = vec![remains];
        let payload = world_map::encode_world_map_delta(
            &map.header,
            &world_map::WorldMapViewDelta {
                header: map.header,
                tiles: map.tiles,
                cleared: Vec::new(),
            },
        )
        .map_err(|error| format!("destroy delta: {error:?}"))?;
        let command = Command {
            target: Target::Item(handle(40)),
            action: Action::UseOn(handle(2)),
            selection: Some(Selection {
                position: ORIGIN,
                binding: Some((
                    map.header.content_generation,
                    map.header.bundle_digest,
                    map.header.reset_epoch,
                )),
            }),
        };
        let _peer = replay(
            &mut session,
            peer,
            &command,
            40,
            vec![delta(
                u64::from(world_map::STATE_DOMAIN_WORLD_MAP_VIEW),
                42,
                1,
                &payload,
            )],
        )
        .await?;
        let updated = session.world_map_snapshot().ok_or("updated map")?;
        let placed: Vec<_> = updated.tiles.iter().flat_map(|tile| &tile.items).collect();
        assert_eq!(placed, [&remains]);
        assert_eq!(
            world_interaction::send(&mut session, &command).await?,
            "Target changed",
        );
        Ok(())
    })
}

#[test]
fn targeted_pour_updates_the_empty_vial_and_receiving_vessel() -> Result<(), BoxError> {
    run(|| async {
        let (mut session, mut peer) = joined().await?;
        let mut source = session.inventory().ok_or("source inventory")?.clone();
        let vial = source
            .entries
            .iter_mut()
            .find(|item| item.handle == handle(2))
            .ok_or("source vial")?;
        vial.sub_type = 7;
        let filled = item_view::encode_character_inventory_with_equip_drop(&source, true)
            .map_err(|error| format!("filled vial seed: {error:?}"))?;
        let inventory_domain = u64::from(item_view::STATE_DOMAIN_CHARACTER_INVENTORY);
        write_frame(&mut peer, &delta(inventory_domain, 41, 1, &filled)).await?;
        session.wait_for_events(Duration::from_secs(1)).await?;
        assert_eq!(session.inventory(), Some(&source));
        source
            .entries
            .iter_mut()
            .find(|item| item.handle == handle(2))
            .ok_or("source vial")?
            .sub_type = 0;
        let inventory = item_view::encode_character_inventory_with_equip_drop(&source, true)
            .map_err(|error| format!("inventory delta: {error:?}"))?;
        let mut target = support::views(10);
        let vessel = target
            .views
            .first_mut()
            .and_then(|view| view.entries.first_mut())
            .ok_or("receiving vessel")?;
        vessel.sub_type = 7;
        let containers = container_tree::encode_container_views(&target)
            .map_err(|error| format!("receiving vessel delta: {error:?}"))?;
        let command = Command {
            target: Target::Item(handle(10)),
            action: Action::UseOn(handle(2)),
            selection: None,
        };
        let _peer = replay(
            &mut session,
            peer,
            &command,
            10,
            vec![
                delta(inventory_domain, 43, 2, &inventory),
                delta(14, 44, 1, &containers),
            ],
        )
        .await?;
        assert_eq!(session.inventory(), Some(&source));
        assert_eq!(session.container_views(), Some(&target));
        Ok(())
    })
}
