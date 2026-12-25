//! Browse Up through the admitted wire route and the durable container observer.
mod fixture {
    // The fixture uses the caller's Case and wire hooks for its scenario.
    include!("browse_field/fixture.rs");
}

use super::TestResult;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

const BAG: &str = "oteryn:item.tibia.i2854";
const COIN: &str = "oteryn:item.tibia.i3031";
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: 7,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Closed,
    Legacy,
    FencedObservation,
    MissingParent,
    OutOfRange,
    LostReply,
    Paging,
    Relog,
    Backpack,
    // Named by the shared browse fixture; these drivers never select them.
    #[allow(dead_code, reason = "shared browse_field/fixture.rs matches on it")]
    StackOrder,
    #[allow(dead_code, reason = "shared browse_field/fixture.rs matches on it")]
    RetryGroundRead,
}

#[test]
fn closed_browse_child_refuses_up_and_preserves_the_field() -> TestResult {
    run(
        Case::Closed,
        "closed_browse_child_refuses_up_and_preserves_the_field",
    )
}

#[test]
fn legacy_ground_container_up_refuses_and_preserves_the_backpack() -> TestResult {
    run(
        Case::Legacy,
        "legacy_ground_container_up_refuses_and_preserves_the_backpack",
    )
}

#[test]
fn parentless_container_up_refuses_and_preserves_the_field() -> TestResult {
    run(
        Case::MissingParent,
        "parentless_container_up_refuses_and_preserves_the_field",
    )
}

#[test]
fn leaving_browse_range_closes_the_ground_child_and_preserves_the_backpack() -> TestResult {
    run(
        Case::OutOfRange,
        "leaving_browse_range_closes_the_ground_child_and_preserves_the_backpack",
    )
}

#[test]
fn replay_of_unacknowledged_browse_up_keeps_two_windows_and_no_receipt() -> TestResult {
    run(
        Case::LostReply,
        "replay_of_unacknowledged_browse_up_keeps_two_windows_and_no_receipt",
    )
}

#[test]
fn up_twice_from_nested_ground_bag_keeps_the_scrolled_field_and_reopens_page_zero() -> TestResult {
    run(
        Case::Paging,
        "up_twice_from_nested_ground_bag_keeps_the_scrolled_field_and_reopens_page_zero",
    )
}

#[test]
fn generation_advance_during_up_observation_refuses_the_old_parent() -> TestResult {
    run(
        Case::FencedObservation,
        "generation_advance_during_up_observation_refuses_the_old_parent",
    )
}

#[test]
fn reconnect_reusing_a_view_id_cannot_up_to_the_previous_connections_field() -> TestResult {
    run(
        Case::Relog,
        "reconnect_reusing_a_view_id_cannot_up_to_the_previous_connections_field",
    )
}

fn run(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::scenario(case, async |owner, admitted, harness| {
                wire::exercise(owner, admitted, harness, case).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Browse Up PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

mod wire {
    use super::super::fixture::{Harness, debug, id, join_two};
    use super::super::item_look_fixtures::read_frame;
    use super::{BAG, Case, FIELD, TestResult};
    use crate::gameplay_transport::ComposedFreshAdmission;
    use crate::gameplay_transport::browse_field::FENCE_READ_BARRIER;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{
        AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, LivenessPolicy, serve_admitted,
    };
    use oteryn_protocol_oteryn::{self as protocol, CommandStatus, MessageType};
    use protocol::browse_field::{self, BrowseFieldIntent};
    use protocol::container_tree::{
        self as tree, ContainerView, ContainerViewIntent as View, ContainerViewOutcome as Outcome,
        ContainerViews,
    };
    use protocol::item_view::{self as items, CharacterInventory, ItemHandle};
    use protocol::world_map as map;
    use protocol::world_spatial::{self, StepDirection, StepDisposition};
    use std::{cell::Cell, num::NonZeroU32, sync::Arc, time::Duration};
    use tokio::io::{AsyncWriteExt, DuplexStream};
    use tokio::sync::Notify;

    const LIVENESS: LivenessPolicy = LivenessPolicy {
        interval: Duration::from_secs(600),
        missed_limit: 3,
    };

    pub(super) async fn exercise(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        mut admitted: AdmittedSession,
        harness: &Harness,
        case: Case,
    ) -> TestResult<Option<Vec<u8>>> {
        let bag_definition = owner
            .active_generation
            .ok_or("active generation")?
            .native_gameplay()
            .ok_or("native gameplay")?
            .item_index()
            .ok_or("item index")?
            .definition_ref("Item", BAG, "definition-r1")
            .ok_or("bag item definition")?;
        if case != Case::MissingParent {
            seed_ground_bag(owner, admitted, harness).await?;
        }
        if case == Case::Paging {
            seed_nested_bag(harness).await?;
        }
        if case == Case::OutOfRange {
            let current =
                crate::gameplay_transport::FreshAdmissionStore::from_root(harness.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    admitted.runtime_actor.ok_or("positioned actor")?,
                    admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        if case == Case::Legacy {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 12, 14, 18])
                    .ok_or("legacy container capability selection")?;
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let barrier = Arc::new((Notify::new(), Notify::new()));
        let client_barrier = Arc::clone(&barrier);
        let peer = async move {
            let (inventory, map) = snapshot(&mut client).await?;
            let response = if case == Case::Legacy {
                legacy(
                    &mut client,
                    &inventory,
                    ground_bag_handle(&map, bag_definition)?,
                    harness,
                )
                .await?;
                None
            } else if case == Case::FencedObservation {
                fenced_observation(
                    &mut client,
                    &inventory,
                    ground_bag_handle(&map, bag_definition)?,
                    harness,
                    admitted,
                    &client_barrier,
                )
                .await?;
                None
            } else {
                scenario(&mut client, &inventory, bag_definition, harness, case).await?
            };
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(response)
        };
        let (end, response) = tokio::time::timeout(
            Duration::from_secs(60),
            join_two(
                FENCE_READ_BARRIER.scope(
                    (
                        if case == Case::FencedObservation {
                            2
                        } else {
                            usize::MAX
                        },
                        Cell::new(0),
                        barrier,
                    ),
                    serve_admitted(&mut server, admitted, owner, LIVENESS),
                ),
                peer,
            ),
        )
        .await?;
        let response = response?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok(response)
    }

    async fn scenario(
        client: &mut DuplexStream,
        inventory: &CharacterInventory,
        bag_definition: NonZeroU32,
        harness: &Harness,
        case: Case,
    ) -> TestResult<Option<Vec<u8>>> {
        let backpack = inventory.main_backpack.ok_or("main backpack")?.handle;
        browse(client, 1, BrowseFieldIntent::Open { position: FIELD }).await?;
        let opened = views(client).await?;
        let field_id = opened.views.first().ok_or("field view")?.view_id;
        if case == Case::MissingParent {
            let root = open(client, 2, backpack).await?;
            let root_id = by_handle(&root, backpack)?.view_id;
            assert!(by_id(&root, root_id)?.parent_handle.is_none());
            container(client, 3, View::Up { view_id: root_id }, Outcome::Stale).await?;
            container(client, 4, View::Close { view_id: root_id }, Outcome::Closed).await?;
            assert_eq!(views(client).await?, opened);
            assert_eq!(receipts(harness).await?, 0);
            return Ok(None);
        }
        let field = by_id(&opened, field_id)?;
        let (bag, next) = if let Some(bag) = field
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == bag_definition)
        {
            (bag.handle, 2)
        } else {
            browse(
                client,
                2,
                BrowseFieldIntent::Seek {
                    view_id: field_id,
                    index: 30,
                },
            )
            .await?;
            let second = views(client).await?;
            let bag = by_id(&second, field_id)?
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == bag_definition)
                .ok_or("ground bag on second page")?;
            (bag.handle, 3)
        };
        let opened_bag = open(client, next, bag).await?;
        let bag_view = by_handle(&opened_bag, bag)?;
        let bag_id = bag_view.view_id;
        assert_ne!(bag_id, field_id);
        let original = by_id(&opened_bag, field_id)?;
        let next = next + 1;
        assert_eq!(receipts(harness).await?, 0);
        match case {
            Case::Closed => {
                container(
                    client,
                    next,
                    View::Close { view_id: bag_id },
                    Outcome::Closed,
                )
                .await?;
                let expected = ContainerViews {
                    views: vec![original.clone()],
                };
                assert_eq!(views(client).await?, expected);
                container(
                    client,
                    next + 1,
                    View::Up { view_id: bag_id },
                    Outcome::Stale,
                )
                .await?;
                let reopened = open(client, next + 2, bag).await?;
                assert_eq!(reopened, opened_bag);
            }
            Case::OutOfRange => {
                let with_backpack = open(client, next, backpack).await?;
                let unrelated = by_handle(&with_backpack, backpack)?.clone();
                for command_id in next + 1..=next + 3 {
                    send(
                        client,
                        command_id,
                        1,
                        &world_spatial::encode_step_intent(StepDirection::East),
                    )
                    .await?;
                    assert_eq!(
                        world_spatial::decode_step_result(&accepted(client, command_id).await?)
                            .map_err(debug)?,
                        StepDisposition::Moved
                    );
                }
                assert_eq!(views(client).await?.views, vec![unrelated.clone()]);
                container(
                    client,
                    next + 4,
                    View::Up { view_id: bag_id },
                    Outcome::Stale,
                )
                .await?;
                container(
                    client,
                    next + 5,
                    View::Close {
                        view_id: unrelated.view_id,
                    },
                    Outcome::Closed,
                )
                .await?;
                assert!(views(client).await?.views.is_empty());
            }
            Case::LostReply | Case::Relog => {
                let up = tree::encode_container_view_intent(&View::Up { view_id: bag_id })
                    .map_err(debug)?;
                send(client, next, tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &up).await?;
                // Drop the command result at the receive boundary, while observing the
                // authoritative window delta that proves the route finished.
                let applied = views(client).await?;
                assert_eq!(applied.views.len(), 2);
                assert_eq!(by_id(&applied, field_id)?, original);
                let parent = by_id(&applied, bag_id)?;
                assert_eq!(parent.browse, original.browse);
                assert_eq!(parent.entries, original.entries);
                assert_eq!(parent.container_handle, original.container_handle);
                if case == Case::Relog {
                    return Ok(Some(up));
                }
                send(client, next, tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &up).await?;
                let (status, payload) = result(client, next).await?;
                assert_eq!(status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    payload,
                    tree::encode_container_view_result(Outcome::Opened),
                    "the duplicate replays the original successful result",
                );
                container(
                    client,
                    next + 1,
                    View::Close { view_id: bag_id },
                    Outcome::Closed,
                )
                .await?;
                assert_eq!(views(client).await?.views, vec![original.clone()]);
            }
            Case::Paging => {
                // Keep another alias on page zero so its item handles stay live
                // while the original window scrolls away from that page.
                container(client, next, View::Up { view_id: bag_id }, Outcome::Opened).await?;
                let anchored = views(client).await?;
                let anchor = by_id(&anchored, bag_id)?;
                let outer = open(client, next + 1, bag).await?;
                let outer = by_handle(&outer, bag)?;
                let nested = outer.entries.first().ok_or("nested ground bag")?.handle;
                let child = open(client, next + 2, nested).await?;
                let child_id = by_handle(&child, nested)?.view_id;
                container(
                    client,
                    next + 3,
                    View::Up { view_id: child_id },
                    Outcome::Opened,
                )
                .await?;
                let parent = views(client).await?;
                assert_eq!(by_id(&parent, child_id)?.container_handle, bag);
                assert!(
                    parent
                        .views
                        .iter()
                        .all(|view| view.view_id != outer.view_id)
                );
                browse(
                    client,
                    next + 4,
                    BrowseFieldIntent::Seek {
                        view_id: field_id,
                        index: 30,
                    },
                )
                .await?;
                let scrolled = views(client).await?;
                let scrolled_field = by_id(&scrolled, field_id)?;
                assert_eq!(scrolled_field.browse.ok_or("scrolled field")?.index, 30);
                container(
                    client,
                    next + 5,
                    View::Up { view_id: child_id },
                    Outcome::Opened,
                )
                .await?;
                let parent = views(client).await?;
                // Crystal 201189f8 src/game/game.cpp:4455–4503 and
                // src/creatures/players/player.cpp:1208–1226 reset only the replaced ID.
                // src/items/containers/container.cpp:55–79 creates the ordered 30-item page.
                assert_eq!(parent.views.len(), 3);
                assert_eq!(by_id(&parent, field_id)?, scrolled_field);
                assert_eq!(by_id(&parent, bag_id)?, anchor);
                let replaced = by_id(&parent, child_id)?;
                assert_eq!(replaced.container_handle, anchor.container_handle);
                assert_eq!(replaced.browse, anchor.browse);
                assert_eq!(replaced.entries, anchor.entries);
                assert_eq!(anchor.browse.ok_or("first page")?.index, 0);
                assert_eq!(anchor.entries.len(), 30);
                container(
                    client,
                    next + 6,
                    View::Close { view_id: bag_id },
                    Outcome::Closed,
                )
                .await?;
                let remaining = views(client).await?;
                assert_eq!(remaining.views.len(), 2);
                assert_eq!(by_id(&remaining, field_id)?, scrolled_field);
                assert_eq!(by_id(&remaining, child_id)?, replaced);
            }
            Case::Backpack | Case::MissingParent | Case::Legacy | Case::FencedObservation | Case::StackOrder | Case::RetryGroundRead => {
                return Err("unexpected fixture case".into());
            }
        }
        assert_eq!(
            receipts(harness).await?,
            0,
            "navigation does not write item move receipts"
        );
        Ok(None)
    }

    async fn legacy(
        client: &mut DuplexStream,
        inventory: &CharacterInventory,
        ground: ItemHandle,
        harness: &Harness,
    ) -> TestResult {
        let backpack = inventory.main_backpack.ok_or("main backpack")?.handle;
        let retained = open(client, 1, backpack).await?;
        let two = open(client, 2, ground).await?;
        let child = by_handle(&two, ground)?;
        assert!(child.parent_handle.is_none());
        assert_eq!(two.views.len(), 2);
        container(
            client,
            3,
            View::Up {
                view_id: child.view_id,
            },
            Outcome::Stale,
        )
        .await?;
        container(
            client,
            4,
            View::Close {
                view_id: child.view_id,
            },
            Outcome::Closed,
        )
        .await?;
        assert_eq!(views(client).await?, retained);
        assert_eq!(receipts(harness).await?, 0);
        Ok(())
    }

    async fn fenced_observation(
        client: &mut DuplexStream,
        inventory: &CharacterInventory,
        ground: ItemHandle,
        harness: &Harness,
        admitted: AdmittedSession,
        barrier: &(Notify, Notify),
    ) -> TestResult {
        let backpack = inventory.main_backpack.ok_or("main backpack")?.handle;
        let retained = open(client, 1, backpack).await?;
        let two = open(client, 2, ground).await?;
        let child = by_handle(&two, ground)?;
        let up = View::Up {
            view_id: child.view_id,
        };
        send(
            client,
            3,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &tree::encode_container_view_intent(&up).map_err(debug)?,
        )
        .await?;
        let payload = {
            let reply = accepted(client, 3);
            tokio::pin!(reply);
            tokio::select! {
                () = barrier.0.notified() => {}
                early = &mut reply => return Err(format!("Up completed before its final fence read: {:?}", early?).into()),
            }
            // The existing browse observation barrier holds the old connection after it
            // assembled the page. Present the durable generation a replacement would commit.
            let advanced = sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
            .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&harness.pool).await;
            barrier.1.notify_one();
            assert_eq!(advanced?.rows_affected(), 1);
            reply.await?
        };
        assert_eq!(
            tree::decode_container_view_result(&payload).map_err(debug)?,
            Outcome::Stale
        );
        container(
            client,
            4,
            View::Close {
                view_id: child.view_id,
            },
            Outcome::Closed,
        )
        .await?;
        assert_eq!(views(client).await?, retained);
        assert_eq!(receipts(harness).await?, 0);
        Ok(())
    }

    fn ground_bag_handle(
        snapshot: &map::WorldMapViewSnapshot,
        definition: NonZeroU32,
    ) -> TestResult<ItemHandle> {
        let tile = snapshot
            .tiles
            .iter()
            .find(|tile| {
                (tile.position.x, tile.position.y, tile.position.floor)
                    == (FIELD.x, FIELD.y, FIELD.floor)
            })
            .ok_or("ground bag tile")?;
        let item = tile
            .items
            .iter()
            .find(|item| item.definition == map::MapDefinition::Item(definition))
            .ok_or("ground bag map item")?;
        let map::MapOrigin::Handle(handle) = item.origin else {
            return Err("ground bag map handle absent".into());
        };
        ItemHandle::new(handle.get()).ok_or_else(|| "invalid map handle".into())
    }

    async fn seed_ground_bag(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        harness: &Harness,
    ) -> TestResult {
        use crate::durability::map_item_mint_audit::map_item_spatial_position;
        let fence = admitted.item_fence.ok_or("item fence")?;
        let base = owner.bundle_map().ok_or("bundle map")?.overlay.base();
        let (content_digest, placement) = {
            let runtime = owner.runtime.lock().await;
            (
                runtime.content_pin().server_artifact_digest(),
                runtime.content_pin().frame_binding_digest(),
            )
        };
        let content = format!(
            "sha256:{}",
            content_digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let cell = map_item_spatial_position(
            FIELD.x.try_into()?,
            FIELD.y.try_into()?,
            (-FIELD.floor).try_into()?,
        );
        // Start the scenario with a real durable Ground container. Command 21 owns
        // navigation and the test can measure its receipts from a clean baseline.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        let placed = sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,$3::text::numeric,$4,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),$5,$6,$7,nextval('game_item_ground_stack_ordinal_seq') FROM moved")
            .bind(id(72).as_slice()).bind(admitted.channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string()).bind(cell)
            .bind(crate::map::overlay::map_revision(base)).bind(content).bind(placement.as_slice()).execute(&mut *tx).await?;
        assert_eq!(placed.rows_affected(), 1);
        tx.commit().await?;
        Ok(())
    }

    async fn seed_nested_bag(harness: &Harness) -> TestResult {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT encode($2,'hex')::uuid,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(72).as_slice()).bind(id(73).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT encode($2,'hex')::uuid,world_id,item_instance_id,1,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(72).as_slice()).bind(id(73).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn replay(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        harness: &Harness,
        payload: &[u8],
    ) -> TestResult {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let peer = async {
            let (inventory, _) = snapshot(&mut client).await?;
            let backpack = inventory
                .main_backpack
                .ok_or("reconnected backpack")?
                .handle;
            assert!(backpack.get() > 1000);
            let binding = open(&mut client, 1, backpack).await?;
            let reused = by_handle(&binding, backpack)?;
            assert_eq!(
                tree::decode_container_view_intent(payload).map_err(debug)?,
                View::Up {
                    view_id: reused.view_id
                }
            );
            send(
                &mut client,
                2,
                tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                payload,
            )
            .await?;
            assert_eq!(
                tree::decode_container_view_result(&accepted(&mut client, 2).await?)
                    .map_err(debug)?,
                Outcome::Stale
            );
            container(
                &mut client,
                3,
                View::Close {
                    view_id: reused.view_id,
                },
                Outcome::Closed,
            )
            .await?;
            assert!(views(&mut client).await?.views.is_empty());
            assert_eq!(receipts(harness).await?, 0);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, response) = tokio::time::timeout(
            Duration::from_secs(60),
            join_two(serve_admitted(&mut server, admitted, owner, LIVENESS), peer),
        )
        .await?;
        response?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok(())
    }

    async fn snapshot(
        client: &mut DuplexStream,
    ) -> TestResult<(CharacterInventory, map::WorldMapViewSnapshot)> {
        let mut inventory = None;
        let mut world_map = None;
        let mut empty_views = false;
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in protocol::decode_snapshot_chunk(envelope.payload())
                        .map_err(debug)?
                        .1
                    {
                        match domain.domain_id {
                            9 => {
                                inventory = Some(
                                    items::decode_character_inventory_with_equip_drop(
                                        domain.payload,
                                        true,
                                    )
                                    .map_err(debug)?,
                                )
                            }
                            tree::STATE_DOMAIN_CONTAINER_VIEWS => {
                                assert!(
                                    tree::decode_container_views_for(domain.payload, true)
                                        .map_err(debug)?
                                        .views
                                        .is_empty()
                                );
                                empty_views = true;
                            }
                            map::STATE_DOMAIN_WORLD_MAP_VIEW => {
                                world_map = Some(
                                    map::decode_world_map_snapshot(domain.payload)
                                        .map_err(debug)?,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                MessageType::SnapshotCommit => {
                    assert!(
                        empty_views,
                        "connection starts with an explicit empty domain 14"
                    );
                    return Ok((
                        inventory.ok_or("inventory snapshot absent")?,
                        world_map.ok_or("map snapshot absent")?,
                    ));
                }
                _ => {}
            }
        }
    }

    async fn send(
        client: &mut DuplexStream,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> TestResult {
        let frame = protocol::encode_client_command(
            1,
            &protocol::ClientCommandValue {
                command_id,
                command_type,
                payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        Ok(())
    }

    async fn result(
        client: &mut DuplexStream,
        command_id: u64,
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                assert_ne!(
                    delta.domain_id,
                    tree::STATE_DOMAIN_CONTAINER_VIEWS,
                    "unexpected view publication before the result of command {command_id}",
                );
            }
            if envelope.message_type() == MessageType::CommandResult {
                let reply = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command_id);
                return Ok((reply.status, reply.payload.to_vec()));
            }
        }
    }

    async fn accepted(client: &mut DuplexStream, command_id: u64) -> TestResult<Vec<u8>> {
        let (status, payload) = result(client, command_id).await?;
        assert_eq!(status, CommandStatus::Accepted, "command {command_id}");
        Ok(payload)
    }

    async fn views(client: &mut DuplexStream) -> TestResult<ContainerViews> {
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    return tree::decode_container_views_for(delta.payload, true).map_err(debug);
                }
            }
        }
    }

    async fn browse(
        client: &mut DuplexStream,
        command_id: u64,
        intent: BrowseFieldIntent,
    ) -> TestResult {
        send(
            client,
            command_id,
            browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &browse_field::encode_browse_field_intent(&intent).map_err(debug)?,
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&accepted(client, command_id).await?)
                .map_err(debug)?,
            Outcome::Opened
        );
        Ok(())
    }

    async fn container(
        client: &mut DuplexStream,
        command_id: u64,
        intent: View,
        expected: Outcome,
    ) -> TestResult {
        send(
            client,
            command_id,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &tree::encode_container_view_intent(&intent).map_err(debug)?,
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&accepted(client, command_id).await?)
                .map_err(debug)?,
            expected,
            "{intent:?}"
        );
        Ok(())
    }

    async fn open(
        client: &mut DuplexStream,
        command_id: u64,
        handle: ItemHandle,
    ) -> TestResult<ContainerViews> {
        container(
            client,
            command_id,
            View::Open {
                handle,
                replace_view: None,
            },
            Outcome::Opened,
        )
        .await?;
        views(client).await
    }

    fn by_id(views: &ContainerViews, id: u8) -> TestResult<&ContainerView> {
        views
            .views
            .iter()
            .find(|view| view.view_id == id)
            .ok_or_else(|| format!("view {id} absent").into())
    }

    fn by_handle(views: &ContainerViews, handle: ItemHandle) -> TestResult<&ContainerView> {
        views
            .views
            .iter()
            .find(|view| view.container_handle == handle)
            .ok_or_else(|| format!("view for {handle:?} absent").into())
    }

    async fn receipts(harness: &Harness) -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
                .fetch_one(&harness.pool)
                .await?,
        )
    }
}
