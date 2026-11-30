//! First-command USE of a corpse handle published by the real World Map view.
use super::fixture::{Harness, debug, id, join_two};
use super::item_look_fixtures::read_frame;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CorpseContainerPlacement, CorpseLootMintRequest,
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::{ChannelContentPin, MessageType, WorldId, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::{TilePos, map_revision};
use oteryn_protocol_oteryn::item_view::{
    ItemHandle, STATE_DOMAIN_OPEN_CONTAINER, decode_open_container,
};
use oteryn_protocol_oteryn::world_map::{
    MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, encode_client_command,
};
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const GOLD: &str = "oteryn:item.tibia.i3031";
const BAG: &str = "oteryn:item.tibia.i2854";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    Open,
    InvalidateGround,
    BlockContents,
    OutOfReach,
}

#[test]
fn first_command_corpse_use_opens_container() -> TestResult {
    run(Scenario::Open)
}

#[test]
fn first_command_corpse_use_survives_ground_cache_invalidation() -> TestResult {
    run(Scenario::InvalidateGround)
}

#[test]
fn first_command_corpse_use_reports_blocked_contents_as_retryable() -> TestResult {
    run(Scenario::BlockContents)
}

#[test]
fn corpse_use_refusal_keeps_session() -> TestResult {
    run(Scenario::OutOfReach)
}

fn run(scenario: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "first_corpse_use", true, false).await?;
        let result = exercise(&h, scenario).await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED first_corpse_use scenario={scenario:?}");
        Ok(())
    })
}

async fn exercise(h: &Harness, scenario: Scenario) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key: &str| {
        index
            .revision(key)
            .and_then(|revision| index.definition_ref("Item", key, revision))
            .ok_or("pinned item definition")
    };
    let (bytes, bundle) = bundle_with_item_ids(
        (BAG, definition(BAG)?.get() - 1),
        (GOLD, definition(GOLD)?.get() - 1),
    );
    let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
    let revision = map_revision(&base);
    let start = TilePos {
        x: 2,
        y: 0,
        floor: -7,
    };
    let room = pin.qualified_room().clone();
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: revision.clone(),
            bundle,
            start,
        },
        world,
        deps.admitted.channel_id,
        |key| {
            Some(ItemDefinition {
                reference: definition(key).ok()?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: true,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    admitted.item_fence =
        item_fence_of(store.current_session_at(admitted.game_session_id).await?.0);
    // Same map-backed Item USE with carried USE and the legacy rune route negotiated.
    let supported = &[4, 6, 11, 15, 18, 22];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), supported)
            .ok_or("USE selection")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    owner.states.command_ingress.admit(admitted.game_session_id);
    assert_eq!(admitted.continuity.next_command_id, 1);

    let reward = native
        .reward_table()
        .row("oteryn:creature.rat")
        .map_err(debug)?;
    let corpse_item = reward.corpse_item.as_ref().ok_or("rat corpse definition")?;
    let loot = reward
        .loot_table_ref
        .as_ref()
        .ok_or("rat loot definition")?;
    let corpse = definition(&corpse_item.production_key)?;
    let gold = definition(GOLD)?;
    let out_of_reach = scenario == Scenario::OutOfReach;
    let x = if out_of_reach {
        start.x + 4
    } else {
        start.x + 1
    };
    let position = [
        i32::from(x).to_be_bytes().as_slice(),
        i32::from(start.y).to_be_bytes().as_slice(),
        (-i16::from(start.floor)).to_be_bytes().as_slice(),
    ]
    .concat();
    let content_revision = sha256_revision(pin.identity().server_artifact_digest());
    let map_revision = sha256_revision(Sha256::digest(revision.as_bytes()).into());
    let item = |key: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: String::from(key),
        revision_ref: "definition-r1".into(),
    };
    let fence = admitted.item_fence.ok_or("item fence")?;
    let cause = |purpose: &str, ordinal| {
        ItemMintCause::for_test(
            world,
            admitted.channel_id,
            fence.scope_ownership_generation,
            2,
            1,
            TypedDefinitionRef {
                family: loot.family.clone(),
                production_key: loot.production_key.clone(),
                revision_ref: loot.revision_ref.clone(),
            },
            purpose.into(),
            ordinal,
        )
    };
    let mut parent = h
        .root
        .freeze_item_mint(
            &authority,
            &h.node,
            ItemMintRequest {
                cause: cause(CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
                item: TypedDefinitionRef {
                    family: corpse_item.family.clone(),
                    production_key: corpse_item.production_key.clone(),
                    revision_ref: corpse_item.revision_ref.clone(),
                },
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position: position,
                    corpse_ref: id(88).to_vec(),
                    map_revision,
                    content_revision: content_revision.clone(),
                    native_room_placement_context: pin.frame_binding().digest().to_vec(),
                },
                content_revision: content_revision.clone(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = parent.fresh_death_lane_permit().await;
    let minted = h
        .root
        .commit_corpse_mint(&permit, &authority, &h.node, &mut parent, id(41))
        .await
        .map_err(debug)?;
    let ItemMintOutcome::Committed(minted) = minted else {
        return Err(debug(minted).into());
    };
    let mut child = h
        .root
        .freeze_corpse_loot_mint(
            &authority,
            &h.node,
            CorpseLootMintRequest {
                cause: cause("fixture:purpose.first-corpse-use", 1),
                item: item(GOLD),
                quantity: 1,
                placement: CorpseContainerPlacement {
                    corpse_item_instance_id: minted.item_instance_id,
                    placement_ordinal: 1,
                    fluid_subtype: None,
                },
                content_revision,
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let minted = h
        .root
        .commit_corpse_loot_mint(&permit, &authority, &h.node, &mut child)
        .await
        .map_err(debug)?;
    assert!(matches!(minted, ItemMintOutcome::Committed(_)));
    drop(permit);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let client_flow = async {
        let result = async {
            let handle = snapshot_corpse(&mut client, corpse).await?;
            let mut blocked = h.pool.begin().await?;
            if out_of_reach {
                // The corpse is independent of a Drome Cube receipt.
                sqlx::query("LOCK TABLE game_drome_cube_uses IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *blocked)
                    .await?;
            }
            if scenario == Scenario::BlockContents {
                sqlx::query(
                    "LOCK TABLE game_item_corpse_container_entries IN ACCESS EXCLUSIVE MODE",
                )
                .execute(&mut *blocked)
                .await?;
            }
            if scenario == Scenario::InvalidateGround {
                // A different Ground writer invalidates the shared projection
                // after publication. The rat and its loot remain committed.
                owner.states.loop_ground.invalidate();
            }
            let generation = admitted.continuity.connection_generation;
            send_use(&mut client, generation, 1, handle).await?;
            let expected = if out_of_reach {
                UseDisposition::TooFar
            } else {
                UseDisposition::Committed
            };
            if scenario == Scenario::BlockContents {
                read_use(&mut client, 1, UseDisposition::TemporarilyUnavailable).await?;
                blocked.rollback().await?;
                send_use(&mut client, generation, 2, handle).await?;
                read_use(&mut client, 2, expected).await?;
            } else {
                read_use(&mut client, 1, expected).await?;
            }
            if !out_of_reach {
                read_open(&mut client, handle, gold).await?;
            }
            // A second command on the same socket proves the typed refusal did not end it.
            if out_of_reach {
                send_use(&mut client, generation, 2, handle).await?;
                read_use(&mut client, 2, expected).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        let _ = client.shutdown().await;
        result
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(25), join_two(serving, client_flow)).await?;
    let continuity = match end {
        ConnectionEnd::AdmittedThenDisconnected(session) => session.continuity,
        other => return Err(format!("unexpected connection end: {other:?}").into()),
    };
    result.map_err(|error| {
        format!(
            "{error}; server ended with next_command_id={} server_sequence={}",
            continuity.next_command_id, continuity.server_sequence,
        )
    })?;
    assert_eq!(
        continuity.next_command_id,
        if out_of_reach || scenario == Scenario::BlockContents {
            3
        } else {
            2
        }
    );
    Ok(())
}

fn sha256_revision(digest: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut revision = String::from("sha256:");
    for byte in digest {
        let _ = write!(revision, "{byte:02x}");
    }
    revision
}

async fn snapshot_corpse(
    client: &mut DuplexStream,
    definition: NonZeroU32,
) -> TestResult<ItemHandle> {
    let mut handle = None;
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes)?;
        match frame.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                for domain in domains
                    .into_iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
                {
                    let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    for item in map.tiles.iter().flat_map(|tile| &tile.items) {
                        if item.definition == MapDefinition::Item(definition) {
                            let MapOrigin::Handle(found) = item.origin else {
                                return Err("published corpse is missing its item handle".into());
                            };
                            assert!(handle.replace(found).is_none());
                        }
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return handle.ok_or_else(|| "corpse handle missing from map snapshot".into());
            }
            _ => {}
        }
    }
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    handle: ItemHandle,
) -> TestResult {
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn read_use(client: &mut DuplexStream, id: u64, expected: UseDisposition) -> TestResult {
    let expected =
        oteryn_protocol_oteryn::world_object::encode_use_result(expected).map_err(debug)?;
    read_use_payload(client, id, &expected).await
}

async fn read_use_payload(client: &mut DuplexStream, id: u64, expected: &[u8]) -> TestResult {
    loop {
        let bytes = read_frame(client)
            .await
            .map_err(|error| format!("USE {id}: no reply ({error})"))?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload())?;
            let actual = (result.command_id, result.status, result.payload);
            if actual != (id, CommandStatus::Accepted, expected) {
                return Err(format!(
                    "USE {id}: expected {expected:?}, received {actual:?} ({:?})",
                    decode_use_result(result.payload)
                )
                .into());
            }
            return Ok(());
        }
    }
}

async fn read_open(client: &mut DuplexStream, corpse: ItemHandle, gold: NonZeroU32) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(frame.payload())?;
            if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                let view = decode_open_container(delta.payload).map_err(debug)?;
                assert_eq!(view.container_handle, Some(corpse));
                assert_eq!(view.entries.len(), 1);
                assert_eq!(view.entries[0].item_definition_ref, gold);
                assert_eq!(view.entries[0].count.get(), 1);
                return Ok(());
            }
        }
    }
}
