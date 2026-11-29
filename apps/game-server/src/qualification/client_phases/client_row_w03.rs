//! W03 client replay capture: the real BOSS_REWARD_OPEN chest reply, the BROWSE refusal for an
//! unknown death and the COLLECT_ALL reply away from a reward chest. The consumers are
//! `apply_result` in `crates/client-ui/src/features/0117-boss-encounter/protocol.rs` (chest) and
//! `crates/client-ui/src/features/0224-boss-rewards/protocol.rs` (browse and collect).
use super::*;
use oteryn_dev_client::client_runtime::{boss_encounter, boss_rewards};
use oteryn_protocol_oteryn::boss_rewards::{BrowseRequest, CollectAllRequest};
use sha2::{Digest, Sha256};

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

fn capture_exchange(id: u64, sequence: u64) -> TestResult<(Vec<u8>, Vec<u8>)> {
    use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

    oteryn_dev_client::native_session::QUALIFICATION_WIRE.try_with(|wire| {
        let mut request = None;
        let mut reply = None;
        for (outgoing, bytes) in wire.borrow().iter() {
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn same_inventory_contents(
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

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x06).await?;
    let prior = super::full_row_w03::open(&mut client).await?;
    super::full_row_w02::defeat_faceless_bane(&mut client, clients).await?;
    let session = client.join_snapshot().game_session_id;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("initial inventory missing")?;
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
                    == Some(boss_encounter::BOSS_REWARD_EXPIRY_MS)
                && !prior
                    .entries
                    .iter()
                    .any(|previous| previous.death == entry.death)
        })
        .ok_or("W03.client OPEN did not expose a newly earned Faceless Bane reward")?;
    let rejected = client
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &[0xff],
        )
        .await?;
    if rejected.status != CommandStatus::Rejected || !rejected.payload.is_empty() {
        return Err("W03.client malformed OPEN should be rejected without a reward payload".into());
    }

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
    super::full_row_w03::approach_chest(&mut client, clients).await?;
    let known = client
        .session_mut()
        .gated_command(
            boss_rewards::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            boss_rewards::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
            &boss_rewards::boss_rewards::encode_browse_request(&BrowseRequest {
                death: earned.death,
                after_ordinal: 0,
            })
            .map_err(|error| format!("known BROWSE encode: {error:?}"))?,
        )
        .await?;
    let known_page = boss_rewards::boss_rewards::decode_browse_reply(&known.payload)
        .map_err(|error| format!("known BROWSE reply malformed: {error:?}"))?;
    if known.status != CommandStatus::Accepted
        || known_page.status != BossRewardStatus::Ok
        || known_page.death != earned.death
        || known_page.expires_at_unix_ms != earned.expires_at_unix_ms
        || known_page.rows.is_empty()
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
            capture_exchange(open.command_id, open.server_sequence)?,
        ),
        (
            "rejected_open",
            capture_exchange(rejected.command_id, rejected.server_sequence)?,
        ),
        (
            "browse",
            capture_exchange(browse.command_id, browse.server_sequence)?,
        ),
        (
            "collect",
            capture_exchange(collect.command_id, collect.server_sequence)?,
        ),
    ];
    harness_support::asserted_logout(&mut client, clients.url).await?;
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
    super::full_row_w03::approach_chest(&mut fresh, clients).await?;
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
    let reachable = boss_rewards::boss_rewards::decode_collect_reply(&reachable.payload)
        .map_err(|error| format!("reachable COLLECT_ALL malformed: {error:?}"))?;
    if reachable.status != BossRewardStatus::Ok || reachable.moved == 0 || reachable.remaining != 0
    {
        return Err(
            format!("W03 reachable COLLECT_ALL did not collect the reward: {reachable:?}").into(),
        );
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;

    let mut expected = format!(
        "session={}\nopen={}|{}\nbrowse={}|{}\ncollect={}|{}\nnow={}\ngroups={}\n",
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
    for (key, (request, reply)) in exchanges {
        capture(&format!("w03-{key}-request.bin"), &request)?;
        capture(&format!("w03-{key}-reply.bin"), &reply)?;
        expected.push_str(&format!(
            "{key}_request_sha256={}\n{key}_reply_sha256={}\n",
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
        Duration::from_secs(120),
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
