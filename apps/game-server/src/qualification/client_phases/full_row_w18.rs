//! W18: podium/show-off sockets and house interactive cosmetics.
//!
//! Concrete player scenario, derived from W18 in the audit and scenario matrix and from
//! `gameplay_transport/house_podium.rs` plus its durable owner:
//! 1. Admit the node-boot character and send HOUSE QUERY for the character's real world and
//!    Thais.  Assert an accepted, decodable page.  If an open auction is returned, send HOUSE
//!    BID for that server-returned house and assert the result; if there is neither an owned
//!    house nor an auction, fail here with the observed page (the server needs an ordinary
//!    player-reachable auction or harness-provisioned ownership).
//! 2. Enter the owned house with HOUSE TRANSFER and assert the accepted scope transition.
//! 3. Acquire a podium through an ordinary buy/loot/pick-up/furnishing action, then obtain its
//!    item-instance UUID from a server reply.  Send PODIUM QUERY with that UUID and assert the
//!    initial projection.  Never synthesize an item UUID; if no legitimate route exposes one,
//!    fail at this step and name the missing acquisition/identity reply.
//! 4. Send PODIUM SET using the queried revision and a content key valid for the real podium
//!    kind.  Assert Accepted with revision + 1, then send PODIUM PROJECTION and assert kind,
//!    display, direction, key, and revision.
//! 5. Send the same stale PODIUM SET and assert the Changed refusal and an unchanged projection.
//! 6. Log out, freshly admit the same character, re-enter the house, query/projection using the
//!    previously server-issued UUID, and assert the durable display is identical.
//!
//! Steps after a blocked prerequisite are deliberately not fabricated.  The single row result
//! reports the first real player command/reply that prevents the complete lifecycle.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::house as house_wire;
use sqlx::Connection;

const TOWN_KEY: &str = "oteryn:content.area.city.thais";

#[derive(Debug, Clone, PartialEq, Eq)]
struct HouseRow {
    key: String,
    state: u64,
    owned: bool,
    auction_ends_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HousePage {
    disposition: u64,
    rows: Vec<HouseRow>,
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn push_bytes(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    push_varint(out, (field << 3) | 2);
    push_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn read_varint(input: &[u8], cursor: &mut usize) -> TestResult<u64> {
    let mut value = 0_u64;
    for shift in (0..=63).step_by(7) {
        let byte = *input.get(*cursor).ok_or("truncated varint")?;
        *cursor += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("overlong varint".into())
}

fn read_bytes<'a>(input: &'a [u8], cursor: &mut usize) -> TestResult<&'a [u8]> {
    let length = usize::try_from(read_varint(input, cursor)?)?;
    let end = cursor.checked_add(length).ok_or("field length overflow")?;
    let value = input.get(*cursor..end).ok_or("truncated field")?;
    *cursor = end;
    Ok(value)
}

fn query_payload(world: [u8; 16]) -> Vec<u8> {
    let mut payload = Vec::new();
    push_bytes(&mut payload, 1, &world);
    push_bytes(&mut payload, 2, TOWN_KEY.as_bytes());
    push_bytes(&mut payload, 3, &[]);
    payload
}

fn bid_payload(world: [u8; 16], house: &str, maximum: u64) -> Vec<u8> {
    let mut bid = Vec::new();
    push_varint(&mut bid, 8);
    push_varint(&mut bid, maximum);
    let mut target = Vec::new();
    push_bytes(&mut target, 1, &world);
    push_bytes(&mut target, 2, house.as_bytes());
    let mut payload = Vec::new();
    push_bytes(&mut payload, 1, &bid);
    push_bytes(&mut payload, 8, &target);
    payload
}

fn decode_row(input: &[u8]) -> TestResult<HouseRow> {
    let (mut cursor, mut key, mut state, mut owned, mut ends) = (0, None, None, None, None);
    while cursor < input.len() {
        match read_varint(input, &mut cursor)? {
            10 => key = Some(std::str::from_utf8(read_bytes(input, &mut cursor)?)?.to_owned()),
            16 => state = Some(read_varint(input, &mut cursor)?),
            40 => owned = Some(read_varint(input, &mut cursor)? != 0),
            64 => ends = Some(read_varint(input, &mut cursor)?),
            tag if tag & 7 == 0 => {
                let _ = read_varint(input, &mut cursor)?;
            }
            tag if tag & 7 == 2 => {
                let _ = read_bytes(input, &mut cursor)?;
            }
            _ => return Err("unsupported house row wire type".into()),
        }
    }
    Ok(HouseRow {
        key: key.ok_or("house row key absent")?,
        state: state.ok_or("house row state absent")?,
        owned: owned.ok_or("house row ownership absent")?,
        auction_ends_ms: ends,
    })
}

fn decode_page(input: &[u8]) -> TestResult<HousePage> {
    let (mut cursor, mut disposition, mut rows) = (0, None, Vec::new());
    while cursor < input.len() {
        match read_varint(input, &mut cursor)? {
            8 => disposition = Some(read_varint(input, &mut cursor)?),
            26 => rows.push(decode_row(read_bytes(input, &mut cursor)?)?),
            34 => {
                let _ = read_bytes(input, &mut cursor)?;
            }
            _ => return Err("unsupported house page field".into()),
        }
    }
    Ok(HousePage {
        disposition: disposition.ok_or("house page disposition absent")?,
        rows,
    })
}

fn decode_result(input: &[u8]) -> TestResult<(u64, u64)> {
    let (mut cursor, mut disposition, mut revision) = (0, None, None);
    while cursor < input.len() {
        match read_varint(input, &mut cursor)? {
            8 => disposition = Some(read_varint(input, &mut cursor)?),
            16 => revision = Some(read_varint(input, &mut cursor)?),
            _ => return Err("unsupported house result field".into()),
        }
    }
    Ok((
        disposition.ok_or("house result disposition absent")?,
        revision.ok_or("house result revision absent")?,
    ))
}

async fn exchange(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(house_wire::CAPABILITY_HOUSE_V1, command, payload)
        .await?)
}

fn auction_is_open(ends_ms: Option<u64>, now_ms: u64) -> bool {
    ends_ms.is_some_and(|deadline| deadline > now_ms)
}

/// Populate the disposable World through the control database, as G01 does for
/// settled ownership. An authored House is only metadata until a property exists.
async fn prepare_open_auctions(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/houses/houses-00000-00499.json"
    ))?;
    let mut houses: Vec<_> = catalogue["houses"].as_array()
        .ok_or("W18 authored House catalogue")?
        .iter()
        .filter(|house| house["town"]["key"] == TOWN_KEY && house["kind"] == "private_house")
        .filter_map(|house| Some((
            house["identity"]["key"].as_str()?,
            house["rent_gold"].as_i64().filter(|rent| *rent > 0)?,
        )))
        .collect();
    houses.sort_unstable_by_key(|(key, _)| *key);
    let [(first, first_rent), (second, second_rent), ..] = houses.as_slice() else {
        return Err("W18 needs two authored Thais houses with rent".into());
    };
    let keys = vec![(*first).to_owned(), (*second).to_owned()];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    open_fixture_auctions(
        &mut database,
        &clients.world,
        &clients.channel,
        &keys,
        &[*first_rent, *second_rent],
    )
    .await?;
    Ok(keys)
}

async fn open_fixture_auctions(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
    channel: &[u8; 16],
    keys: &[String],
    rents: &[i64],
) -> TestResult {
    let mut tx = database.begin().await?;
    // One hour is the existing PG fixture's observation window. The fixture is
    // initialized after activation so the query sees the exact live digest.
    sqlx::query(
        "WITH activation AS (
             SELECT world_id,server_artifact_digest FROM game_content_activations
              WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
              ORDER BY activation_sequence DESC LIMIT 1
         ), properties AS (
             INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest)
             SELECT a.world_id,h.key,'private_house',2,h.rent,a.server_artifact_digest
             FROM activation a CROSS JOIN unnest($3::text[],$4::bigint[]) AS h(key,rent)
             ON CONFLICT(world_id,house_key) DO UPDATE
               SET state=2, revision=game_house_properties.revision+1
               WHERE game_house_properties.state=1
                 AND game_house_properties.kind=EXCLUDED.kind
                 AND game_house_properties.content_digest=EXCLUDED.content_digest
             RETURNING world_id,house_key,rent_gold,ownership_generation
         ), anchors AS (
             INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref)
             SELECT world_id,house_key,ownership_generation,game_character_uuid_v7() FROM properties
             ON CONFLICT(world_id,house_key) DO NOTHING
         )
         INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at)
         SELECT game_character_uuid_v7(),world_id,house_key,rent_gold,statement_timestamp()+interval '1 hour'
           FROM properties",
    )
    .bind(world.as_slice())
    .bind(channel.as_slice())
    .bind(keys)
    .bind(rents)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let auction_keys = prepare_open_auctions(clients).await?;
    let mut client = connect_character(clients, 0xc8, 1).await?;
    if !client
        .selected_capabilities()
        .contains(&house_wire::CAPABILITY_HOUSE_V1)
        || !client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1)
    {
        return Err(format!(
            "step-1 admission missing house/podium capability; selected={:?}",
            client.selected_capabilities()
        )
        .into());
    }
    let world = WorldId::decode(&clients.world)?;
    let payload = query_payload(*world.as_bytes());
    // Decode our locally encoded command before sending it, as a native client would.
    house_wire::decode_house_query(&payload)
        .map_err(|error| format!("step-1 query encoding: {error:?}"))?;
    let response = exchange(&mut client, house_wire::COMMAND_TYPE_HOUSE_QUERY, &payload).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 HOUSE QUERY observed status={:?} payload={:?}; server needs an accepted house catalogue page",
            response.status, response.payload
        )
        .into());
    }
    let page = decode_page(&response.payload).map_err(|error| {
        format!(
            "step-1 HOUSE QUERY undecodable reply={:?}: {error}",
            response.payload
        )
    })?;
    if page.disposition != house_wire::HouseDisposition::Ok as u64 {
        return Err(format!(
            "step-1 HOUSE QUERY observed disposition={} rows={}; server needs an available house catalogue",
            page.disposition,
            page.rows.len()
        )
        .into());
    }
    evidence(&format!(
        "W18_CHECK step=1 command=HOUSE_QUERY status=Accepted disposition={} rows={} owned={}",
        page.disposition,
        page.rows.len(),
        page.rows.iter().filter(|row| row.owned).count()
    ));
    let now_ms = u64::try_from(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
    )?;
    for key in &auction_keys {
        if !page.rows.iter().any(|row| {
            &row.key == key && row.state == 2 && auction_is_open(row.auction_ends_ms, now_ms)
        }) {
            return Err(format!("step-1 HOUSE QUERY omitted the open Thais auction {key}").into());
        }
    }
    evidence(&format!("W18_CHECK step=1 open_catalogue_auctions={}", auction_keys.len()));
    if let Some(owned) = page.rows.iter().find(|row| row.owned) {
        let mut transfer = vec![8, 1];
        push_bytes(&mut transfer, 2, owned.key.as_bytes());
        oteryn_protocol_oteryn::house_transfer::decode_house_transfer_intent(&transfer)
            .map_err(|error| format!("step-2 transfer encoding: {error:?}"))?;
        let response = client
            .session_mut()
            .gated_command(
                oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
                oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
                &transfer,
            )
            .await?;
        if response.status != CommandStatus::Accepted || response.payload.is_empty() {
            return Err(format!(
                "step-2 HOUSE TRANSFER house={} observed status={:?} payload={:?}; server needs an accepted house-scope acknowledgement",
                owned.key, response.status, response.payload
            )
            .into());
        }
        evidence(&format!(
            "W18_CHECK step=2 command=HOUSE_TRANSFER house={} status=Accepted ack_bytes={}",
            owned.key,
            response.payload.len()
        ));
        return Err(format!(
            "step-3 entered owned house={} but no ordinary acquisition/placement reply exposes a podium item UUID; server needs a player furnishing route with durable item identity",
            owned.key
        )
        .into());
    }
    let Some(auction) = page.rows.iter().find(|row| auction_is_open(row.auction_ends_ms, now_ms)) else {
        return Err(format!(
            "step-1 HOUSE QUERY observed Accepted/Ok with {} rows and 0 owned/open-auction houses; server needs an open auction or a house already won by the player",
            page.rows.len()
        )
        .into());
    };
    let bid = bid_payload(*world.as_bytes(), &auction.key, 1);
    house_wire::decode_house_intent(&bid)
        .map_err(|error| format!("step-1 bid encoding: {error:?}"))?;
    let response = exchange(&mut client, house_wire::COMMAND_TYPE_HOUSE_INTENT, &bid).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 HOUSE BID house={} maximum=1 observed status={:?} payload={:?}; server needs a terminal bid reply",
            auction.key, response.status, response.payload
        )
        .into());
    }
    let (disposition, revision) = decode_result(&response.payload).map_err(|error| {
        format!(
            "step-1 HOUSE BID house={} undecodable reply={:?}: {error}",
            auction.key, response.payload
        )
    })?;
    evidence(&format!(
        "W18_CHECK step=1 command=HOUSE_BID house={} maximum=1 status=Accepted disposition={} revision={revision}",
        auction.key, disposition
    ));
    Err(format!(
        "step-1 HOUSE BID house={} maximum=1 observed status=Accepted disposition={} revision={revision}; character still has no owned house/podium, server needs sufficient legitimately earned funds and a settled auction",
        auction.key, disposition
    )
    .into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(45), verdict::observe(journey(clients))).await;
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step-1 journey timeout after a real house command attempt".into()),
    };
    if let Some(error) = failure {
        evidence(&format!("W18_GAP observed={error}"));
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W18.full status=FAIL seconds={:.3} evidence={}",
            started.elapsed().as_secs_f64(),
            error.replace(char::is_whitespace, "_")
        ));
    } else {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W18.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w18_fixture_opens_auction_for_boot_admitted_vacant_property() -> TestResult {
        use crate::bestiary_postgres_harness::{self as fixture, Harness};

        let Some(admin) = fixture::configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || -> Result<(), String> {
                fixture::runtime().map_err(fixture::debug)?.block_on(async {
                    let h = Harness::create(admin, "w18_open_auctions", false).await?;
                    let result: TestResult = async {
                        let world = fixture::id(fixture::WORLD);
                        let channel = fixture::id(fixture::CHANNEL);
                        let digest = [1_u8; 32];
                        sqlx::query(
                            "INSERT INTO game_control_scope_grants VALUES
                             (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
                        )
                        .bind(world.as_slice())
                        .bind(channel.as_slice())
                        .execute(&h.pool)
                        .await?;
                        sqlx::query(
                            "SELECT game_content_record_activation(
                                encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $3, $3)",
                        )
                        .bind(world.as_slice())
                        .bind(channel.as_slice())
                        .bind(digest.as_slice())
                        .execute(&h.pool)
                        .await?;
                        let keys = ["oteryn:content.house.alai_flats_flat_01".into(),
                                    "oteryn:content.house.alai_flats_flat_02".into()];
                        let rents = [100_i64, 200];
                        sqlx::query(
                            "WITH admitted AS (
                                 INSERT INTO game_house_properties
                                    (world_id,house_key,kind,rent_gold,content_digest)
                                 VALUES (encode($1,'hex')::uuid,$2,'private_house',$3,$4)
                                 RETURNING world_id,house_key,ownership_generation
                             )
                             INSERT INTO game_house_ownership
                                (world_id,house_key,ownership_revision,acquisition_receipt_ref)
                             SELECT world_id,house_key,ownership_generation,game_character_uuid_v7()
                             FROM admitted",
                        )
                        .bind(world.as_slice())
                        .bind(&keys[0])
                        .bind(rents[0])
                        .bind(digest.as_slice())
                        .execute(&h.pool)
                        .await?;
                        let mut connection = h.pool.acquire().await?;
                        open_fixture_auctions(&mut connection, &world, &channel, &keys, &rents).await?;
                        let open_keys: Vec<String> = sqlx::query_scalar(
                            "SELECT p.house_key FROM game_house_properties p
                             JOIN game_house_auctions a USING (world_id, house_key)
                             WHERE world_id=encode($1,'hex')::uuid AND p.state=2
                               AND NOT a.settled AND a.ends_at > statement_timestamp()
                             ORDER BY p.house_key",
                        )
                        .bind(world.as_slice())
                        .fetch_all(&mut *connection)
                        .await?;
                        assert_eq!(open_keys, keys);
                        Ok(())
                    }.await;
                    h.cleanup().await?;
                    result
                }).map_err(fixture::debug)
            })?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            .map_err(Into::into)
    }

    #[test]
    fn journey_regression_rejects_ended_housing_auctions() {
        assert!(auction_is_open(Some(101), 100));
        assert!(!auction_is_open(Some(100), 100));
        assert!(!auction_is_open(Some(99), 100));
        assert!(!auction_is_open(None, 100));
    }

    #[test]
    fn house_query_and_bid_use_protocol_canonical_wire() -> TestResult {
        let mut world = [0x11; 16];
        world[6] = 0x71;
        world[8] = 0x91;
        let query = query_payload(world);
        assert_eq!(
            house_wire::decode_house_query(&query)
                .map_err(|error| format!("query decode: {error:?}"))?
                .world,
            world
        );
        let bid = bid_payload(world, "oteryn:content.house.main_street_1", 37);
        let decoded = house_wire::decode_house_intent(&bid)
            .map_err(|error| format!("bid decode: {error:?}"))?;
        assert_eq!(decoded.world, world);
        assert_eq!(decoded.house, "oteryn:content.house.main_street_1");
        assert_eq!(decoded.action, house_wire::HouseAction::Bid(37));
        Ok(())
    }

    #[test]
    fn house_page_parser_retains_acquisition_facts() -> TestResult {
        let mut row = Vec::new();
        push_bytes(&mut row, 1, b"oteryn:content.house.main_street_1");
        push_varint(&mut row, 16);
        push_varint(&mut row, 2);
        push_varint(&mut row, 40);
        push_varint(&mut row, 1);
        push_varint(&mut row, 64);
        push_varint(&mut row, 1234);
        let mut page = Vec::new();
        push_varint(&mut page, 8);
        push_varint(&mut page, house_wire::HouseDisposition::Ok as u64);
        push_bytes(&mut page, 3, &row);
        assert_eq!(
            decode_page(&page)?,
            HousePage {
                disposition: house_wire::HouseDisposition::Ok as u64,
                rows: vec![HouseRow {
                    key: "oteryn:content.house.main_street_1".into(),
                    state: 2,
                    owned: true,
                    auction_ends_ms: Some(1234),
                }],
            }
        );
        Ok(())
    }
}
