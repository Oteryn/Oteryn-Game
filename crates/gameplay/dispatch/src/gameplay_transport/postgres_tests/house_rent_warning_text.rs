//! A due rent warning is readable by its owner at a depot locker.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::public_projections::house_catalogue::{
    PublicHouseCatalogue, PublicHouseMetadata,
};
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, LivenessPolicy, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use crate::map::{
    boot::{BootPins, boot, tests::bundle_with_item_ids},
    facts::ItemDefinition,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, container_tree as tree, decode_command_result,
    decode_state_delta, decode_wire_envelope, encode_client_command,
    item_inscription as inscription,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const HOUSE: &str = "oteryn:content.house.rent_warning_text";

#[test]
fn owner_opens_monthly_rent_warning_in_inbox_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "house_rent_warning_text",
                    true,
                    false,
                )
                .await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result.and(cleanup)
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "house rent warning PG worker panicked")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let (controller, activated_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let locker = "oteryn:item.tibia.i2854";
    let coin = "oteryn:item.tibia.i3031";
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, mut pins) = bundle_with_item_ids(
        (
            locker,
            definition(locker).ok_or("locker definition")?.get() - 1,
        ),
        (coin, definition(coin).ok_or("coin definition")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let tile = bundle
        .sectors
        .iter_mut()
        .flat_map(|s| &mut s.tiles)
        .find(|tile| tile.x == 6)
        .ok_or("locker tile")?;
    tile.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map_revision = crate::map::overlay::map_revision(&base);
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision.clone(),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: definition(key)?,
                solid: Some(key == locker),
                blocks_projectile: false,
                pickupable: key == coin,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        server,
        client,
        frame,
        map.map_revision_digest(),
        (7, 0, 7),
    );
    let deps =
        Dependencies::with_content(pin, activated_pin.qualified_room().clone(), deps.spells)?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    // Admit the authored name through the same checked catalogue as a running World.
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) \
         VALUES(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(123),'1970-01')",
    ).bind(world.as_bytes().as_slice()).bind(server.as_slice()).bind(&map_revision)
        .bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    h.root
        .admit_world_house_properties(
            &authority,
            &h.node,
            PublicHouseCatalogue {
                world,
                channel,
                generation: 1,
                reset_epoch: 0,
                map_revision,
                houses: Some(vec![PublicHouseMetadata {
                    house_key: HOUSE.into(),
                    name: "Admiral's Avenue 1".into(),
                    kind: "private_house".into(),
                    town: "oteryn:content.area.city.thais".into(),
                    size_sqm: 35,
                    beds: 1,
                    rent_gold: 100,
                    content_digest: "01".repeat(32),
                }]),
            },
        )
        .await
        .map_err(debug)?;

    // Only ownership and the already-due cycle are fixtures. The actual tick mints and delivers.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH owned AS (UPDATE game_house_properties p SET state=3, owner_character_id=r.character_id, \
          owner_account_id=r.account_id, ownership_generation=2, revision=revision+1, \
          acquisition_receipt_ref=game_character_uuid_v7(), paid_until=statement_timestamp()-interval '1 second' \
          FROM game_character_roots r WHERE r.character_id=encode($2,'hex')::uuid AND r.world_id=p.world_id \
          AND p.house_key=$1 RETURNING p.*), \
         ownership AS (UPDATE game_house_ownership o SET owner_character_id=p.owner_character_id, \
          ownership_revision=p.ownership_generation, acquisition_receipt_ref=p.acquisition_receipt_ref \
          FROM owned p WHERE o.world_id=p.world_id AND o.house_key=p.house_key), \
         slot AS (INSERT INTO game_account_housing_slots(account_id,world_id,house_key) \
          SELECT owner_account_id,world_id,house_key FROM owned) \
         INSERT INTO game_house_rent_state(world_id,house_key,warnings,next_rent_at) \
         SELECT world_id,house_key,0,paid_until FROM owned",
    ).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let scope = RuntimeScopeRefV1::channel(world, channel);
    assert!(
        h.root
            .advance_house_rent(&authority, &h.node, scope, 1)
            .await?
    );
    let delivered: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_house_rent_inbox_letters r \
         JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.letter_id \
           AND i.world_id=r.world_id AND i.character_id=r.owner_character_id \
         WHERE r.world_id=encode($1,'hex')::uuid AND r.house_key=$2 AND r.warning=1)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        delivered,
        "the tick delivered the first warning to the owner's Inbox"
    );

    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(server.as_slice())
        .bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            12,
            14,
            18,
            37,
            62,
            115,
            153,
            499,
            inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
            tree::CAPABILITY_INBOX_CONTAINER_V1,
        ],
    )
    .ok_or("Inbox and inscription capabilities")?;
    read_inbox_letter(&owner, admitted).await?;
    eprintln!("house rent warning opened through the Inbox and inscription commands");
    Ok(())
}

async fn read_inbox_letter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(
            &mut server,
            admitted,
            owner,
            LivenessPolicy {
                interval: Duration::from_secs(60),
                missed_limit: 3,
            },
        )
        .await;
        drop(server);
    };
    let driving = async move {
        while decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        let id = admitted.continuity.next_command_id;
        let opened = command(
            &mut client,
            admitted,
            id,
            tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN,
            &[],
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&opened).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        let handle = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                let views = tree::decode_container_views_with_appearances(
                    delta.payload,
                    false,
                    false,
                    true,
                )
                .map_err(debug)?;
                let inbox = views.views.first().ok_or("Inbox projection")?;
                assert_eq!(inbox.entries.len(), 1, "the warning is the only Inbox item");
                assert_eq!(inbox.entries[0].appearance_id, 3506);
                break inbox.entries[0].handle;
            }
        };
        let read = inscription::Request {
            item_handle: handle.get(),
        }
        .encode()
        .ok_or("read letter request")?;
        let response = command(
            &mut client,
            admitted,
            id + 1,
            inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
            &read,
        )
        .await?;
        let letter =
            inscription::LegacyReply::decode(&response).ok_or("rent warning inscription")?;
        assert_eq!(
            letter.text,
            "Warning! \nThe monthly rent of 100 gold for your house \"Admiral's Avenue 1\" is payable. Have it within 210 days or you will lose this house."
        );
        assert!(!letter.writable);
        client.shutdown().await?;
        Ok(())
    };
    // Dropping the driving future also closes the client if an assertion fails.
    let ((), result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result
}

async fn command(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            assert_eq!(
                result.status,
                CommandStatus::Accepted,
                "command type {kind}"
            );
            return Ok(result.payload.to_vec());
        }
    }
}
