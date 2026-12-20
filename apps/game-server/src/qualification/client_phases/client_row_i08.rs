//! I08 uses the Primal Bag over TLS, verifies fresh admission, and replays the live server bytes.
use super::*;
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_dev_client::{CharacterInventory, SessionEvent, WireCapture};
use oteryn_protocol_oteryn::{item_view, logout::LogoutResult, world_object::UseDisposition};
use std::num::NonZeroU32;

fn quantities(inventory: &CharacterInventory) -> BTreeMap<NonZeroU32, u64> {
    let mut counts = BTreeMap::new();
    for item in &inventory.entries {
        *counts.entry(item.item_definition_ref).or_default() += u64::from(item.count.get());
    }
    counts
}

async fn use_bag<S: SessionStream>(
    session: &mut Session<S>,
    bag_ref: NonZeroU32,
) -> TestResult<(u64, CharacterInventory)> {
    let bag = session
        .inventory()
        .ok_or("I08 inventory missing at admission")?
        .entries
        .iter()
        .find(|item| item.item_definition_ref == bag_ref)
        .ok_or("I08 Primal Bag missing at admission")?;
    let handle = bag.handle;
    session.take_events();
    let reply = session.use_item(handle).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != UseDisposition::Committed {
        return Err(format!("I08 Primal Bag USE reply={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in session.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                return Ok((delta.server_sequence, delta.value));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I08 Primal Bag inventory delta timeout".into());
        }
        tokio::time::timeout_at(deadline, session.service_idle_frame())
            .await
            .map_err(|_| "I08 Primal Bag inventory delta timeout")??;
    }
}

async fn logout<S: SessionStream>(session: &mut Session<S>) -> TestResult {
    let outcome = session.logout().await?;
    if outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("I08 logout refused: {outcome:?}").into());
    }
    Ok(())
}

fn assert_conversion(
    before: &CharacterInventory,
    after: &CharacterInventory,
    bag_ref: NonZeroU32,
    rewards: &[NonZeroU32],
) -> TestResult<NonZeroU32> {
    let mut expected = quantities(before);
    if expected.remove(&bag_ref) != Some(1)
        || rewards.iter().any(|reward| expected.contains_key(reward))
    {
        return Err("I08 requires exactly one bag and no rewards before USE".into());
    }
    let actual = quantities(after);
    let mut minted = rewards
        .iter()
        .copied()
        .filter(|reward| actual.contains_key(reward));
    let reward = minted
        .next()
        .ok_or("I08 inventory did not contain a pool reward")?;
    if minted.next().is_some() {
        return Err("I08 USE minted multiple rewards".into());
    }
    expected.insert(reward, 1);
    if actual != expected
        || after.equipment != before.equipment
        || after.main_backpack != before.main_backpack
    {
        return Err("I08 USE did not exchange exactly one bag for one pool reward".into());
    }
    Ok(reward)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I08_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    character_prep::declare_seeded(
        "I08.client",
        "one Primal Bag",
        "opening the bag is the mechanic under test",
    );
    let mut seed = connect_character(clients, 0xc8, 0).await?;
    character_prep::grant_item(&seed, 39546, 1).await?;
    logout(seed.session_mut()).await?;
    drop(seed);

    let bags = oteryn_gameplay_items::reward_bag::reward_bags().ok_or("reward pool absent")?;
    let bag = bags
        .iter()
        .find(|bag| bag.constant == "PRIMAL_BAG" && bag.playable)
        .ok_or("playable Primal Bag absent")?;
    let index = provisioning::item_index()?;
    let reference = |key: &str| {
        index
            .revision(key)
            .and_then(|revision| index.definition_ref("Item", key, revision))
            .ok_or_else(|| format!("I08 missing item definition {key}"))
    };
    let bag_ref = reference(&bag.bag)?;
    let rewards = bag
        .rewards
        .iter()
        .map(|reward| reference(&reward.item))
        .collect::<Result<Vec<_>, _>>()?;

    let capture = WireCapture::default();
    let mut live = connect_character_observed(clients, 0xc8, 0, Some(capture.clone())).await?;
    let supported = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES;
    let session_id = live.join_snapshot().game_session_id;
    let before = live.inventory().cloned().ok_or("I08 inventory missing")?;
    let (sequence, after) = use_bag(live.session_mut(), bag_ref).await?;
    if live.inventory() != Some(&after) {
        return Err("I08 applied inventory differs from the observed USE delta".into());
    }
    let reward = assert_conversion(&before, &after, bag_ref, &rewards)?;
    // Freeze the original admission and USE bytes before logout emits more frames.
    let captured = capture.take().await?;
    logout(live.session_mut()).await?;
    drop(live);

    let mut fresh = connect_character(clients, 0xc8, 0).await?;
    if fresh.join_snapshot().game_session_id == session_id
        || quantities(fresh.inventory().ok_or("I08 relog inventory missing")?) != quantities(&after)
    {
        return Err("I08 relog did not retain the exact bag debit and reward credit".into());
    }
    logout(fresh.session_mut()).await?;

    harness_support::replay_production_path(
        &captured.server,
        &captured.client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&clients.characters[0])?,
            admission_material: b"i08-wire-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: supported,
            deadline: Duration::from_secs(20),
        },
        async |replay| {
            if replay.join_snapshot().game_session_id != session_id
                || replay.inventory() != Some(&before)
            {
                return Err("I08 replay has different session or pre-USE inventory".into());
            }
            let (replayed_sequence, replayed) = use_bag(replay, bag_ref).await?;
            if replayed_sequence != sequence || replayed != after {
                return Err("I08 replay has different USE sequence or post-USE inventory".into());
            }
            Ok(())
        },
    )
    .await?;
    export_inventory(&before, &after)?;
    Ok(format!(
        "one-bag-consumed reward_ref={reward} session={} sequence={sequence} replay=pass durable=pass",
        uuid_text(session_id.as_bytes())
    ))
}

fn export_inventory(before: &CharacterInventory, after: &CharacterInventory) -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let encode = |inventory: &CharacterInventory| {
        item_view::encode_character_inventory_with_equip_drop(inventory, true)
            .map_err(|error| format!("I08 inventory encode: {error:?}"))
    };
    let visible: String = after
        .entries
        .iter()
        .map(|item| format!("{} {}\n", item.item_definition_ref, item.count))
        .collect();
    for (name, bytes) in [
        ("i08-before.bin", encode(before)?),
        ("i08-after.bin", encode(after)?),
        ("i08-expected.txt", visible.into_bytes()),
    ] {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&directory).join(name))?
            .write_all(&bytes)?;
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients)).await;
    evidence(&format!(
        "e2e_all scenario=I08.client status={} seconds={:.3} evidence={}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result.unwrap_or_else(|error| error.to_string()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;
    #[test]
    fn conversion_rejects_noop_duplicate_credit_and_existing_reward() -> TestResult {
        fn entry(id: u32, count: u32) -> TestResult<oteryn_dev_client::ItemEntry> {
            Ok(oteryn_dev_client::ItemEntry {
                appearance_id: 0,
                handle: NonZeroU64::try_from(u64::from(id))?,
                item_definition_ref: NonZeroU32::try_from(id)?,
                count: NonZeroU32::try_from(count)?,
                sub_type: 0,
            })
        }

        let bag = entry(39546, 1)?;
        let reward = entry(39150, 1)?;
        let before = CharacterInventory {
            entries: vec![bag],
            ..Default::default()
        };
        let after = CharacterInventory {
            entries: vec![reward],
            ..Default::default()
        };
        let rewards = [reward.item_definition_ref];
        assert_eq!(
            assert_conversion(&before, &after, bag.item_definition_ref, &rewards)?,
            reward.item_definition_ref
        );
        assert!(assert_conversion(&before, &before, bag.item_definition_ref, &rewards).is_err());
        let duplicate = CharacterInventory {
            entries: vec![entry(39150, 2)?],
            ..Default::default()
        };
        assert!(assert_conversion(&before, &duplicate, bag.item_definition_ref, &rewards).is_err());
        let already_owned = CharacterInventory {
            entries: vec![bag, reward],
            ..Default::default()
        };
        assert!(
            assert_conversion(&already_owned, &after, bag.item_definition_ref, &rewards).is_err()
        );
        Ok(())
    }
}
