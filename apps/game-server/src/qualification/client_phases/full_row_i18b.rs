//! I18b: browse field, move items out of and into the browse field.
//! Drops a backpack item on the character's tile, browses the tile and moves the listed entry
//! into the main backpack (Moved, backpack credit, and removal from the open view). It closes
//! that view, drops the item again, browses once more, and finally picks it up
//! from the view. The restored backpack count is re-read after logout and a fresh admission.
use super::*;
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use std::collections::BTreeMap;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I18b.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut values = BTreeMap::new();
    for item in &client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .entries
    {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(values)
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(*quantities(client)?.get(&reference.get()).unwrap_or(&0))
}

async fn wait_quantity(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    expected: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event
                && quantity(client, reference)? == expected
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "inventory delta timeout definition={reference} expected={expected} observed={}",
                quantity(client, reference)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("logout refused".into());
    }
    Ok(())
}

use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome};
use oteryn_protocol_oteryn::browse_field as browse;
use oteryn_protocol_oteryn::container_tree as tree;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

fn view_of(selected: &[u32], payload: &[u8]) -> TestResult<tree::ContainerViews> {
    selected_container_views(selected, payload)
        .map_err(|error| format!("step=views-decode observed={error:?}").into())
}

async fn browse_open<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
) -> TestResult<(tree::ContainerViewOutcome, Option<tree::ContainerView>)> {
    let payload =
        browse::encode_browse_field_intent(&browse::BrowseFieldIntent::Open { position: at })
            .map_err(|error| format!("step=browse-encode observed={error:?}"))?;
    let reply = session
        .gated_command(
            browse::CAPABILITY_BROWSE_FIELD_V1,
            browse::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &payload,
        )
        .await?;
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("step=browse-reply observed={error:?}"))?;
    if outcome != tree::ContainerViewOutcome::Opened {
        return Ok((outcome, None));
    }
    let delta = session
        .read_gated_delta(
            tree::STATE_DOMAIN_CONTAINER_VIEWS,
            tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    let view = view_of(session.selected_capabilities(), &delta.payload)?
        .views
        .into_iter()
        .find(|view| view.browse.is_some());
    Ok((outcome, view))
}

fn here(client: &DevClientSession) -> WorldTilePosition {
    let at = client.world_spatial().actor_position;
    WorldTilePosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// Drops the first backpack entry on the actor's own tile and returns its definition and count.
async fn drop_first(
    client: &mut DevClientSession,
    prefer: Option<std::num::NonZeroU32>,
) -> TestResult<(std::num::NonZeroU32, std::num::NonZeroU32)> {
    let item = client
        .inventory()
        .and_then(|inventory| {
            prefer
                .and_then(|want| {
                    inventory
                        .entries
                        .iter()
                        .find(|item| item.item_definition_ref == want)
                })
                .or(inventory.entries.first())
        })
        .copied()
        .ok_or("step=drop observed=no-backpack-item;needed:player-acquired-item")?;
    let at = here(client);
    let before = quantity(client, item.item_definition_ref)?;
    client.take_events();
    let moved = client
        .move_item(&ItemMoveIntent {
            source: item.handle,
            destination: ItemMoveDestination::Ground(at),
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step=drop observed={:?};needed=Moved", moved.outcome).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while quantity(client, item.item_definition_ref)? >= before {
        client.take_events();
        if tokio::time::Instant::now() >= deadline {
            return Err("step=drop observed=no-inventory-debit".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok((item.item_definition_ref, item.count))
}

/// Moves a browse entry into the main backpack and waits for the inventory credit.
async fn take_entry(
    client: &mut DevClientSession,
    entry: &oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult<()> {
    let before = quantity(client, entry.item_definition_ref)?;
    client.take_events();
    let moved = client
        .move_item(&ItemMoveIntent {
            source: entry.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step=take observed={:?};needed=Moved", moved.outcome).into());
    }
    wait_quantity(
        client,
        entry.item_definition_ref,
        before + u64::from(entry.count.get()),
    )
    .await?;
    Ok(())
}

fn has(
    view: &tree::ContainerView,
    definition: std::num::NonZeroU32,
) -> Option<oteryn_protocol_oteryn::item_view::ItemEntry> {
    view.entries
        .iter()
        .find(|entry| entry.item_definition_ref == definition)
        .copied()
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0xf2).await?;
    let at = here(&client);
    let (definition, count) = drop_first(&mut client, None).await?;
    let (outcome, view) = browse_open(client.session_mut(), at).await?;
    let view =
        view.ok_or_else(|| format!("step=browse observed={outcome:?};needed=Opened-with-view"))?;
    let entry = has(&view, definition).ok_or("step=browse observed=dropped-item-not-listed")?;
    take_entry(&mut client, &entry).await?;
    inspect_and_close(client.session_mut(), at, view.view_id, definition).await?;
    let (definition_again, _) = drop_first(&mut client, Some(definition)).await?;
    let (_, again) = browse_open(client.session_mut(), at).await?;
    let again = again.ok_or("step=browse-again observed=no-view")?;
    let entry = has(&again, definition_again)
        .ok_or("step=browse-again observed=re-dropped-item-not-listed")?;
    take_entry(&mut client, &entry).await?;
    let held = quantity(&client, definition)?;
    let mut client = {
        logout(&mut client).await?;
        connect_world(clients, 0xf2).await?
    };
    if quantity(&client, definition)? != held || held < u64::from(count.get()) {
        return Err("step=fresh-admission observed=backpack-count-changed".into());
    }
    logout(&mut client).await?;
    Ok("moved-out-and-in-of-browse-field-and-durable".to_owned())
}

async fn inspect_and_close<S: SessionStream>(
    session: &mut Session<S>,
    at: WorldTilePosition,
    view_id: u8,
    definition: std::num::NonZeroU32,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if session.container_views().is_some_and(|views| {
            views.views.iter().any(|view| {
                view.view_id == view_id
                    && view.browse.is_some_and(|page| page.position == at)
                    && has(view, definition).is_none()
            })
        }) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=browse-after-take observed=no-refreshed-open-view".into());
        }
        session
            .service_liveness_discarding_events(Duration::from_millis(25))
            .await?;
    }

    let outcome = session
        .container_view(tree::ContainerViewIntent::Close { view_id })
        .await?;
    if outcome != Some(tree::ContainerViewOutcome::Closed) {
        return Err(format!("step=close-browse observed={outcome:?};needed=Closed").into());
    }
    let delta = session
        .read_gated_delta(
            tree::STATE_DOMAIN_CONTAINER_VIEWS,
            tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    if view_of(session.selected_capabilities(), &delta.payload)?
        .views
        .iter()
        .any(|view| view.view_id == view_id)
    {
        return Err("step=close-browse observed=view-still-open".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::native_session::Admission;
    use oteryn_protocol_oteryn::{self as native, world_spatial_entities as spatial};
    use std::num::{NonZeroU32, NonZeroU64};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    async fn read_frame(stream: &mut DuplexStream) -> TestResult<Vec<u8>> {
        let mut bytes = vec![0; stream.read_u32().await? as usize];
        stream.read_exact(&mut bytes).await?;
        Ok(bytes)
    }

    #[tokio::test]
    async fn browse_review_i18b_inspects_refresh_and_closes_once() -> TestResult {
        let (client, mut peer) = tokio::io::duplex(4096);
        let selected = &[4, 6, 12, 14, 18, 230];
        let at = WorldTilePosition {
            x: 100,
            y: 100,
            floor: 7,
        };
        let view_id = 3;
        let peer_script = async {
            read_frame(&mut peer).await?;
            let accepted = native::encode_server_accepted(&native::ServerAcceptedValue {
                game_session_id: native::GameSessionId::decode(&v7(1, 1))?,
                world_id: native::WorldId::decode(&v7(2, 2))?,
                channel_id: native::ChannelId::decode(&v7(3, 3))?,
                connection_generation: 1,
                current_server_sequence: 40,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: selected,
            })?;
            peer.write_all(&framed(&accepted)).await?;
            let own = v7(4, 4);
            let position = ActorPosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            let entities = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
                &spatial::WorldSpatialEntitiesSnapshot {
                    content_generation: [1; 32],
                    actor_position: position,
                    own_identity: own,
                    entities: vec![spatial::WorldSpatialEntity {
                        motion: None,
                        display_name: None,
                        kind: spatial::EntityKind::Player,
                        entity: spatial::EntityRef {
                            identity: own,
                            generation: 1,
                        },
                        position,
                        detail: spatial::EntityDetail::Actor {
                            direction: StepDirection::South,
                            appearance_ref: 1,
                            health_percent: 100,
                        },
                    }],
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let map = native::world_map::encode_world_map_snapshot(
                &native::world_map::WorldMapViewSnapshot {
                    header: native::world_map::MapViewHeader {
                        content_generation: [1; 32],
                        bundle_digest: [2; 32],
                        reset_epoch: 0,
                        origin: position,
                        first_visible_floor: 0,
                    },
                    tiles: vec![],
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let snapshots = [
                (
                    1,
                    spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    entities.as_slice(),
                ),
                (9, 1, &[]),
                (11, 1, &[]),
                (14, 1, &[]),
                (17, 1, map.as_slice()),
            ]
            .map(|(domain_id, snapshot_type, payload)| DomainSnapshot {
                domain_id,
                revision: 1,
                snapshot_type,
                payload,
            });
            for frame in native::encode_single_chunk_snapshot(1, 1, 40, &snapshots)? {
                peer.write_all(&framed(&frame)).await?;
            }
            let view = tree::ContainerView {
                view_id,
                container_handle: NonZeroU64::MIN,
                parent_handle: None,
                capacity: browse::BROWSE_FIELD_CAPACITY,
                entries: vec![],
                browse: Some(browse::BrowseFieldPage {
                    position: at,
                    index: 0,
                    total: 0,
                }),
            };
            let refreshed =
                tree::encode_container_views_for(&tree::ContainerViews { views: vec![view] }, true)
                    .map_err(|e| format!("{e:?}"))?;
            peer.write_all(&framed(&native::encode_state_delta(
                1, 41, 14, 1, 2, 1, &refreshed,
            )?))
            .await?;
            let bytes = read_frame(&mut peer).await?;
            let command = native::decode_wire_envelope(&bytes)?.client_command(1)?;
            let toggled = command.command_type == browse::COMMAND_TYPE_BROWSE_FIELD_INTENT;
            if toggled {
                assert_eq!(
                    browse::decode_browse_field_intent(command.payload),
                    Ok(browse::BrowseFieldIntent::Open { position: at })
                );
            } else {
                assert_eq!(
                    command.command_type,
                    tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
                );
                assert_eq!(
                    tree::decode_container_view_intent(command.payload),
                    Ok(tree::ContainerViewIntent::Close { view_id })
                );
            }
            let closed = tree::encode_container_view_result(tree::ContainerViewOutcome::Closed);
            peer.write_all(&framed(&native::encode_command_result(
                1,
                42,
                7,
                CommandStatus::Accepted,
                &closed,
            )?))
            .await?;
            peer.write_all(&framed(&native::encode_state_delta(
                1,
                43,
                14,
                2,
                3,
                1,
                &[],
            )?))
            .await?;
            if toggled {
                let bytes = read_frame(&mut peer).await?;
                let command = native::decode_wire_envelope(&bytes)?.client_command(1)?;
                assert_eq!(
                    tree::decode_container_view_intent(command.payload),
                    Ok(tree::ContainerViewIntent::Close { view_id })
                );
                let stale = tree::encode_container_view_result(tree::ContainerViewOutcome::Stale);
                peer.write_all(&framed(&native::encode_command_result(
                    1,
                    44,
                    8,
                    CommandStatus::Accepted,
                    &stale,
                )?))
                .await?;
                peer.shutdown().await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(toggled)
        };
        let client_script = async {
            let mut session = Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: CharacterId::decode(&v7(4, 4))?,
                    admission_material: b"browse-fixture",
                    client_build_id: "i18b-browse-review",
                    supported_capabilities: selected,
                    deadline: Duration::from_secs(2),
                },
            )
            .await?;
            inspect_and_close(&mut session, at, view_id, NonZeroU32::MIN).await
        };
        let (toggled, result) = tokio::join!(peer_script, client_script);
        result?;
        assert!(!toggled?, "inspection issued a second Browse Open");
        Ok(())
    }
}
