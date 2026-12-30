//! I10 concrete player scenario: house construction kits (capability 207/737).
//! 1. Outside a house, the furniture list and unwrapping the carried kit answer `NotInHouse`, wrapping
//!    the kit answers `Stale`, and nothing carried changes.
//! 2. In the player's own house, unwrap a carried oven kit on a free tile: the kit leaves the
//!    backpack and the oven stands on the map.
//! 3. Wrap the oven with an outdated revision: `Stale`, the oven stays and no kit appears.
//! 4. Use a destroy weapon on the oven: an oven has no authored remains, so it stays whole.
//!    Furniture with remains (Items 2295, 2296, 4995) has no kit and cannot be moved by a player;
//!    the house destroy PostgreSQL cases cover it.
//! 5. Log out and in again: the oven still stands on the same tile. Wrap it: the kit returns.
//! 6. Log out and in again: the kit is carried and the tile is free.
//!
//! The shared G01 fixture supplies the settled house, as for G07. Fluids are rows I11 and A04.
use super::*;
use oteryn_dev_client::client_runtime::{item_use, world_interaction::Target};
use oteryn_dev_client::{DevClientSession, ItemHandle};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::{
    house_transfer, house_wrap as wrap, logout::LogoutResult, world_object,
};

/// A sword from content/houses/destroy-weapons.json.
const WEAPON: u32 = 3264;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "kit-placed-kept-and-wrapped-back".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I10.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn refused(
    client: &mut DevClientSession,
    request: wrap::Request,
    handle: Option<ItemHandle>,
    expected: wrap::Refusal,
) -> TestResult {
    let payload = handle.map_or_else(
        || request.encode(),
        |handle| request.encode_with_handle(handle),
    );
    let reply = character_prep::command_unless_busy(
        client,
        wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
        wrap::COMMAND_WRAP,
        &payload,
    )
    .await?;
    if wrap::Reply::decode(&reply.payload) != Some(wrap::Reply::Refused(expected)) {
        return Err(format!(
            "step={:?}-refusal observed=status:{:?},payload:{:?} needed={expected:?}",
            request.action, reply.status, reply.payload
        )
        .into());
    }
    Ok(())
}

/// The served catalogue names an item only inside a house, so its stored id is read here.
async fn carried_kit(clients: &SeamClients<'_>) -> TestResult<[u8; 16]> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let id: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_item_instances i
          WHERE i.lifecycle=1 AND i.definition_production_key=$2
            AND i.item_instance_id IN (
                SELECT item_instance_id FROM game_item_container_slots
                 WHERE character_id=encode($1,'hex')::uuid
                UNION
                SELECT item_instance_id FROM game_item_container_entries
                 WHERE character_id=encode($1,'hex')::uuid)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(format!("oteryn:item.tibia.i{}", full_row_a10::KIT))
    .fetch_one(&mut database)
    .await?;
    Ok(id.as_slice().try_into()?)
}

async fn relog(
    client: DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<DevClientSession> {
    let mut client = client;
    let (result, detail, _, _) = fixture_logout_retrying_busy(&mut client).await?;
    if result != Some(LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail}").into());
    }
    drop(client);
    connect_character(clients, tag, 0).await
}

async fn enter_house(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    // A new admission may already restore the saved house.
    if client
        .session_mut()
        .gated_snapshot(house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .is_none()
    {
        full_row_g07::enter_house(client, clients).await?;
    }
    Ok(())
}

async fn standing_oven(
    client: &mut DevClientSession,
    position: ActorPosition,
    oven: MapDefinition,
) -> TestResult<ItemHandle> {
    character_prep::await_state(client, "oven on its house tile", |client, _| {
        full_row_a10::furniture_at(client, position, oven)
    })
    .await
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let accounts = [required("NODE_BOOT_G01_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "I10.full",
        "settled G01 house, one oven construction kit and one sword",
        "the owner places the oven, hits it and packs it again",
    );
    full_row_g01::prepare_owned_house(clients).await?;
    full_row_g07::assign_fixture_scope(clients).await?;
    let client = connect_character(clients, 0xb0, 0).await?;
    character_prep::grant_items(&client, &[(WEAPON, 1), (full_row_a10::KIT, 1)]).await?;
    // Fixture items show in the next admission, not in the open session.
    let mut client = relog(client, clients, 0xb1).await?;
    let world = full_e2ef7::qualification_world(clients)?;

    if client
        .session_mut()
        .gated_snapshot(house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .is_none()
    {
        let before = client.inventory().cloned();
        let at = client.world_spatial().actor_position;
        let query = wrap::encode_catalogue_query(0).ok_or("furniture catalogue page")?;
        let reply = character_prep::command_unless_busy(
            &mut client,
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &query,
        )
        .await?;
        if wrap::Reply::decode(&reply.payload)
            != Some(wrap::Reply::Refused(wrap::Refusal::NotInHouse))
        {
            return Err(format!("step=outside-catalogue observed={reply:?}").into());
        }
        let kit = provisioning::item_reference(&provisioning::item_index()?, full_row_a10::KIT)?;
        let handle = full_row_e09::item(&client, kit)?.handle;
        // The real kit is refused for the place. As a wrap it names no furniture on the map.
        let item = carried_kit(clients).await?;
        for (action, refusal) in [
            (wrap::Action::Unwrap, wrap::Refusal::NotInHouse),
            (wrap::Action::Wrap, wrap::Refusal::Stale),
        ] {
            let request = wrap::Request {
                action,
                item,
                expected_revision: 0,
                acl_revision: 0,
                position: [at.x, at.y, i32::from(at.floor)],
            };
            refused(&mut client, request, Some(handle), refusal).await?;
        }
        if client.inventory() != before.as_ref() {
            return Err("step=outside-refusal observed=inventory-changed".into());
        }
        evidence("I10_CHECK outside-house-refused PASS");
    } else {
        return Err("step=admit observed=already-in-house needed=start-outside".into());
    }

    full_row_g07::enter_house(&mut client, clients).await?;
    let (item, position, oven, kit, before) =
        full_row_a10::install_oven(&mut client, world).await?;
    evidence("I10_CHECK kit-placed PASS");

    let handle = standing_oven(&mut client, position, oven).await?;
    let mut stale =
        full_row_a10::furniture_request(&mut client, wrap::Action::Wrap, None, Some(item)).await?;
    stale.expected_revision = stale
        .expected_revision
        .checked_add(1)
        .ok_or("oven revision overflow")?;
    refused(&mut client, stale, Some(handle), wrap::Refusal::Stale).await?;
    let weapon = provisioning::item_reference(&provisioning::item_index()?, WEAPON)?;
    let weapon = full_row_e09::item(&client, weapon)?.handle;
    let payload = item_use::use_with_payload(weapon, &Target::Item(handle))?;
    let hit = client.session_mut().world_context_use(&payload).await?;
    if let Ok(receipt) = client.session_mut().decode_use_receipt(&hit.payload)
        && receipt.disposition == world_object::UseDisposition::Committed
    {
        return Err(format!(
            "step=destroy observed={:?} needed=oven-has-no-remains",
            receipt.disposition
        )
        .into());
    }
    client.service_liveness(Duration::from_secs(1)).await?;
    standing_oven(&mut client, position, oven).await?;
    if full_row_e09::units(&client, kit) + 1 != before {
        return Err("step=stale-and-hit observed=construction-kit-count-changed".into());
    }
    evidence(&format!(
        "I10_CHECK stale-wrap-and-weapon-hit-refused PASS hit={hit:?}"
    ));

    let mut client = relog(client, clients, 0xb2).await?;
    enter_house(&mut client, clients).await?;
    let handle = standing_oven(&mut client, position, oven).await?;
    let request =
        full_row_a10::furniture_request(&mut client, wrap::Action::Wrap, None, Some(item)).await?;
    full_row_a10::furniture_commit(&mut client, request, handle, position).await?;
    character_prep::await_state(&mut client, "oven packed into its kit", |client, _| {
        (full_row_e09::units(client, kit) == before
            && full_row_a10::furniture_at(client, position, oven).is_none())
        .then_some(())
    })
    .await?;
    evidence("I10_CHECK placed-oven-durable-and-wrapped PASS");

    let mut client = relog(client, clients, 0xb3).await?;
    enter_house(&mut client, clients).await?;
    if full_row_e09::units(&client, kit) != before
        || full_row_a10::furniture_at(&mut client, position, oven).is_some()
    {
        return Err("step=fresh-admission observed=kit-or-tile-changed".into());
    }
    evidence("I10_CHECK packed-kit-durable PASS");
    let (result, detail, _, _) = fixture_logout_retrying_busy(&mut client).await?;
    if result != Some(LogoutResult::Accepted) {
        return Err(format!("step=final-logout observed={detail}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hit_uses_an_authored_destroy_weapon_on_furniture_without_remains() -> TestResult {
        let rules: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/houses/destroy-weapons.json"
        ))?;
        let weapons: Vec<u32> = serde_json::from_value(rules["destroy_weapons"].clone())?;
        let remains: Vec<[u32; 4]> = serde_json::from_value(rules["remains"].clone())?;
        assert!(weapons.contains(&WEAPON));
        assert!(remains.iter().all(|row| row[0] != full_row_a10::OVEN));
        assert_eq!(compact("a  b"), "a-b");
        Ok(())
    }
}
