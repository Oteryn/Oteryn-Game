//! N01 client replay capture: the house owner updates the guest list through the real HOUSE-WIRE-1
//! command, and the same update is replayed with the now-stale ACL revision. Client owner:
//! `apps/client/src/features/0049-house` (`prepare` and the `Panel::apply` reducer in client-ui).
//!
//! Captured: the selected catalogue page after the winning bid (the page the client request is built
//! from), the exact request the server accepted, the accepted ACL reply and the stale refusal.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{CommandStatus, house, raw_feature};
use oteryn_protocol_oteryn::house as wire;

const TOWN_KEY: &str = "oteryn:content.area.city.thais";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

type Reply = oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse;

fn capture_reply(reply: &Reply) -> serde_json::Value {
    serde_json::json!({
        "command_id": reply.command_id,
        "server_sequence": reply.server_sequence,
        "status": reply.status as u32,
        "payload": hex(&reply.payload),
    })
}

async fn send(
    client: &mut DevClientSession,
    command: raw_feature::FeatureCommand,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?)
}

async fn observed_exchange(
    client: &mut DevClientSession,
    command: raw_feature::FeatureCommand,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let capability = command.capability;
    let kind = command.kind;
    evidence(&format!(
        "N01_WIRE direction=request capability={capability} command={kind} payload={}",
        hex(&command.payload)
    ));
    let reply = send(client, command).await?;
    evidence(&format!(
        "N01_WIRE direction=reply capability={capability} command={kind} id={} sequence={} status={:?} payload={}",
        reply.command_id,
        reply.server_sequence,
        reply.status,
        hex(&reply.payload)
    ));
    Ok(reply)
}

fn observe_page(command: u32, page: &house::Page) {
    evidence(&format!(
        "N01_PAGE command={command} rows={} cursor={:?}",
        page.rows.len(),
        page.cursor
    ));
    for row in &page.rows {
        evidence(&format!(
            "N01_PROPERTY command={command} house={} kind={} state={} owned={} price={} ends={:?} maximum={:?}",
            row.house, row.kind, row.state, row.owned, row.price, row.ends, row.maximum
        ));
    }
}

async fn guests(
    client: &mut DevClientSession,
    world: [u8; 16],
    house_key: &str,
) -> TestResult<wire::HouseAclSnapshot> {
    let request = house::acl_query(
        world,
        TOWN_KEY,
        &wire::HouseAclRead {
            house: house_key.to_owned(),
            selector: wire::HouseAclSelector::Guest,
        },
    )
    .map_err(|error| format!("guest list query encode {error}"))?;
    let reply = observed_exchange(client, request).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("guest list query status {:?}", reply.status).into());
    }
    wire::decode_house_acl_snapshot(&reply.payload)
        .map_err(|error| format!("guest list decode {error:?}").into())
}

async fn catalogue_page(
    client: &mut DevClientSession,
    world: [u8; 16],
    cursor: Option<&str>,
) -> TestResult<(house::Page, serde_json::Value)> {
    let request =
        house::query(world, TOWN_KEY, cursor).map_err(|error| format!("query encode {error}"))?;
    let request_bytes = hex(&request.payload);
    let reply = observed_exchange(client, request).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("catalogue status {:?}", reply.status).into());
    }
    let page = house::page(&reply.payload).map_err(|error| format!("catalogue decode {error}"))?;
    observe_page(wire::COMMAND_TYPE_HOUSE_QUERY, &page);
    if page.rows.is_empty()
        || page
            .rows
            .windows(2)
            .any(|pair| pair[0].house >= pair[1].house)
        || cursor.is_some_and(|cursor| page.rows[0].house.as_str() <= cursor)
        || page
            .cursor
            .as_ref()
            .is_some_and(|cursor| page.rows.last().is_none_or(|row| &row.house != cursor))
    {
        return Err("invalid N01 catalogue order or page boundary".into());
    }
    Ok((
        page,
        serde_json::json!({"request": request_bytes, "reply": capture_reply(&reply)}),
    ))
}

fn entrance(key: &str) -> TestResult<TilePos> {
    for body in [
        include_str!("../../../../../content/houses/houses-00000-00499.json"),
        include_str!("../../../../../content/houses/houses-00500-00994.json"),
    ] {
        let value: serde_json::Value = serde_json::from_str(body)?;
        let Some(houses) = value["houses"].as_array() else {
            return Err("House catalogue has no houses array".into());
        };
        if let Some(record) = houses
            .iter()
            .find(|record| record["identity"]["key"].as_str() == Some(key))
        {
            return Ok(TilePos {
                x: u16::try_from(record["entrance"]["x"].as_u64().ok_or("entrance x")?)?,
                y: u16::try_from(record["entrance"]["y"].as_u64().ok_or("entrance y")?)?,
                floor: -i8::try_from(record["entrance"]["z"].as_i64().ok_or("entrance z")?)?,
            });
        }
    }
    Err(format!("House catalogue missing {key}").into())
}

async fn other_acl(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
    house: &str,
) -> TestResult<Vec<(String, Vec<u8>)>> {
    Ok(sqlx::query_as(
        "SELECT list_key, uuid_send(character_id)
         FROM game_house_acl_entries
         WHERE world_id = encode($1,'hex')::uuid AND house_key = $2 AND list_key <> 'guest'
         ORDER BY list_key, character_id",
    )
    .bind(world.as_slice())
    .bind(house)
    .fetch_all(database)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world_id = WorldId::decode(&clients.world)?;
    let world = load_world(bytes, &pin, world_id, ChannelId::decode(&clients.channel)?)?;
    let world_bytes = *world_id.as_bytes();
    // Character 0 owns the house; S05 uses character 1 and the first private house of the page.
    let mut client = connect_character(clients, 0xab, 0).await?;
    let (mut page, mut page_bytes) = catalogue_page(&mut client, world_bytes, None).await?;
    let auction_order_selected = client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_HOUSE_AUCTION_ORDER_V1);
    evidence(&format!(
        "N01_AUCTION_ORDER selected={auction_order_selected}"
    ));
    if auction_order_selected {
        let mut request = house::query(world_bytes, TOWN_KEY, None)
            .map_err(|error| format!("auction query encode {error}"))?;
        request.capability = wire::CAPABILITY_HOUSE_AUCTION_ORDER_V1;
        request.kind = wire::COMMAND_TYPE_HOUSE_AUCTION_LIST;
        let reply = observed_exchange(&mut client, request).await?;
        match house::page(&reply.payload) {
            Ok(page) => observe_page(wire::COMMAND_TYPE_HOUSE_AUCTION_LIST, &page),
            Err(error) => evidence(&format!("N01_AUCTION_ORDER decode={error:?}")),
        }
    }
    let from = tile(client.world_spatial().actor_position)?;
    let mut chosen = None;
    let mut page_cursor = None;
    let mut preceding_pages = Vec::new();
    // Six wire pages bound the search to at most 120 catalogue records.
    for page_index in 0..6 {
        let mut candidates = Vec::new();
        for row in page.rows {
            if row.kind != wire::HouseKind::PrivateHouse as u64 || row.state != 1 || row.owned {
                evidence(&format!(
                    "N01_CANDIDATE house={} status=rejected reason=not_vacant_private kind={} state={} owned={}",
                    row.house, row.kind, row.state, row.owned
                ));
                continue;
            }
            let at = match entrance(&row.house) {
                Ok(at) => at,
                Err(error) => {
                    evidence(&format!(
                        "N01_CANDIDATE house={} status=rejected reason=entrance_lookup error={error}",
                        row.house
                    ));
                    continue;
                }
            };
            candidates.push((row, at));
        }
        // Search the page together so an unreachable page cannot hold the
        // live connection idle for one traversal per house.
        let adjacent = |tile: TilePos, entrance: TilePos| {
            tile.floor == entrance.floor
                && u32::from(tile.x.abs_diff(entrance.x)) + u32::from(tile.y.abs_diff(entrance.y))
                    == 1
        };
        if !candidates.is_empty()
            && let Some(path) = route(world, from, |tile| {
                candidates
                    .iter()
                    .any(|(_, entrance)| adjacent(tile, *entrance))
            })
        {
            let landing = path
                .iter()
                .try_fold(from, |tile, &direction| destination(world, tile, direction))
                .ok_or("planned house route has no landing")?;
            let (row, at) = candidates
                .into_iter()
                .find(|(_, entrance)| adjacent(landing, *entrance))
                .ok_or("planned house route has no catalogue entrance")?;
            evidence(&format!(
                "N01_CANDIDATE house={} status=selected entrance={at:?} steps={}",
                row.house,
                path.len()
            ));
            chosen = Some((row, path));
            break;
        }
        for (row, at) in candidates {
            evidence(&format!(
                "N01_CANDIDATE house={} status=rejected reason=no_walkable_approach from={from:?} entrance={at:?}",
                row.house
            ));
        }
        let Some(next_cursor) = page.cursor else {
            break;
        };
        if page_index == 5 {
            break;
        }
        if page_cursor
            .as_ref()
            .is_some_and(|cursor| cursor >= &next_cursor)
        {
            return Err("house catalogue cursor did not advance".into());
        }
        preceding_pages.push(page_bytes);
        page_cursor = Some(next_cursor);
        (page, page_bytes) =
            catalogue_page(&mut client, world_bytes, page_cursor.as_deref()).await?;
    }
    let (private, path) =
        chosen.ok_or("no reachable vacant private house in six catalogue pages")?;
    let mut at = from;
    for direction in path {
        let expected = destination(world, at, direction).ok_or("missing planned landing")?;
        harness_support::route_step_expected(&mut client, direction, expected).await?;
        at = expected;
        verdict::Harness::global().progress("walk");
    }
    // Global House auction rules let the bidder choose a maximum bounded by bank funds.
    // https://tibia.fandom.com/wiki/House#Auction
    let maximum = 50_000;
    let bid = house::mutation(
        world_bytes,
        &private.house,
        private.revision,
        &house::Action::Bid(maximum),
    )
    .map_err(|error| format!("bid encode {error}"))?;
    evidence(&format!(
        "N01_BID house={} maximum={maximum}",
        private.house
    ));
    let bid_reply = observed_exchange(&mut client, bid).await?;
    let (bid_disposition, _) = house::result(&bid_reply.payload)
        .map_err(|error| format!("bid decode {error}; status {:?}", bid_reply.status))?;
    if bid_reply.status != CommandStatus::Accepted
        || bid_disposition != wire::HouseDisposition::Ok as u64
    {
        return Err(format!(
            "bid disposition {bid_disposition} status {:?}",
            bid_reply.status
        )
        .into());
    }

    let (page, page_bytes) =
        catalogue_page(&mut client, world_bytes, page_cursor.as_deref()).await?;
    let current = page
        .rows
        .iter()
        .find(|row| row.house == private.house)
        .ok_or("owned house missing from the selected page")?;
    if !current.owned {
        return Err("bid has not settled into house ownership".into());
    }
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let unrelated_acl = other_acl(&mut database, &world_bytes, &private.house).await?;
    let guest = clients.characters[1];
    let inventory_before = client.inventory().cloned();
    let container_before = client.open_container().cloned();
    client.take_events();
    let before = guests(&mut client, world_bytes, &private.house).await?;
    if before.revision != current.acl_revision || !before.members.is_empty() {
        return Err("guest-list pre-state diverges from the owned catalogue page".into());
    }
    let acl = house::mutation(
        world_bytes,
        &private.house,
        current.acl_revision,
        &house::Action::Guests(vec![guest]),
    )
    .map_err(|error| format!("acl encode {error}"))?;
    let acl_request = acl.payload.clone();
    let acl_reply = observed_exchange(&mut client, acl.clone()).await?;
    let (acl_disposition, acl_revision) = house::result(&acl_reply.payload)
        .map_err(|error| format!("acl decode {error}; status {:?}", acl_reply.status))?;
    if acl_reply.status != CommandStatus::Accepted
        || acl_disposition != wire::HouseDisposition::Ok as u64
        || Some(acl_revision) != current.acl_revision.checked_add(1)
    {
        return Err(format!("acl reply d={acl_disposition} revision={acl_revision}").into());
    }
    let committed = guests(&mut client, world_bytes, &private.house).await?;
    if committed.revision != acl_revision || committed.members != [guest] {
        return Err("accepted guest edit did not persist the exact guest list".into());
    }
    let stale_reply = observed_exchange(&mut client, acl).await?;
    let (stale_disposition, stale_revision) = house::result(&stale_reply.payload)
        .map_err(|error| format!("stale decode {error}; status {:?}", stale_reply.status))?;
    if stale_reply.status != CommandStatus::Accepted
        || stale_disposition != wire::HouseDisposition::Conflict as u64
        || stale_revision != 0
    {
        return Err(format!("stale reply d={stale_disposition}").into());
    }

    let after_stale = guests(&mut client, world_bytes, &private.house).await?;
    if after_stale != committed {
        return Err("stale guest edit changed the guest list".into());
    }
    let client_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    if client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.take_events().iter().any(|event| {
            matches!(
                event.domain_id(),
                oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_OPEN_CONTAINER
                    | oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
            )
        })
    {
        return Err("unexpected item or container publication during ACL edits".into());
    }
    drop(client);
    let mut fresh = connect_character(clients, 0xac, 0).await?;
    if fresh.join_snapshot().game_session_id == client_session
        || guests(&mut fresh, world_bytes, &private.house).await? != committed
    {
        return Err("guest list after relog differs from the committed list".into());
    }
    let durable: (Vec<u8>, String, Vec<Vec<u8>>) = sqlx::query_as(
        "SELECT uuid_send(p.owner_character_id), p.acl_revision::text,
                ARRAY(SELECT uuid_send(e.character_id)
                      FROM game_house_acl_entries e
                      WHERE (e.world_id, e.house_key) = (p.world_id, p.house_key)
                        AND e.list_key = 'guest' ORDER BY e.character_id)
         FROM game_house_properties p
         WHERE p.world_id = encode($1,'hex')::uuid AND p.house_key = $2",
    )
    .bind(world_bytes.as_slice())
    .bind(&private.house)
    .fetch_one(&mut database)
    .await?;
    if durable
        != (
            clients.characters[0].to_vec(),
            acl_revision.to_string(),
            vec![guest.to_vec()],
        )
    {
        return Err("PostgreSQL owner, ACL revision or guest identities differ after relog".into());
    }
    let receipts: Vec<(String, Vec<u8>, String, String)> = sqlx::query_as(
        "SELECT command_id::text, uuid_send(character_id), list_key, result_revision::text
         FROM game_house_management_receipts
         WHERE game_session_id = encode($1,'hex')::uuid
           AND world_id = encode($2,'hex')::uuid AND house_key = $3
         ORDER BY command_id",
    )
    .bind(client_session.as_bytes().as_slice())
    .bind(world_bytes.as_slice())
    .bind(&private.house)
    .fetch_all(&mut database)
    .await?;
    if receipts
        != [(
            acl_reply.command_id.to_string(),
            clients.characters[0].to_vec(),
            "guest".into(),
            acl_revision.to_string(),
        )]
        || other_acl(&mut database, &world_bytes, &private.house).await? != unrelated_acl
    {
        return Err("duplicate ACL receipt or unexpected non-guest ACL change".into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    preceding_pages.push(page_bytes);
    let capture = serde_json::json!({
        "session": hex(client_session.as_bytes()),
        "world": hex(&world_bytes),
        "house": private.house,
        "member": hex(&guest),
        "pages": preceding_pages,
        "request": hex(&acl_request),
        "acl": capture_reply(&acl_reply),
        "stale": capture_reply(&stale_reply),
        "page_acl_revision": current.acl_revision,
        "acl_revision": acl_revision,
    });
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let bytes = serde_json::to_vec(&capture)?;
    let root = required("E2E_ALL_CAPTURE_DIR")?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join("n01-capture.json"))?
        .write_all(&bytes)?;
    evidence(&format!(
        "N01_CAPTURE session={} sha256={}",
        hex(client_session.as_bytes()),
        hex(&Sha256::digest(&bytes))
    ));
    drop(fresh);
    Ok(format!(
        "house={}|acl_revision={}->{acl_revision}|stale={stale_disposition}",
        private.house, current.acl_revision
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=N01.client status=CAPTURED evidence={}",
            observed.replace(' ', "_")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N01.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=N01.client status=FAIL evidence=timeout"),
    }
}
