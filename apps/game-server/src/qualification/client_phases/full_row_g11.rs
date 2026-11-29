//! G11 imbuement details query (capability 447, command 731).
//! Provision one imbuable weapon on the dedicated character, then query its
//! eligibility with the panel's wire command. Verify the echoed handle and
//! ordered, bounded quotes on both admissions and compare the quote lists.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::ItemHandle;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::imbuement_details as wire;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "imbuement-quotes-validated-and-durable".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G11.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G11_REFUSAL command={command} command_id={} server_sequence={} status={:?} payload_bytes={}",
            reply.command_id,
            reply.server_sequence,
            reply.status,
            reply.payload.len()
        ));
    }
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

const CAPABILITY: u32 = wire::CAPABILITY_IMBUEMENT_DETAILS_V1;

fn quotes_ok(quotes: &[wire::Quote]) -> bool {
    !quotes.is_empty()
        && quotes
            .windows(2)
            .all(|pair| (pair[0].family, pair[0].tier) < (pair[1].family, pair[1].tier))
        && quotes.iter().all(|quote| {
            quote.success_percent <= 100 && quote.materials.len() <= wire::MAX_MATERIALS
        })
}

const WEAPON: u32 = 3349;

fn carried(client: &DevClientSession, definition: u32) -> TestResult<Vec<(ItemHandle, u32)>> {
    let inventory = client.inventory().ok_or("missing carried inventory")?;
    Ok(inventory
        .entries
        .iter()
        .chain(inventory.main_backpack.iter())
        .chain(inventory.equipment.iter().map(|entry| &entry.item))
        .filter(|entry| entry.item_definition_ref.get() == definition)
        .map(|entry| (entry.handle, entry.count.get()))
        .collect())
}

fn expected_quotes() -> Vec<wire::Quote> {
    // Global crossbow families, account requirements, prices and cumulative materials:
    // https://www.tibiawiki.com.br/wiki/Crossbow
    // https://www.tibiawiki.com.br/wiki/Imbuing
    // Material item IDs translate the reference names into Oteryn's wire keys.
    let recipes = [
        (1, [(11444, 20), (10311, 25), (22728, 5)]),   // Strike
        (11, [(9685, 25), (9633, 15), (9663, 5)]),     // Vampirism
        (12, [(11492, 25), (20200, 25), (22730, 5)]),  // Void
        (16, [(11464, 25), (18994, 20), (10298, 10)]), // Precision
        (21, [(9636, 25), (5920, 5), (5954, 5)]),      // Scorch
        (22, [(9686, 25), (9640, 20), (21194, 2)]),    // Venom
        (23, [(9661, 25), (21801, 10), (9650, 5)]),    // Frost
        (24, [(18993, 25), (21975, 5), (23508, 1)]),   // Electrify
        (25, [(11484, 25), (9647, 20), (10420, 5)]),   // Reap
    ];
    recipes
        .into_iter()
        .flat_map(|(family, recipe)| {
            [(1, 7_500, false), (2, 60_000, true), (3, 250_000, true)]
                .into_iter()
                .map(move |(tier, gold, requires_premium)| wire::Quote {
                    family,
                    tier,
                    gold,
                    requires_premium,
                    recipe_available: true,
                    success_percent: 100,
                    materials: recipe[..usize::from(tier)]
                        .iter()
                        .map(|&(item_id, quantity)| wire::Material {
                            definition_key: format!("oteryn:item.tibia.i{item_id}"),
                            quantity,
                        })
                        .collect(),
                })
        })
        .collect()
}

async fn verify_unissued_handle(client: &mut DevClientSession) -> TestResult {
    let handle = ItemHandle::new(u64::MAX).ok_or("invalid control handle")?;
    let before = client
        .inventory()
        .ok_or("missing control inventory")?
        .clone();
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_IMBUEMENT_DETAILS,
        &wire::encode_query(handle),
    )
    .await?;
    if client.inventory() != Some(&before) {
        return Err("step=unissued-handle observed=inventory-changed".into());
    }
    if status == CommandStatus::Rejected
        && payload == [wire::ImbuementDetailsRefusal::UnknownItemHandle as u8]
    {
        return Ok(());
    }
    if status == CommandStatus::Rejected && payload.is_empty() {
        return Err("BLOCKER-SERVER step=unissued-handle observed=empty-Rejected needed=typed-unissued-item-refusal".into());
    }
    Err(format!(
        "step=unissued-handle observed={status:?}/{payload:?} needed=typed-unissued-item-refusal"
    )
    .into())
}

async fn quotes_for(
    client: &mut DevClientSession,
    definition: u32,
) -> TestResult<Vec<wire::Quote>> {
    let inventory_before = client.inventory().ok_or("missing query inventory")?.clone();
    let handles = carried(client, definition)?;
    let [(handle, 1)] = handles.as_slice() else {
        return Err("step=query needed=exactly-one-fixture-weapon".into());
    };
    let (status, payload) = send(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_IMBUEMENT_DETAILS,
        &wire::encode_query(*handle),
    )
    .await?;
    if status != CommandStatus::Accepted {
        return Err(format!("step=query observed={status:?} needed=Accepted").into());
    }
    let reply =
        wire::decode_reply(&payload).map_err(|error| format!("step=decode observed={error:?}"))?;
    if reply.item != *handle {
        return Err("step=query observed=reply-for-another-item".into());
    }
    if !quotes_ok(&reply.quotes) {
        return Err(format!("step=quotes observed=invalid:{:?}", reply.quotes).into());
    }
    if reply.quotes != expected_quotes() {
        return Err(format!(
            "step=quotes observed={:?} needed=exact-fixture-offers",
            reply.quotes
        )
        .into());
    }
    if client.inventory() != Some(&inventory_before) {
        return Err("step=query observed=inventory-changed".into());
    }
    Ok(reply.quotes)
}

struct DedicatedCharacter {
    accounts: [String; 1],
    characters: [[u8; 16]; 1],
}

async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
) -> TestResult<DedicatedCharacter> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid preparation account")?;
    if scope
        .accounts
        .iter()
        .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id))
    {
        return Err("preparation account overlaps a shared fixture".into());
    }
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid
           AND name='Imbuement Quote Player' LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [row] = rows.as_slice() else {
        return Err("preparation account must have exactly one character in this world".into());
    };
    Ok(DedicatedCharacter {
        accounts: [account],
        characters: [row.as_slice().try_into()?],
    })
}

async fn grant_item(
    client: &oteryn_dev_client::DevClientSession,
    id: u32,
    count: u32,
) -> TestResult {
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        format!("item-{id}-{count}"),
    )
    .await
    .map_err(|error| format!("backpack grant for item {id} x{count}: {error}"))?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct CrossbowCustody {
    item: String,
    owner: String,
    parent: String,
    position: String,
    quantity: i64,
}

async fn crossbow_custody(clients: &SeamClients<'_>) -> TestResult<CrossbowCustody> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let owner = uuid_text(&clients.characters[0]);
    let rows = sqlx::query_as::<_, CrossbowCustody>(
        "SELECT i.item_instance_id::text AS item, e.character_id::text AS owner,
                e.parent_item_instance_id::text AS parent,
                e.placement_ordinal::text AS position, i.quantity
         FROM game_item_instances i
         JOIN game_item_container_entries e USING (item_instance_id, world_id)
         WHERE e.character_id=$1::uuid AND i.world_id=$2::uuid AND i.lifecycle=1
           AND i.definition_production_key='oteryn:item.tibia.i3349'",
    )
    .bind(&owner)
    .bind(uuid_text(&clients.world))
    .fetch_all(&mut database)
    .await?;
    let [custody]: [CrossbowCustody; 1] = rows.try_into().map_err(|rows: Vec<_>| {
        format!(
            "step=custody needed=one-durable-crossbow observed={}",
            rows.len()
        )
    })?;
    if custody.owner != owner || custody.quantity != 1 {
        return Err(format!("step=custody observed={custody:?}").into());
    }
    Ok(custody)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let identity = dedicated_character(clients, "NODE_BOOT_G11_ACCOUNT").await?;
    let clients = &SeamClients {
        accounts: &identity.accounts,
        characters: &identity.characters,
        ..*clients
    };
    let definition = provisioning::item_reference(&provisioning::item_index()?, WEAPON)?.get();
    let mut client = connect_character(clients, 0x6f, 0).await?;
    if !carried(&client, definition)?.is_empty() {
        return Err("step=fixture observed=weapon-already-present".into());
    }
    if client.inventory().and_then(|view| view.main_backpack.as_ref()).is_none() {
        return Err("step=fixture observed=missing-starter-backpack".into());
    }
    evidence("G11_CHECK step=prestate fixture_weapon_count=0 backpack=present");
    evidence(&format!(
        "FIXTURE row=G11 item={WEAPON} quantity=1 session={:?}",
        client.join_snapshot().game_session_id
    ));
    grant_item(&client, WEAPON, 1).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    let mut client = connect_character(clients, 0x70, 0).await?;
    let custody = crossbow_custody(clients).await?;
    let inventory = full_row_p18::durable_inventory(
        client
            .inventory()
            .ok_or("missing initial inventory")?
            .clone(),
    );
    let outcome = verdict::observe(quotes_for(&mut client, definition)).await;
    let closed = verdict::observe(harness_support::asserted_logout(&mut client, clients.url)).await;
    let quotes = outcome?;
    closed?;
    evidence(&format!(
        "G11_CHECK step=initial fixture_weapon_count=1 quotes={}",
        quotes.len()
    ));
    drop(client);

    let mut fresh = connect_character(clients, 0x71, 0).await?;
    let fresh_inventory = full_row_p18::durable_inventory(
        fresh.inventory().ok_or("missing relog inventory")?.clone(),
    );
    if fresh_inventory != inventory || crossbow_custody(clients).await? != custody {
        return Err("step=relog observed=inventory-or-crossbow-custody-changed".into());
    }
    let checked = verdict::observe(quotes_for(&mut fresh, definition)).await;
    let refusal = if checked.is_ok() {
        Some(verdict::observe(verify_unissued_handle(&mut fresh)).await)
    } else {
        None
    };
    let closed = verdict::observe(harness_support::asserted_logout(&mut fresh, clients.url)).await;
    if checked? != quotes {
        return Err("step=relog needed=quotes-unchanged-after-fresh-admission".into());
    }
    closed?;
    evidence(&format!(
        "G11_CHECK step=relog fixture_weapon_count=1 quotes={}",
        quotes.len()
    ));
    refusal.ok_or("unissued-handle check omitted")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn quotes_must_be_ordered_and_bounded() {
        let quote = |family, tier, success_percent| wire::Quote {
            family,
            tier,
            gold: 1,
            requires_premium: false,
            recipe_available: true,
            success_percent,
            materials: Vec::new(),
        };
        assert!(quotes_ok(&[
            quote(1, 1, 90),
            quote(1, 2, 60),
            quote(2, 1, 100)
        ]));
        assert!(!quotes_ok(&[]));
        assert!(!quotes_ok(&[quote(1, 2, 90), quote(1, 1, 90)]));
        assert!(!quotes_ok(&[quote(1, 1, 101)]));
    }
}
