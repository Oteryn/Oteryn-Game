//! HOUSE-1: a catalogue House key reaches the doors of its own building. The two fixture
//! doors carry the committed base-map House ids of the real Quay 1 and Quay 2 doors, so the
//! catalogue's engine House id decides which door the Quay 1 owner may manage.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::house as wire;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const QUAY_1: &str = "oteryn:content.house.quay_1";
const QUAY_2: &str = "oteryn:content.house.quay_2";

#[test]
fn house_owner_manages_own_door_and_not_the_neighbour_door_postgres() -> TestResult {
    super::item_look_fixtures::large_stack(scenario)
}

/// The committed base-map House id under the first catalogue door of `key`.
fn map_house_at_door(key: &str) -> TestResult<u32> {
    use oteryn_world_bundle::bundle::{BUNDLE_BUDGET, TILE_LIMITS};
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let mut door = None;
    for shard in ["houses-00000-00499.json", "houses-00500-00994.json"] {
        let raw = std::fs::read(content.join("houses").join(shard))?;
        let shard: serde_json::Value = serde_json::from_slice(&raw)?;
        for house in shard["houses"].as_array().ok_or("houses")? {
            if house["identity"]["key"] == key {
                door = Some(house["doors"][0].clone());
            }
        }
    }
    let door = door.ok_or("catalogue door")?;
    let at = |i: usize| door[i].as_u64().ok_or("door position");
    let (x, y, z) = (at(0)?, at(1)?, at(2)?);
    let region = content.join(format!(
        "world/placements/region-z{z:02}-x{:03}-y{:03}.b3",
        x / 256,
        y / 256
    ));
    let mut budget = BUNDLE_BUDGET;
    let region = oteryn_world_bundle_compiler::b3::decode_region(
        &std::fs::read(region)?,
        TILE_LIMITS,
        &mut budget,
    )
    .map_err(debug)?;
    region
        .sectors
        .iter()
        .flat_map(|(_, _, tiles)| tiles)
        .find(|tile| (u64::from(tile.x), u64::from(tile.y)) == (x, y) && tile.house != 0)
        .map(|tile| tile.house)
        .ok_or_else(|| format!("no House tile under the {key} door").into())
}

/// The ordinary map fixture with door 42 at x 6 and door 43 at x 7, on Houses `own` and `other`.
fn two_door_bundle(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    own: u32,
    other: u32,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot::{self, tests as fixture};
    use oteryn_world_bundle::bundle;
    let (bytes, mut pins) =
        fixture::bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i1000");
    let mut data = bundle::read(&bytes).map_err(debug)?;
    let tiles = &mut data.sectors.first_mut().ok_or("sector")?.tiles;
    let mut door = None;
    for tile in tiles.iter_mut().filter(|t| t.x == 6) {
        tile.house = own;
        let item = tile.items.last_mut().ok_or("door entry")?;
        item.attrs.door = Some(42);
        door = Some(item.clone());
    }
    let mut door = door.ok_or("door tile")?;
    door.attrs.door = Some(43);
    let neighbour = tiles.iter_mut().find(|t| t.x == 7).ok_or("x 7 tile")?;
    neighbour.house = other;
    neighbour.items.truncate(1);
    neighbour.items.push(door);
    let bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,
        &data.sectors,
        &data.spawns,
        &data.npcs,
    )
    .map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        fixture::door_items,
    )
    .map_err(debug)
}

fn scalar(out: &mut Vec<u8>, tag: u8, mut value: u64) {
    out.push(tag << 3);
    while value >= 128 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn bytes(out: &mut Vec<u8>, tag: u8, value: &[u8]) {
    out.push(tag << 3 | 2);
    let mut n = value.len();
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(value);
}

/// A door access-list intent of the Quay 1 owner for the door at (`x`, 0, 7).
fn door_intent(x: u64, revision: u64) -> Vec<u8> {
    let mut position = Vec::new();
    scalar(&mut position, 1, x);
    scalar(&mut position, 2, 0);
    scalar(&mut position, 3, 14);
    let mut door = Vec::new();
    bytes(&mut door, 1, &position);
    scalar(&mut door, 2, revision);
    bytes(&mut door, 3, &id(41));
    let mut body = Vec::new();
    bytes(&mut body, 5, &door);
    let mut target = Vec::new();
    bytes(&mut target, 1, &id(42));
    bytes(&mut target, 2, QUAY_1.as_bytes());
    bytes(&mut body, 8, &target);
    body
}

async fn send(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    body: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let before = *admitted;
    let command = before.continuity.next_command_id;
    let frame = encode_client_command(
        before.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type: 56,
            payload: body,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    let mut c = 0;
    while c < output.len() {
        let n = u32::from_be_bytes(output[c..c + 4].try_into()?) as usize;
        let envelope = decode_wire_envelope(&output[c + 4..c + 4 + n]).map_err(debug)?;
        c += 4 + n;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
    Err(format!("House result {command} missing: {end:?}").into())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let own = map_house_at_door(QUAY_1)?;
        let other = map_house_at_door(QUAY_2)?;
        assert_ne!(
            own, other,
            "Quay 1 and Quay 2 doors stand on two map Houses"
        );
        let h =
            Harness::create_with_admission_seed(admin, "house_engine_doors", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let world = two_door_bundle(deps.admitted.world_id, deps.admitted.channel_id, own, other)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let digest = owner
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        sqlx::query("WITH property AS (INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until) SELECT encode($1,'hex')::uuid,$2,'private_house',3,100,$4,character_id,account_id,game_character_uuid_v7(),statement_timestamp()+interval '30 days' FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid RETURNING *), slot AS (INSERT INTO game_account_housing_slots(account_id,world_id,house_key) SELECT owner_account_id,world_id,house_key FROM property) INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM property")
            .bind(id(42).as_slice()).bind(QUAY_1).bind(id(41).as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49])
                .ok_or("House selected")?;
        super::journal_inventory::runtime_role(&h.root).await?;
        eprintln!("HOUSE-1 engine doors: Quay 1 door on map House {own}, Quay 2 on {other}");
        // The Quay 1 owner manages the door of the building their catalogue record names...
        assert_eq!(
            send(&owner, &mut admitted, &door_intent(6, 1)).await?,
            (
                CommandStatus::Accepted,
                wire::encode_house_result(wire::HouseDisposition::Ok, 2)
            )
        );
        // ...and not the door of the Quay 2 building next to it.
        assert_eq!(
            send(&owner, &mut admitted, &door_intent(7, 2)).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        let lists: Vec<(String, i64)> = sqlx::query_as("SELECT list_key,count(*) FROM game_house_acl_entries WHERE house_key=$1 GROUP BY list_key ORDER BY list_key")
            .bind(QUAY_1).fetch_all(&h.pool).await?;
        assert_eq!(lists, [("door:6:0:-7".to_owned(), 1)]);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
