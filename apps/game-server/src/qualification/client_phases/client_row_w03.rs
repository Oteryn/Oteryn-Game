//! W03 client replay capture: the real BOSS_REWARD_OPEN chest reply, the BROWSE refusal for an
//! unknown death and the COLLECT_ALL reply away from a reward chest. The consumers are
//! `apply_result` in `crates/client-ui/src/features/0117-boss-encounter/protocol.rs` (chest) and
//! `crates/client-ui/src/features/0224-boss-rewards/protocol.rs` (browse and collect).
use super::*;
use oteryn_dev_client::client_runtime::{boss_encounter, boss_rewards};
use oteryn_protocol_oteryn::boss_rewards::{BrowseRequest, CollectAllRequest};
use sha2::{Digest, Sha256};

// Tibia Fandom, Reward Container §Notes: seven days from creation.
pub(super) const REWARD_LIFETIME_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

const UNKNOWN_DEATH: [u8; 16] = [0x57; 16];

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;

    let root = required("E2E_ALL_CAPTURE_DIR")?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join(name))?;
    file.write_all(bytes)?;
    Ok(())
}

fn capture_exchange(from: usize, id: u64, sequence: u64) -> TestResult<(Vec<u8>, Vec<u8>)> {
    use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

    oteryn_dev_client::native_session::QUALIFICATION_WIRE.try_with(|wire| {
        let mut request = None;
        let mut reply = None;
        for (outgoing, bytes) in wire
            .borrow()
            .get(from..)
            .ok_or("W03 transcript was replaced")?
        {
            let body = if *outgoing {
                bytes.as_slice()
            } else {
                &bytes[4..]
            };
            let envelope = decode_wire_envelope(body)?;
            if *outgoing
                && envelope
                    .client_command(envelope.connection_generation())?
                    .command_id
                    == id
            {
                if request.replace(body.to_vec()).is_some() {
                    return Err("W03 duplicate captured request".into());
                }
            } else if !*outgoing
                && envelope.message_type() == MessageType::CommandResult
                && decode_command_result(envelope.payload())?.command_id == id
            {
                if envelope.server_sequence() != sequence || reply.replace(body.to_vec()).is_some()
                {
                    return Err("W03 unbound or duplicate captured reply".into());
                }
            }
        }
        Ok((
            request.ok_or("W03 capture omitted request")?,
            reply.ok_or("W03 capture omitted reply")?,
        ))
    })?
}

fn capture_admission() -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};

    oteryn_dev_client::native_session::QUALIFICATION_WIRE.try_with(|wire| {
        let mut admission = None;
        for (outgoing, frame) in wire.borrow().iter() {
            if !outgoing
                && decode_wire_envelope(&frame[4..])?.message_type() == MessageType::ServerAccepted
                && admission.replace(frame[4..].to_vec()).is_some()
            {
                return Err("W03 duplicate admission frame".into());
            }
        }
        admission.ok_or_else(|| "W03 missing admission frame".into())
    })?
}

pub(super) fn wire_cursor() -> TestResult<usize> {
    Ok(oteryn_dev_client::native_session::QUALIFICATION_WIRE
        .try_with(|wire| wire.borrow().len())?)
}

pub(super) fn assert_item_publications(from: usize, after_collect: Option<u64>) -> TestResult {
    use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
    };
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};

    oteryn_dev_client::native_session::QUALIFICATION_WIRE.try_with(|wire| {
        let wire = wire.borrow();
        let mut inventory = None;
        for (outgoing, frame) in wire.get(from..).ok_or("W03 transcript was replaced")? {
            if *outgoing {
                continue;
            }
            let envelope = decode_wire_envelope(&frame[4..])?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload())?;
            let sequence = envelope.server_sequence();
            match delta.domain_id {
                STATE_DOMAIN_CHARACTER_INVENTORY
                    if after_collect.and_then(|command| command.checked_add(1))
                        == Some(sequence)
                        && inventory.is_none() =>
                {
                    inventory = Some(sequence)
                }
                STATE_DOMAIN_CHARACTER_INVENTORY
                | STATE_DOMAIN_OPEN_CONTAINER
                | STATE_DOMAIN_CONTAINER_VIEWS => {
                    return Err(format!(
                        "W03 unexpected item publication domain={} sequence={sequence}",
                        delta.domain_id
                    )
                    .into());
                }
                _ => {}
            }
        }
        if after_collect.is_some() != inventory.is_some() {
            return Err("W03 missing item publication for committed collection".into());
        }
        Ok(())
    })?
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn same_inventory_contents(
    before: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    after: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> bool {
    use oteryn_protocol_oteryn::item_view::ItemEntry;

    // Handles address a session view. Compare the item facts that survive admission.
    let item = |entry: &ItemEntry| {
        (
            entry.item_definition_ref,
            entry.count,
            entry.sub_type,
            entry.appearance_id,
        )
    };
    before.main_backpack.as_ref().map(item) == after.main_backpack.as_ref().map(item)
        && before
            .entries
            .iter()
            .map(item)
            .eq(after.entries.iter().map(item))
        && before
            .equipment
            .iter()
            .map(|entry| (entry.slot, item(&entry.item)))
            .eq(after
                .equipment
                .iter()
                .map(|entry| (entry.slot, item(&entry.item))))
}

pub(super) async fn durable_items(
    database: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<Vec<(String, String)>> {
    // Include the slot/link rows as well as instance facts. Quantity-only
    // readback would miss removals, replacements and moves inside backpacks.
    let mut rows: Vec<(String, String)> = sqlx::query_as(
        "WITH RECURSIVE
         backpack AS (SELECT * FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid),
         equipment AS (SELECT * FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid),
         entries AS (SELECT * FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid),
         carried(item_instance_id) AS (
             (SELECT item_instance_id FROM backpack UNION SELECT item_instance_id FROM equipment
              UNION SELECT item_instance_id FROM entries)
             UNION
             SELECT n.item_instance_id FROM game_item_nested_entries n
             JOIN carried c ON c.item_instance_id=n.parent_item_instance_id
         )
         SELECT 'backpack', to_jsonb(s)::text FROM backpack s
         UNION ALL SELECT 'equipment', to_jsonb(s)::text FROM equipment s
         UNION ALL SELECT 'entry', to_jsonb(p)::text FROM entries p
         UNION ALL SELECT 'nested', to_jsonb(p)::text FROM game_item_nested_entries p
         JOIN carried c USING(item_instance_id)
         UNION ALL SELECT 'instance', to_jsonb(i)::text FROM game_item_instances i
         JOIN carried c USING(item_instance_id)",
    ).bind(character).fetch_all(database).await?;
    rows.sort_unstable();
    Ok(rows)
}

pub(super) async fn assert_collection_custody(
    database: &mut sqlx::PgConnection,
    character: &[u8],
    session: &[u8],
    command: u64,
    death: &[u8; 16],
    placement: u64,
    expected: &[oteryn_protocol_oteryn::boss_rewards::RewardRow],
) -> TestResult {
    let committed: Vec<(Vec<u8>, i32, i64, bool)> = sqlx::query_as(
        "SELECT uuid_send(c.death_id), c.item_ordinal, i.quantity,
                COALESCE(c.command_id::text=$2 AND c.character_id=encode($3,'hex')::uuid
                AND r.status=0 AND r.source_placement=$4
                AND p.character_id=c.character_id AND p.world_id=c.world_id
                AND i.lifecycle=1 AND e.collected_transaction_id=c.transaction_id
                AND NOT e.expired AND i.definition_production_key=e.definition_production_key
                AND i.definition_revision_ref=e.definition_revision_ref
                AND i.definition_family=e.definition_family
                AND p.parent_item_instance_id=c.parent_item_instance_id
                AND p.placement_ordinal=c.placement_ordinal
                AND p.placed_transaction_id=c.transaction_id, false)
         FROM game_boss_reward_item_collections c
         LEFT JOIN game_boss_reward_collection_receipts r USING(game_session_id,command_id)
         LEFT JOIN game_boss_reward_items e ON (e.character_id,e.world_id,e.death_id,e.item_ordinal)
            =(c.character_id,c.world_id,c.death_id,c.item_ordinal)
         LEFT JOIN game_item_instances i ON i.item_instance_id=c.item_instance_id
         LEFT JOIN game_item_container_entries p ON p.item_instance_id=c.item_instance_id
         WHERE c.game_session_id=encode($1,'hex')::uuid
         ORDER BY c.item_ordinal",
    )
    .bind(session)
    .bind(command.to_string())
    .bind(character)
    .bind(format!("oteryn:reward-chest.{placement}"))
    .fetch_all(database)
    .await?;
    if !committed
        .iter()
        .map(|(death, ordinal, quantity, valid)| (death.as_slice(), *ordinal, *quantity, *valid))
        .eq(expected.iter().map(|row| {
            (
                death.as_slice(),
                i32::from(row.ordinal),
                i64::from(row.quantity),
                true,
            )
        }))
    {
        return Err(
            format!("W03 collection custody disagrees with browsed items: {committed:?}").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = super::full_row_w03::connect_at_boss_approach(clients, 1, 0x06).await?;
    let prior = super::full_row_w03::open(&mut client).await?;
    super::full_row_w02::defeat_faceless_bane(&mut client, clients, true).await?;
    let session = client.join_snapshot().game_session_id;
    let returned_scope = client
        .session_mut()
        .activity_scope()
        .ok_or("W03 boss return omitted the validated channel scope")?;
    if returned_scope.session != *session.as_bytes() {
        return Err("W03 boss return scope does not belong to the reward session".into());
    }
    let return_generation = returned_scope.connection_generation;
    let next_command = client.session_mut().next_command_id();
    let return_sequence = client.last_server_sequence();
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("initial inventory missing")?;
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let character = &clients.characters[1];
    let durable_before = durable_items(&mut database, character).await?;
    let refusal_wire = wire_cursor()?;
    let open = client
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &boss_encounter::encode_reward_chest_query(None)
                .map_err(|error| format!("reward OPEN encode: {error:?}"))?,
        )
        .await?;
    if open.status != CommandStatus::Accepted {
        return Err(format!("reward OPEN status={:?}", open.status).into());
    }
    let chest = boss_encounter::decode_rewards(&open.payload).ok_or("chest reply malformed")?;
    let earned = chest
        .entries
        .iter()
        .find(|entry| {
            entry.boss_key == super::full_row_w02::BOSS
                && entry.item_count > 0
                && entry.minted_at_unix_ms >= prior.now
                && entry.expires_at_unix_ms > chest.now
                && entry
                    .expires_at_unix_ms
                    .checked_sub(entry.minted_at_unix_ms)
                    == Some(REWARD_LIFETIME_MS)
                && !prior
                    .entries
                    .iter()
                    .any(|previous| previous.death == entry.death)
        })
        .ok_or("W03.client OPEN did not expose a newly earned Faceless Bane reward")?;
    if chest.entries.len() != 1 || !prior.entries.is_empty() {
        return Err("W03 expected exactly one reward from the one live kill".into());
    }
    let rejected = client
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &[0xff],
        )
        .await?;
    evidence(&format!(
        "W03_REFUSAL step=malformed-open command_id={} server_sequence={} status={:?}",
        rejected.command_id, rejected.server_sequence, rejected.status
    ));
    if rejected.status != CommandStatus::Rejected || !rejected.payload.is_empty() {
        return Err("W03.client malformed OPEN should be rejected without a reward payload".into());
    }

    super::full_row_w03::assert_away_from_chest(&client)?;
    let collect_request =
        boss_rewards::boss_rewards::encode_collect_all_request(&CollectAllRequest { death: None })
            .map_err(|error| format!("collect encode: {error:?}"))?;
    let collect = client
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
            &collect_request,
        )
        .await?;
    let collected =
        boss_rewards::boss_rewards::decode_collect_reply(&collect.payload).map_err(|error| {
            format!(
                "collect reply malformed: {error:?} status={:?}",
                collect.status
            )
        })?;
    evidence(&format!(
        "W03_REFUSAL step=remote-collect command_id={} server_sequence={} reply={collected:?}",
        collect.command_id, collect.server_sequence
    ));
    super::full_row_w03::approach_chest(&mut client, clients).await?;
    let known_request = boss_rewards::boss_rewards::encode_browse_request(&BrowseRequest {
        death: earned.death,
        after_ordinal: 0,
    })
    .map_err(|error| format!("known BROWSE encode: {error:?}"))?;
    let known = client
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            &known_request,
        )
        .await?;
    let known_page = boss_rewards::boss_rewards::decode_browse_reply(&known.payload)
        .map_err(|error| format!("known BROWSE reply malformed: {error:?}"))?;
    if known.status != CommandStatus::Accepted
        || known_page.status != BossRewardStatus::Ok
        || known_page.death != earned.death
        || known_page.expires_at_unix_ms != earned.expires_at_unix_ms
        || known_page.more
        || known_page.rows.is_empty()
        || known_page.rows.len() != usize::try_from(earned.item_count)?
        || !known_page
            .rows
            .windows(2)
            .all(|pair| pair[0].ordinal < pair[1].ordinal)
    {
        return Err("W03.client earned death did not return items at the reward chest".into());
    }
    let browse_request = boss_rewards::boss_rewards::encode_browse_request(&BrowseRequest {
        death: UNKNOWN_DEATH,
        after_ordinal: 0,
    })
    .map_err(|error| format!("browse encode: {error:?}"))?;
    let browse = client
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            &browse_request,
        )
        .await?;
    let browsed =
        boss_rewards::boss_rewards::decode_browse_reply(&browse.payload).map_err(|error| {
            format!(
                "browse reply malformed: {error:?} status={:?}",
                browse.status
            )
        })?;
    evidence(&format!(
        "W03_REFUSAL step=unknown-browse command_id={} server_sequence={} reply={browsed:?}",
        browse.command_id, browse.server_sequence
    ));
    if browse.status != CommandStatus::Accepted || collect.status != CommandStatus::Accepted {
        return Err(format!("browse={:?} collect={:?}", browse.status, collect.status).into());
    }
    use oteryn_protocol_oteryn::boss_rewards::BossRewardStatus;
    if browsed.status != BossRewardStatus::Empty
        || browsed.death != UNKNOWN_DEATH
        || browsed.expires_at_unix_ms != 0
        || !browsed.rows.is_empty()
        || browsed.more
        || collected.status != BossRewardStatus::OutOfReach
        || collected.moved != 0
        || collected.remaining != 0
        || client.inventory() != Some(&inventory)
        || chest
            .entries
            .iter()
            .any(|group| group.death == UNKNOWN_DEATH)
    {
        return Err(
            format!("unexpected refusal or inventory change: {browsed:?} {collected:?}").into(),
        );
    }

    let exchanges = [
        (
            "open",
            capture_exchange(refusal_wire, open.command_id, open.server_sequence)?,
        ),
        (
            "rejected_open",
            capture_exchange(refusal_wire, rejected.command_id, rejected.server_sequence)?,
        ),
        (
            "known_browse",
            capture_exchange(refusal_wire, known.command_id, known.server_sequence)?,
        ),
        (
            "browse",
            capture_exchange(refusal_wire, browse.command_id, browse.server_sequence)?,
        ),
        (
            "collect",
            capture_exchange(refusal_wire, collect.command_id, collect.server_sequence)?,
        ),
    ];
    super::full_row_w03::wait_until_out_of_fight(&mut client).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_item_publications(refusal_wire, None)?;
    if durable_items(&mut database, character).await? != durable_before {
        return Err("W03 refusal changed PostgreSQL inventory custody".into());
    }
    let refusal_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_boss_reward_collection_receipts WHERE game_session_id=encode($1,'hex')::uuid",
    ).bind(session.as_bytes().as_slice()).fetch_one(&mut database).await?;
    if refusal_receipts != 0 {
        return Err("W03 out-of-reach request created a durable receipt".into());
    }
    let mut fresh = connect_world(clients, 0x07).await?;
    let reread = fresh
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &[],
        )
        .await?;
    let after =
        boss_encounter::decode_rewards(&reread.payload).ok_or("relog reward chest malformed")?;
    if fresh.join_snapshot().game_session_id == session
        || reread.status != CommandStatus::Accepted
        || after.entries != chest.entries
        || !fresh
            .inventory()
            .is_some_and(|after| same_inventory_contents(&inventory, after))
    {
        return Err("W03 refusal state changed after relog".into());
    }
    let collection_admission = capture_admission()?;
    let placement = super::full_row_w03::approach_chest(&mut fresh, clients).await?;
    let mut expected_quantities = super::full_row_w03::inventory_quantities(&fresh)?;
    let collection_wire = wire_cursor()?;
    let fresh_browse = fresh
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            &known_request,
        )
        .await?;
    let fresh_page = boss_rewards::boss_rewards::decode_browse_reply(&fresh_browse.payload)
        .map_err(|error| format!("fresh BROWSE reply malformed: {error:?}"))?;
    if fresh_browse.status != CommandStatus::Accepted || fresh_page != known_page {
        return Err("W03 fresh BROWSE did not reproduce the uncollected reward page".into());
    }
    let fresh_browse_exchange = capture_exchange(
        collection_wire,
        fresh_browse.command_id,
        fresh_browse.server_sequence,
    )?;
    let reachable = fresh
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
            &collect_request,
        )
        .await?;
    if reachable.status != CommandStatus::Accepted {
        return Err(format!("reachable COLLECT_ALL status={:?}", reachable.status).into());
    }
    let reachable_id = reachable.command_id;
    let reachable_sequence = reachable.server_sequence;
    let reachable_exchange = capture_exchange(collection_wire, reachable_id, reachable_sequence)?;
    let reachable = boss_rewards::boss_rewards::decode_collect_reply(&reachable.payload)
        .map_err(|error| format!("reachable COLLECT_ALL malformed: {error:?}"))?;
    if reachable.status != BossRewardStatus::Ok
        || usize::from(reachable.moved) != known_page.rows.len()
        || reachable.remaining != 0
    {
        return Err(
            format!("W03 reachable COLLECT_ALL did not collect the reward: {reachable:?}").into(),
        );
    }
    // The result is followed by inventory publication. Account for the exact
    // quantities from the complete, handle-bound browse page.
    for row in &known_page.rows {
        *expected_quantities
            .entry(row.definition_reference)
            .or_default() += u64::from(row.quantity);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while super::full_row_w03::inventory_quantities(&fresh)? != expected_quantities
        && tokio::time::Instant::now() < deadline
    {
        fresh.service_liveness(Duration::from_millis(25)).await?;
    }
    if super::full_row_w03::inventory_quantities(&fresh)? != expected_quantities {
        return Err("W03 reachable collection inventory delta disagrees with browsed items".into());
    }
    let delivered = fresh
        .inventory()
        .cloned()
        .ok_or("W03 missing delivered inventory")?;
    let collection_session = fresh.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    assert_item_publications(collection_wire, Some(reachable_sequence))?;

    let receipts: Vec<(String, i16, i32, i64, String)> = sqlx::query_as(
        "SELECT command_id::text,status,moved,remaining,source_placement
         FROM game_boss_reward_collection_receipts
         WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(collection_session.as_bytes().as_slice())
    .fetch_all(&mut database)
    .await?;
    let expected_source = format!("oteryn:reward-chest.{placement}");
    match receipts.as_slice() {
        [(id, 0, moved, 0, source)]
            if id == &reachable_id.to_string()
                && *moved == i32::from(reachable.moved)
                && *source == expected_source => {}
        _ => {
            return Err(format!("W03 unexpected durable collection receipts: {receipts:?}").into());
        }
    }
    let durable_after = durable_items(&mut database, character).await?;
    if !durable_before
        .iter()
        .all(|row| durable_after.binary_search(row).is_ok())
        || durable_after.len() != durable_before.len() + 2 * known_page.rows.len()
    {
        return Err("W03 collection changed other PostgreSQL inventory custody".into());
    }
    let mut verify = connect_world(clients, 0x08).await?;
    let after_collect = super::full_row_w03::open(&mut verify).await?;
    if verify.join_snapshot().game_session_id == collection_session
        || !after_collect.entries.iter().eq(chest
            .entries
            .iter()
            .filter(|entry| entry.death != earned.death))
        || !verify
            .inventory()
            .is_some_and(|inventory| same_inventory_contents(&delivered, inventory))
    {
        return Err("W03 collection inventory or chest changed on fresh admission".into());
    }
    if durable_items(&mut database, character).await? != durable_after {
        return Err(
            "W03 collection changed PostgreSQL inventory custody after re-admission".into(),
        );
    }

    assert_collection_custody(
        &mut database,
        character,
        collection_session.as_bytes(),
        reachable_id,
        &earned.death,
        placement,
        &known_page.rows,
    )
    .await?;
    harness_support::asserted_logout(&mut verify, clients.url).await?;

    let mut expected = format!(
        "session={}\nreturn_generation={return_generation}\nnext_command={next_command}\nreturn_sequence={return_sequence}\nopen={}|{}\nbrowse={}|{}\ncollect={}|{}\nnow={}\ngroups={}\n",
        hex(session.as_bytes()),
        open.command_id,
        open.server_sequence,
        browse.command_id,
        browse.server_sequence,
        collect.command_id,
        collect.server_sequence,
        chest.now,
        chest.entries.len(),
    );
    expected.push_str(&format!(
        "rejected_open={}|{}\n",
        rejected.command_id, rejected.server_sequence
    ));
    expected.push_str(&format!(
        "known_browse={}|{}\nreachable_collect={reachable_id}|{reachable_sequence}\nearned_death={}\nearned_expiry={}\nearned_rows={}\n",
        known.command_id, known.server_sequence, hex(&earned.death), earned.expires_at_unix_ms, known_page.rows.len(),
    ));
    for (index, row) in known_page.rows.iter().enumerate() {
        expected.push_str(&format!(
            "item{index}={}|{}|{}\n",
            row.ordinal, row.definition_reference, row.quantity
        ));
    }
    expected.push_str(&format!(
        "collection_session={}\n",
        hex(collection_session.as_bytes())
    ));
    capture("w03-collection-admission.bin", &collection_admission)?;
    expected.push_str(&format!(
        "collection-admission_sha256={}\n",
        hex(&Sha256::digest(&collection_admission))
    ));
    expected.push_str(&format!(
        "fresh_browse={}|{}\n",
        fresh_browse.command_id, fresh_browse.server_sequence
    ));
    for (key, (request, reply)) in exchanges.into_iter().chain([
        ("fresh_browse", fresh_browse_exchange),
        ("reachable_collect", reachable_exchange),
    ]) {
        capture(&format!("w03-{key}-request.bin"), &request)?;
        capture(&format!("w03-{key}-reply.bin"), &reply)?;
        expected.push_str(&format!(
            "{key}-request_sha256={}\n{key}-reply_sha256={}\n",
            hex(&Sha256::digest(&request)),
            hex(&Sha256::digest(&reply))
        ));
    }
    for (index, group) in chest.entries.iter().enumerate() {
        expected.push_str(&format!(
            "group{index}={}|{}|{}|{}\n",
            group.boss_key,
            hex(&group.death),
            group.item_count,
            group.expires_at_unix_ms
        ));
    }
    expected.push_str(&format!(
        "browse_status={:?}\ncollect_status={:?}\ncollect_moved={}\ncollect_remaining={}\n",
        browsed.status, collected.status, collected.moved, collected.remaining
    ));
    capture("w03-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(
            oteryn_dev_client::native_session::QUALIFICATION_WIRE
                .scope(std::cell::RefCell::new(Vec::new()), journey(clients)),
        ),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W03.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W03.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W03.client status=FAIL evidence=timeout"),
    }
}
