//! P18 Exaltation Forge full-row journey.
//!
//! Concrete player scenario, derived from the P18 audit/matrix row and the
//! native item-Forge owner (`gameplay_transport/item_forge.rs` and
//! `durability/item_forge_live`):
//! 1. Admit the provisioned node-boot character and retain its complete native
//!    inventory snapshot; this is the only source of session item handles.
//! 2. Send HISTORY and require an accepted JSON history result.
//! 3. Beside an authored Exaltation Forge, with declared seeded items, gold, dust, cores and
//!    slivers, send FUSION with two class-one daggers and require an applied
//!    tier/custody/resource delta.
//! 4. Send TRANSFER, CONVERGENCE_FUSION, and CONVERGENCE_TRANSFER in the same
//!    way, checking every reply and the inventory delta after each.
//! 5. Send DUST_TO_SLIVERS, SLIVERS_TO_CORES, and DUST_LIMIT; require their
//!    resource result.
//! 6. Query HISTORY again and require the server to describe every applied
//!    operation (an all-refused run must remain an empty history).
//! 7. Log out normally, make a fresh admission, and re-check the complete
//!    inventory plus HISTORY so durable tiers, resources, and receipts cannot
//!    disappear or be duplicated.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::forge_preview as preview;
use oteryn_protocol_oteryn::item_forge::{
    CAPABILITY_ITEM_FORGE_V1, COMMAND_TYPE_ITEM_FORGE, Operation, Request,
};
use std::num::NonZeroU64;

#[derive(Debug)]
struct Observation {
    operation: Operation,
    status: CommandStatus,
    body: serde_json::Value,
    raw: Vec<u8>,
    changed: bool,
}

impl Observation {
    /// A dust-limit receipt has no `applied` field; its `succeeded` field says that it was raised.
    fn applied(&self) -> bool {
        self.body["applied"] == true
            || self.operation == Operation::DustLimit && self.body["succeeded"] == true
    }
}

fn occurrence(session: oteryn_protocol_oteryn::GameSessionId, ordinal: u8) -> [u8; 16] {
    use sha2::Digest;
    let digest = sha2::Sha256::new()
        .chain_update(b"E2E-P18/occurrence")
        .chain_update(session.as_bytes())
        .chain_update([ordinal])
        .finalize();
    let mut value = [0; 16];
    value.copy_from_slice(&digest[..16]);
    value[6] = (value[6] & 15) | 0x70;
    value[8] = (value[8] & 63) | 0x80;
    value
}

const DAGGER: u32 = 3267;
/// Class two footwear: the receiver, and the donor that is seeded with tier two.
const TRANSFER_RECEIVER: u32 = 3079;
const TRANSFER_DONOR: u32 = 10386;
/// Class four footwear: two to fuse and one receiver, and the donor that is seeded with tier one.
const CONVERGENCE_ITEM: u32 = 3553;
const CONVERGENCE_DONOR: u32 = 37610;
const SLIVER: u32 = 37109;
const CORE: u32 = 37110;
/// 125,025,000 gold pays the four operations of `content/items/forge-prices.json`.
const GOLD: i64 = 130_000_000;
/// 610 dust pays all seven operations at this limit. A limit is 100 plus a multiple of 20.
const DUST: i16 = 800;

/// Item handles are issued by each session. Compare the complete carried view
/// after removing only those handle values.
pub(super) fn durable_inventory(
    mut inventory: oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> oteryn_protocol_oteryn::item_view::CharacterInventory {
    for item in inventory
        .entries
        .iter_mut()
        .chain(&mut inventory.main_backpack)
        .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
    {
        item.handle = NonZeroU64::MIN;
    }
    inventory
}

async fn command(
    client: &mut DevClientSession,
    operation: Operation,
    occurrence: [u8; 16],
    pair: Option<(NonZeroU64, NonZeroU64)>,
    history_limit: u8,
) -> TestResult<Observation> {
    let before = client
        .inventory()
        .cloned()
        .ok_or("inventory frame missing")?;
    let payload = Request {
        operation,
        occurrence,
        first_item: pair.map(|value| value.0),
        second_item: pair.map(|value| value.1),
        boost: false,
        protect: false,
        history_limit,
    }
    .encode()
    .ok_or("P18 request was not canonical")?;
    let reply = client
        .session_mut()
        .settled_reply(CAPABILITY_ITEM_FORGE_V1, COMMAND_TYPE_ITEM_FORGE, &payload)
        .await?;
    let body: serde_json::Value =
        serde_json::from_slice(&reply.payload).unwrap_or(serde_json::Value::Null);
    if body["applied"] == true && operation.changes_inventory() {
        character_prep::await_state(client, "Forge inventory delta", |client, _| {
            (client.inventory() != Some(&before)).then_some(())
        })
        .await?;
    }
    // Past the Forge action delay of 490 ms.
    client.service_liveness(Duration::from_millis(600)).await?;
    Ok(Observation {
        operation,
        status: reply.status,
        body,
        raw: reply.payload,
        changed: client.inventory() != Some(&before),
    })
}

fn validate(observation: &Observation) -> TestResult<bool> {
    if observation.status != CommandStatus::Accepted || !observation.body.is_object() {
        return Err(format!(
            "step-{:?} observed status={:?} payload={} raw={:?}",
            observation.operation, observation.status, observation.body, observation.raw
        )
        .into());
    }
    let applied = observation.applied();
    if applied != observation.changed && observation.operation.changes_inventory() {
        return Err(format!(
            "step-{:?} reply/delta mismatch applied={applied} inventory_changed={}",
            observation.operation, observation.changed
        )
        .into());
    }
    if !applied
        && (observation.body["reason"].as_str().is_none() || observation.changed)
        && observation.operation != Operation::QueryHistory
    {
        return Err(format!(
            "step-{:?} refusal lacked reason or changed inventory: {}",
            observation.operation, observation.body
        )
        .into());
    }
    Ok(applied)
}

fn validate_history(step: &str, observation: &Observation, applied: &[&Observation]) -> TestResult {
    if observation.status != CommandStatus::Accepted {
        return Err(format!(
            "{step} HISTORY observed status={:?} payload={}",
            observation.status, observation.body
        )
        .into());
    }
    let entries = observation.body.as_array().ok_or_else(|| {
        format!(
            "{step} HISTORY payload was not an array: {}",
            observation.body
        )
    })?;
    if entries.len() != applied.len() {
        return Err(format!(
            "{step} HISTORY receipt count mismatch expected={} observed={} payload={}",
            applied.len(),
            entries.len(),
            observation.body
        )
        .into());
    }
    for (entry, expected) in entries.iter().zip(applied.iter().rev()) {
        if entry["receipt"] != expected.body {
            return Err(format!(
                "{step} HISTORY receipt mismatch for {:?}: observed={} expected={}",
                expected.operation, entry, expected.body
            )
            .into());
        }
    }
    Ok(())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step-7 ordinary logout refused".into());
    }
    Ok(())
}

/// The outer map items the server accepts as an Exaltation Forge.
fn forge_pieces(bytes: &[u8]) -> TestResult<Vec<TilePos>> {
    use oteryn_protocol_oteryn::forge_world_open::FORGE_ITEM_TYPE_IDS;
    let mut pieces = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            if tile
                .items
                .iter()
                .filter(|item| item.depth == 0)
                .any(|item| {
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                        .is_some_and(|appearance| FORGE_ITEM_TYPE_IDS.contains(&appearance))
                })
            {
                pieces.push(TilePos {
                    x: tile.x,
                    y: tile.y,
                    floor: sector.floor,
                });
            }
        }
        Ok(())
    })?;
    Ok(pieces)
}

/// Start the released character's dust chain with one gain of [`DUST`].
async fn seed_dust(clients: &SeamClients<'_>) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH entry AS (
           INSERT INTO game_character_forge_dust_entries
             (entry_id, character_id, kind, cause, cause_occurrence_id, transaction_id, amount,
              lost_amount, balance_before, balance_after, dust_limit_before, dust_limit_after)
           VALUES (uuidv7(), encode($1,'hex')::uuid, 'GAIN', 'creature_kill', uuidv7(), uuidv7(),
                   $2, 0, 0, $2, $2, $2)
           RETURNING entry_id, character_id
         )
         INSERT INTO game_character_forge_dust (character_id, balance, dust_limit, last_entry_id)
         SELECT character_id, $2, $2, entry_id FROM entry",
    )
    .bind(clients.characters[1].as_slice())
    .bind(DUST)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn prepare(clients: &SeamClients<'_>, world: &BundleWorld, bytes: &[u8]) -> TestResult {
    character_prep::declare_seeded(
        "P18.full",
        "level 100 Knight beside a Forge with items, tiers, gold, dust, cores and slivers",
        "seven Forge operations cost more than any row budget can earn",
    );
    character_prep::prepare_build(clients, 1, 100, "explorer").await?;
    let mut client = connect_world(clients, 0xd8).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let mut items = [
        (DAGGER, 2),
        (TRANSFER_RECEIVER, 1),
        (TRANSFER_DONOR, 1),
        (CONVERGENCE_ITEM, 3),
        (CONVERGENCE_DONOR, 1),
        (SLIVER, 50),
        (CORE, 10),
    ];
    items.sort_unstable();
    character_prep::grant_items(&client, &items).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    character_prep::seed_released_tier(clients, 1, &[TRANSFER_DONOR], 2).await?;
    character_prep::seed_released_tier(clients, 1, &[CONVERGENCE_DONOR], 1).await?;
    seed_dust(clients).await?;
    full_row_e06::deposit_bank_gold(clients, 1, "P18", GOLD).await?;
    let (_, beside) = client_row_m05::nearest_public_door(
        world,
        from,
        forge_pieces(bytes)?.into_iter(),
        |piece| *piece,
    )
    .ok_or("P18 no public tile beside an authored Forge")?;
    character_prep::place_released_character(
        clients,
        1,
        "P18.full",
        beside,
        "the row proves the Forge, not the way to it",
    )
    .await
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P18_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    prepare(clients, world, &bytes).await?;
    let mut client = connect_world(clients, 0xd8).await?;
    let session = client.join_snapshot().game_session_id;
    let first_history = command(&mut client, Operation::QueryHistory, [0; 16], None, 50).await?;
    validate_history("step-2", &first_history, &[])?;

    let pair_ref = provisioning::item_reference(&provisioning::item_index()?, DAGGER)?;

    let mut applied = Vec::new();
    let operations = [
        Operation::Fusion,
        Operation::Transfer,
        Operation::ConvergenceFusion,
        Operation::ConvergenceTransfer,
        Operation::DustToSlivers,
        Operation::SliversToCores,
        Operation::DustLimit,
    ];
    let mut observations = Vec::new();
    let mut missing_pairs = Vec::new();
    for (index, operation) in operations.into_iter().enumerate() {
        let pair = if operation.requires_pair() {
            let preferred = (operation == Operation::Fusion).then_some(pair_ref.get());
            let Some(pair) = quoted_pair(&mut client, operation, preferred).await? else {
                missing_pairs.push(operation);
                continue;
            };
            Some(pair)
        } else {
            None
        };
        let prior_chests = if operation == Operation::Fusion {
            fusion_chests(&client)?
        } else {
            Vec::new()
        };
        let observed = command(
            &mut client,
            operation,
            occurrence(session, u8::try_from(index + 1)?),
            pair,
            0,
        )
        .await?;
        if validate(&observed)? {
            if operation == Operation::Fusion && observed.body["succeeded"] == true {
                inspect_fused_tier(&mut client, pair_ref, &prior_chests).await?;
            }
            applied.push(operation);
        }
        observations.push(observed);
    }
    let history = command(&mut client, Operation::QueryHistory, [0; 16], None, 50).await?;
    let applied_observations = observations
        .iter()
        .filter(|observation| observation.applied())
        .collect::<Vec<_>>();
    validate_history("step-6", &history, &applied_observations)?;
    let retained = client
        .inventory()
        .cloned()
        .ok_or("step-6 inventory absent")?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xd9).await?;
    if fresh.join_snapshot().game_session_id == session
        || fresh.inventory().cloned().map(durable_inventory) != Some(durable_inventory(retained))
    {
        return Err("step-7 fresh admission session/inventory durability mismatch".into());
    }
    let fresh_history = command(&mut fresh, Operation::QueryHistory, [0; 16], None, 50).await?;
    logout(&mut fresh).await?;
    validate_history("step-7", &fresh_history, &applied_observations)?;
    if fresh_history.body != history.body {
        return Err(format!("step-7 fresh HISTORY mismatch: {fresh_history:?}").into());
    }
    if applied.len() != 7 {
        let refused = observations
            .iter()
            .filter(|value| !value.applied())
            .map(|value| format!("{:?}:{}", value.operation, value.body["reason"]))
            .collect::<Vec<_>>()
            .join(",");
        return Err(format!(
            "steps-3-5 missing-valid-carried-pair={missing_pairs:?} mechanic-refusals=[{refused}]; need=served-pair-quote-and-ordinary-forge-resources; pair-source:crates/gameplay/items/src/forge.rs:103; dust-source:crates/gameplay/domain/src/domain/forge_creature.rs:93"
        )
        .into());
    }
    Ok(())
}

fn fusion_chests(client: &DevClientSession) -> TestResult<Vec<NonZeroU64>> {
    // content/items/custody.json identifies the Exaltation Chest.
    let chest = provisioning::item_reference(&provisioning::item_index()?, 37561)?;
    Ok(client.inventory().ok_or("forge chest inventory absent")?.entries.iter()
        .filter(|item| item.item_definition_ref == chest)
        .map(|item| item.handle).collect())
}

async fn inspect_fused_tier(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    prior_chests: &[NonZeroU64],
) -> TestResult {
    let mut chests = fusion_chests(client)?.into_iter().filter(|handle| !prior_chests.contains(handle));
    let chest = chests.next().ok_or("successful fusion did not publish a new chest")?;
    if chests.next().is_some() {
        return Err("successful fusion published more than one chest".into());
    }
    let view = full_e2ef3::e2ei_a::open_container(client, chest).await?;
    // The Forge places the target in durable ordinal 1 and any retained donor in
    // ordinal 2. Container views show newest first. This tier-zero class-one pair
    // always upgrades the target to tier 1 on success, regardless of the bonus.
    let target = view.entries.last().copied().ok_or("fusion chest has no target")?;
    if target.item_definition_ref != definition || target.count.get() != 1 {
        return Err(format!("fusion chest target was {target:?}, expected one {definition}").into());
    }
    use oteryn_protocol_oteryn::inspection as wire;
    let payload = wire::encode_request(wire::Request::Item(target.handle))
        .map_err(|error| format!("fused target inspection: {error:?}"))?;
    // Status 2 is a view that changed while it was read: the player looks again.
    let mut looks = 1;
    let (result, observed) = loop {
        let result = character_prep::command_unless_busy(client, wire::CAPABILITY_INSPECTION_V1, wire::COMMAND_TYPE_INSPECTION, &payload).await?;
        let observed = wire::decode_reply(&result.payload).map_err(|error| format!("{error:?}"))?;
        if observed.status != 2 || looks == 5 {
            break (result, observed);
        }
        looks += 1;
        client.service_liveness(Duration::from_millis(500)).await?;
    };
    let [inspected] = observed.items.as_slice() else {
        return Err(format!("expected one fused target inspection, observed {observed:?}").into());
    };
    if result.status != CommandStatus::Accepted || observed.status != 1
        || inspected.definition_ref != definition.get() || inspected.count != 1
    {
        return Err(format!("fused target inspection mismatch: {result:?}/{observed:?}").into());
    }
    if inspected.tier != 1 {
        return Err(format!("fused target expected tier 1, observed {}", inspected.tier).into());
    }
    Ok(())
}

fn eligible_pair(operation: Operation, first: &preview::Item, second: &preview::Item) -> bool {
    if first.handle == second.handle
        || first.classification == 0
        || first.classification != second.classification
        || first.container
        || second.container
    {
        return false;
    }
    match operation {
        Operation::Fusion => {
            first.definition_ref == second.definition_ref
                && first.tier == second.tier
                && first.tier == 0
                && first.tier < first.maximum_tier
        }
        Operation::ConvergenceFusion => {
            first.classification == 4
                && first.tier == second.tier
                && first.tier < first.maximum_tier
        }
        Operation::Transfer => {
            first.tier == 0 && second.tier >= 2 && second.tier - 1 <= first.maximum_tier
        }
        Operation::ConvergenceTransfer => {
            first.classification == 4
                && first.tier == 0
                && second.tier > 0
                && second.tier <= first.maximum_tier
        }
        _ => false,
    }
}

async fn preview(
    client: &mut DevClientSession,
    selection: preview::Selection,
) -> TestResult<preview::Payload> {
    let request = preview::Request {
        nonce: 1,
        selection,
    };
    let bytes = request
        .encode()
        .ok_or("step=forge-preview invalid request")?;
    let reply = client
        .session_mut()
        .settled_reply(
            preview::CAPABILITY_FORGE_PREVIEW_V1,
            preview::COMMAND_TYPE_FORGE_PREVIEW,
            &bytes,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step=forge-preview selection={selection:?} status={:?}",
            reply.status
        )
        .into());
    }
    let reply = preview::Reply::decode(&reply.payload).ok_or("step=forge-preview invalid reply")?;
    if reply.nonce != request.nonce {
        return Err("step=forge-preview mismatched nonce".into());
    }
    Ok(reply.payload)
}

async fn quoted_pair(
    client: &mut DevClientSession,
    operation: Operation,
    definition: Option<u32>,
) -> TestResult<Option<(NonZeroU64, NonZeroU64)>> {
    let mut items = Vec::new();
    let mut after = 0;
    loop {
        let preview::Payload::Page(page) =
            preview(client, preview::Selection::Browse { after }).await?
        else {
            return Err("step=forge-preview need=carried-item-page".into());
        };
        if page.after != after || items.len() + page.items.len() > 512 {
            return Err("step=forge-preview invalid page or inventory bound exceeded".into());
        }
        items.extend(page.items);
        match page.next {
            None => break,
            Some(next) if next > after => after = next,
            _ => return Err("step=forge-preview cursor did not advance".into()),
        }
    }
    for first in items
        .iter()
        .filter(|item| definition.is_none_or(|id| item.definition_ref == id))
    {
        for second in items
            .iter()
            .filter(|second| eligible_pair(operation, first, second))
        {
            let selection = preview::Selection::Pair {
                operation,
                first: first.handle,
                second: second.handle,
                boost: false,
                protect: false,
            };
            match preview(client, selection).await? {
                preview::Payload::Quote(quote) if quote.selection == selection => {
                    return Ok(Some((first.handle, second.handle)));
                }
                preview::Payload::Refused => {}
                _ => return Err("step=forge-preview mismatched pair quote".into()),
            }
        }
    }
    Ok(None)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("P18 journey timeout after real native commands".into()),
    };
    match result {
        Ok(()) => evidence(&format!(
            "e2e_all scenario=P18.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Err(error) => {
            evidence(&format!("P18_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=P18.full status=FAIL seconds={:.3} evidence={}",
                started.elapsed().as_secs_f64(),
                error
                    .to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("_")
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn forge_pair_prerequisites_follow_the_selected_operation() -> TestResult {
        use oteryn_protocol_oteryn::forge_preview::Item;
        let first = Item {
            handle: NonZeroU64::MIN,
            definition_ref: 1,
            appearance: 1,
            name: "dagger".into(),
            classification: 1,
            tier: 0,
            maximum_tier: 1,
            container: false,
        };
        let mut second = Item {
            handle: NonZeroU64::new(2).ok_or("second handle")?,
            ..first.clone()
        };
        assert!(!eligible_pair(Operation::Fusion, &first, &first));
        assert!(eligible_pair(Operation::Fusion, &first, &second));
        second.tier = 1;
        assert!(!eligible_pair(Operation::Transfer, &first, &second));
        let first = Item {
            classification: 4,
            maximum_tier: 10,
            ..first
        };
        second.classification = 4;
        second.maximum_tier = 10;
        assert!(!eligible_pair(
            Operation::ConvergenceFusion,
            &first,
            &second
        ));
        assert!(eligible_pair(
            Operation::ConvergenceTransfer,
            &first,
            &second
        ));
        second.tier = 2;
        assert!(eligible_pair(Operation::Transfer, &first, &second));
        Ok(())
    }

    use super::*;

    #[test]
    fn occurrences_are_v7_session_scoped() -> TestResult {
        let mut first_id = [1; 16];
        first_id[6] = 0x71;
        first_id[8] = 0x81;
        let mut second_id = [2; 16];
        second_id[6] = 0x72;
        second_id[8] = 0x82;
        let first = oteryn_protocol_oteryn::GameSessionId::decode(&first_id)?;
        let second = oteryn_protocol_oteryn::GameSessionId::decode(&second_id)?;
        assert_eq!(occurrence(first, 1), occurrence(first, 1));
        assert_ne!(occurrence(first, 1), occurrence(first, 2));
        assert_ne!(occurrence(first, 1), occurrence(second, 1));
        oteryn_protocol_oteryn::GameSessionId::decode(&occurrence(first, 1))?;
        Ok(())
    }
}
