//! E07 client replay capture: open the Supply Stash at an authored locker, stow a carried stack,
//! browse, withdraw a chosen unit and browse again. Client owner: the Stash panel in
//! `crates/client-ui/src/features/0062-stash`.
use super::*;
use oteryn_dev_client::client_ui::stash as ui;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{item_view, stash};
use sha2::{Digest, Sha256};

fn capture(files: &[(&str, &[u8])]) -> TestResult<String> {
    let mut digest = Sha256::new();
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR");
    for &(name, bytes) in files {
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
        if let Some(root) = &root {
            std::fs::write(Path::new(root).join(name), bytes)?;
        }
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Sends the panel's own command and returns the decoded reply and the raw payload.
async fn send(
    client: &mut DevClientSession,
    panel: &mut ui::StashPanel,
    intent: ui::Intent,
) -> TestResult<(stash::StashReply, Vec<u8>, u64)> {
    let command = ui::request(panel, intent).ok_or("stash request refused by the panel")?;
    let result = client
        .session_mut()
        .gated_command(
            stash::CAPABILITY_STASH_V1,
            stash::COMMAND_TYPE_STASH_INTENT,
            &command.payload,
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("stash transport status {:?}", result.status).into());
    }
    let reply =
        stash::decode_stash_reply(&result.payload).map_err(|error| format!("decode {error:?}"))?;
    ui::apply_result(
        panel,
        &ui::StashResponse {
            status: result.status,
            reply: reply.clone(),
        },
    );
    Ok((reply, result.payload, result.server_sequence))
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("E07 planned step has no destination")?;
        let result = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if !valid_step(
            result.disposition,
            result.world_spatial_delta.is_some(),
            expected == actual,
        ) {
            let occupants: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entity| tile(entity.position).ok() == Some(expected))
                .map(|entity| entity.entity)
                .collect();
            return Err(format!("E07 step direction={direction:?} before={before:?} expected={expected:?} actual={actual:?} occupants={occupants:?} reply={result:?}").into());
        }
        verdict::Harness::global().progress("walk");
        // Pace the next first attempt using the server's committed movement duration.
        client
            .service_liveness(Duration::from_millis(u64::from(result.step_wait_ms)))
            .await?;
        client.take_events();
    }
    Ok(())
}

fn valid_step(disposition: StepDisposition, has_delta: bool, reached_destination: bool) -> bool {
    disposition == StepDisposition::Moved && has_delta && reached_destination
}

fn exact_page(reply: &stash::StashReply, expected: Option<(&str, &str, u32)>) -> TestResult {
    let observed: Vec<_> = reply
        .rows
        .iter()
        .map(|row| {
            (
                row.definition_key.as_str(),
                row.definition_revision.as_str(),
                row.quantity,
            )
        })
        .collect();
    let expected = expected.as_slice();
    if reply.page != 0
        || reply.has_more
        || observed != expected
        || reply.rows.iter().any(|row| row.migration_required)
    {
        return Err(format!("E07 stash page expected={expected:?} actual={reply:?}").into());
    }
    Ok(())
}

type ItemFacts = (u32, u16, u32, u32);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Backpack {
    bag: Option<ItemFacts>,
    entries: Vec<ItemFacts>,
    equipment: Vec<(item_view::EquipmentSlot, ItemFacts)>,
}

fn item_facts(item: &item_view::ItemEntry) -> ItemFacts {
    (
        item.item_definition_ref.get(),
        item.appearance_id,
        item.sub_type,
        item.count.get(),
    )
}

fn backpack(inventory: &item_view::CharacterInventory) -> Backpack {
    let mut entries: Vec<_> = inventory.entries.iter().map(item_facts).collect();
    entries.sort_unstable();
    let mut equipment: Vec<_> = inventory
        .equipment
        .iter()
        .map(|equipped| (equipped.slot, item_facts(&equipped.item)))
        .collect();
    equipment.sort_unstable();
    Backpack {
        equipment,
        bag: inventory.main_backpack.as_ref().map(item_facts),
        entries,
    }
}

fn assert_inventory(expected: &Backpack, inventory: &item_view::CharacterInventory) -> TestResult {
    let observed = backpack(inventory);
    if &observed != expected {
        return Err(format!("E07 inventory expected={expected:?} observed={observed:?}").into());
    }
    Ok(())
}

fn check_inventory_events(
    events: impl IntoIterator<Item = SessionEvent>,
    expected: &Backpack,
    command_sequence: u64,
) -> TestResult<bool> {
    let mut received = false;
    for event in events {
        if let SessionEvent::Inventory(delta) = event {
            if delta.server_sequence <= command_sequence {
                return Err(format!(
                    "E07 inventory update sequence={} before result={command_sequence}",
                    delta.server_sequence
                )
                .into());
            }
            assert_inventory(expected, &delta.value)?;
            received = true;
        }
    }
    Ok(received)
}

async fn await_inventory_update(
    client: &mut DevClientSession,
    expected: &Backpack,
    command_sequence: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if check_inventory_events(client.take_events(), expected, command_sequence)? {
            return assert_inventory(
                expected,
                client.inventory().ok_or("E07 inventory snapshot absent")?,
            );
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("E07 first inventory update absent".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn publish_inventory(
    client: &mut DevClientSession,
    panel: &mut ui::StashPanel,
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    let sources = oteryn_dev_client::client_runtime::depot::items(client.session_mut());
    let encode = |inventory| {
        item_view::encode_character_inventory_with_appearances(inventory, true, true)
            .map_err(|error| format!("E07 inventory capture: {error:?}"))
    };
    let inventory = encode(&sources.inventory)?;
    let views = encode(&item_view::CharacterInventory {
        entries: sources.views.clone(),
        ..Default::default()
    })?;
    ui::publish_carried(panel, sources);
    Ok((inventory, views))
}

fn mutation_receipt(reply: &stash::StashReply) -> TestResult<[u8; 16]> {
    reply
        .transaction
        .filter(|id| *id != [0; 16])
        .ok_or_else(|| "E07 mutation receipt missing".into())
}

fn changed_version(before: [u8; 16], after: [u8; 16]) -> TestResult {
    if before == after {
        return Err("E07 withdrawal retained the obsolete stash row version".into());
    }
    Ok(())
}

fn check_retired_handle(panel: &ui::StashPanel, handle: item_view::ItemHandle) -> TestResult {
    if panel.carried.iter().any(|item| item.handle == handle) {
        return Err("E07 retired stow handle still published".into());
    }
    Ok(())
}

fn check_inventory_boundary(
    events: impl IntoIterator<Item = SessionEvent>,
    inventory: &item_view::CharacterInventory,
    expected: &Backpack,
) -> TestResult {
    check_inventory_events(events, expected, 0)?;
    assert_inventory(expected, inventory)
}

fn check_read_only_inventory(client: &mut DevClientSession, expected: &Backpack) -> TestResult {
    let events = client.take_events();
    check_inventory_boundary(
        events,
        client.inventory().ok_or("E07 inventory snapshot absent")?,
        expected,
    )
}

fn check_carried_potions(
    panel: &ui::StashPanel,
    potion: std::num::NonZeroU32,
    expected: Option<u32>,
) -> TestResult {
    if !panel
        .carried
        .iter()
        .filter(|item| item.item_definition_ref == potion)
        .map(|item| item.count.get())
        .eq(expected)
    {
        return Err(format!(
            "E07 incorrect published potion choices: {:?}",
            panel.carried
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let definitions = provisioning::item_index()?;
    let mut client = connect_character(clients, 0x39, 1).await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("no reachable authored depot locker")?;
    walk_once(&mut client, world, &path).await?;
    let mut panel = ui::StashPanel {
        selected: true,
        ..Default::default()
    };
    let (opened, open_bytes, open_sequence) =
        send(&mut client, &mut panel, ui::Intent::Refresh).await?;
    if opened.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash open {:?}", opened.outcome).into());
    }
    exact_page(&opened, None)?;
    // Global Supply Stash explicitly supports Health Potions. Inventory order is
    // unrelated to eligibility and can also put the starter gold stack first.
    let potion = provisioning::item_reference(&definitions, 266)?;
    let item = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == potion && entry.count.get() == 2)
        })
        .copied()
        .ok_or("E07 requires the starter stack of two Health Potions")?;
    let (key, revision) = definitions
        .definition_at(item.item_definition_ref)
        .map(|(key, revision)| (key.to_owned(), revision.to_owned()))
        .ok_or("carried definition unknown")?;
    let sources = oteryn_dev_client::client_runtime::depot::items(client.session_mut());
    let mut after_stow = backpack(&sources.inventory);
    let gold = provisioning::item_reference(&definitions, 3031)?;
    if after_stow.bag.is_none()
        || after_stow
            .entries
            .iter()
            .filter(|entry| entry.0 == potion.get())
            .count()
            != 1
        || !after_stow.entries.iter().any(|entry| entry.0 == gold.get())
    {
        return Err(
            "E07 fixture must carry one potion stack and starter gold in its backpack".into(),
        );
    }
    after_stow.entries.retain(|entry| entry.0 != potion.get());
    let mut after_withdraw = after_stow.clone();
    let mut returned = item_facts(&item);
    returned.3 = 1;
    after_withdraw.entries.push(returned);
    after_withdraw.entries.sort_unstable();
    let (inventory_bytes, views_bytes) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, Some(2))?;
    let displayed = panel.carried.clone();
    let row = displayed
        .iter()
        .position(|entry| *entry == item)
        .ok_or("E07 potion missing from Stash projection")?;
    let intent =
        ui::carried_intent(&panel, &displayed, row).ok_or("E07 stow selection unavailable")?;
    client.take_events();
    let (stowed, stow_bytes, stow_sequence) = send(&mut client, &mut panel, intent).await?;
    if stowed.outcome != stash::StashOutcome::Committed
        || stowed.stowed_quantity != item.count.get()
    {
        return Err(format!("stow reply {stowed:?}").into());
    }
    let stow_receipt = mutation_receipt(&stowed)?;
    exact_page(&stowed, Some((&key, &revision, 2)))?;
    await_inventory_update(&mut client, &after_stow, stow_sequence).await?;
    let (stow_inventory, stow_views) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, None)?;
    check_retired_handle(&panel, item.handle)?;
    let (browsed, browse_bytes, browse_sequence) =
        send(&mut client, &mut panel, ui::Intent::Refresh).await?;
    if browsed.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash browse after stow {:?}", browsed.outcome).into());
    }
    exact_page(&browsed, Some((&key, &revision, 2)))?;
    check_read_only_inventory(&mut client, &after_stow)?;
    let prior_version = browsed.rows[0].handle;
    if prior_version != stowed.rows[0].handle {
        return Err("E07 read-only browse changed the stowed row version".into());
    }
    let intent = ui::visible_withdraw(&panel, 0, 1).ok_or("E07 visible withdrawal unavailable")?;
    let (withdrawn, withdraw_bytes, withdraw_sequence) =
        send(&mut client, &mut panel, intent).await?;
    if withdrawn.outcome != stash::StashOutcome::Committed
        || withdrawn.stowed_quantity != 0
        || panel.pending
        || panel.feedback.is_some()
    {
        return Err(format!(
            "E07 immediate withdrawal reply={withdrawn:?} feedback={:?}",
            panel.feedback
        )
        .into());
    }
    if mutation_receipt(&withdrawn)? == stow_receipt {
        return Err("E07 reused the stow receipt for withdrawal".into());
    }
    exact_page(&withdrawn, Some((&key, &revision, 1)))?;
    let current_version = withdrawn.rows[0].handle;
    changed_version(prior_version, current_version)?;
    await_inventory_update(&mut client, &after_withdraw, withdraw_sequence).await?;
    let (withdraw_inventory, withdraw_views) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, Some(1))?;
    check_retired_handle(&panel, item.handle)?;
    let (after, after_bytes, after_sequence) =
        send(&mut client, &mut panel, ui::Intent::Refresh).await?;
    if after.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash browse after withdrawal {:?}", after.outcome).into());
    }
    exact_page(&after, Some((&key, &revision, 1)))?;
    if after.rows[0].handle != current_version {
        return Err("E07 browse did not return the current withdrawal row version".into());
    }
    check_read_only_inventory(&mut client, &after_withdraw)?;
    let previous_session = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("E07 logout refused: {logout:?}").into());
    }
    check_read_only_inventory(&mut client, &after_withdraw)?;
    let mut fresh = connect_character(clients, 0x3a, 1).await?;
    if fresh.join_snapshot().game_session_id == previous_session {
        return Err("E07 relog reused the old session".into());
    }
    assert_inventory(
        &after_withdraw,
        fresh.inventory().ok_or("E07 relog inventory absent")?,
    )?;
    check_read_only_inventory(&mut fresh, &after_withdraw)?;
    let (persisted, _, _) = send(&mut fresh, &mut panel, ui::Intent::Refresh).await?;
    check_read_only_inventory(&mut fresh, &after_withdraw)?;
    if persisted.outcome != stash::StashOutcome::Opened {
        return Err(format!("E07 relog stash browse {:?}", persisted.outcome).into());
    }
    exact_page(&persisted, Some((&key, &revision, 1)))?;
    let session = uuid_text(previous_session.as_bytes());
    let sequences = format!(
        "{open_sequence},{stow_sequence},{browse_sequence},{withdraw_sequence},{after_sequence}"
    );
    let expected = format!(
        "key={key}\nrevision={revision}\nstowed={}\nsession={session}\nsequences={sequences}\nhandle={}\ndefinition_ref={}\n",
        item.count.get(),
        item.handle,
        item.item_definition_ref
    );
    let digest = capture(&[
        ("e07-inventory.bin", &inventory_bytes),
        ("e07-carried-views.bin", &views_bytes),
        ("e07-stow-inventory.bin", &stow_inventory),
        ("e07-stow-views.bin", &stow_views),
        ("e07-withdraw-inventory.bin", &withdraw_inventory),
        ("e07-withdraw-views.bin", &withdraw_views),
        ("e07-open.bin", &open_bytes),
        ("e07-stow.bin", &stow_bytes),
        ("e07-browse.bin", &browse_bytes),
        ("e07-withdraw.bin", &withdraw_bytes),
        ("e07-after.bin", &after_bytes),
        ("e07-expected.txt", expected.as_bytes()),
    ])?;
    Ok(format!(
        "session={session} sequences={sequences} digest={digest} key={key} stowed={} after_stow=2 after_withdraw=1",
        item.count.get()
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=E07.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E07.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=E07.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e07_first_wrong_inventory_cannot_be_repaired_by_a_later_delta() -> TestResult {
        let equipped = item_view::EquippedItem {
            slot: item_view::EquipmentSlot::Head,
            item: item_view::ItemEntry {
                appearance_id: 0,
                handle: std::num::NonZeroU64::MIN,
                item_definition_ref: std::num::NonZeroU32::MIN,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            },
        };
        let correct = item_view::CharacterInventory {
            equipment: vec![equipped],
            ..Default::default()
        };
        let expected = backpack(&correct);
        let event = |server_sequence, value| {
            SessionEvent::Inventory(oteryn_dev_client::AppliedDelta {
                server_sequence,
                base_revision: server_sequence - 1,
                new_revision: server_sequence,
                value,
            })
        };
        let wrong = item_view::CharacterInventory::default();
        assert!(
            check_inventory_events(
                [event(11, wrong.clone()), event(12, correct.clone())],
                &expected,
                10
            )
            .is_err()
        );
        // The current snapshot can already be correct when a browse queued a bad update.
        assert!(
            check_inventory_boundary(
                [event(11, wrong.clone()), event(12, correct.clone())],
                &correct,
                &expected,
            )
            .is_err()
        );
        // A bad join snapshot fails before any browse can replace it.
        assert!(check_inventory_boundary([], &wrong, &expected).is_err());
        check_inventory_boundary([], &correct, &expected)?;
        assert!(check_inventory_events(
            [event(11, correct.clone())],
            &expected,
            10
        )?);
        assert!(check_inventory_events([event(10, correct)], &expected, 10).is_err());
        Ok(())
    }

    #[test]
    fn e07_full_backpack_rejects_collateral_gold_loss() -> TestResult {
        let gold = item_view::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::new(3031).ok_or("gold ref")?,
            count: std::num::NonZeroU32::new(50).ok_or("gold count")?,
            sub_type: 0,
        };
        let potion = item_view::ItemEntry {
            item_definition_ref: std::num::NonZeroU32::new(266).ok_or("potion ref")?,
            count: std::num::NonZeroU32::MIN,
            ..gold
        };
        let mut inventory = item_view::CharacterInventory {
            entries: vec![gold, potion],
            ..Default::default()
        };
        let expected = backpack(&inventory);
        inventory.entries.reverse();
        assert_eq!(backpack(&inventory), expected);
        inventory.entries.pop();
        assert_ne!(backpack(&inventory), expected);
        inventory.entries.push(item_view::ItemEntry {
            count: std::num::NonZeroU32::MIN,
            ..gold
        });
        assert_ne!(backpack(&inventory), expected);
        Ok(())
    }

    #[test]
    fn e07_first_step_refusals_cannot_count_as_movement() {
        for disposition in [
            StepDisposition::Rejected,
            StepDisposition::Blocked,
            StepDisposition::TooEarly,
        ] {
            assert!(!valid_step(disposition, true, true));
        }
        assert!(!valid_step(StepDisposition::Moved, false, true));
        assert!(!valid_step(StepDisposition::Moved, true, false));
        assert!(valid_step(StepDisposition::Moved, true, true));
    }

    #[test]
    fn e07_stash_rejects_equal_total_replacements_and_extra_rows() -> TestResult {
        let mut reply = stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: 0,
            has_more: false,
            rows: vec![],
        };
        exact_page(&reply, None)?;
        let potion = ("potion", "r1", 2);
        reply.rows.push(stash::StashRow {
            handle: [1; 16],
            definition_key: "unrelated".into(),
            definition_revision: "r1".into(),
            quantity: 2,
            migration_required: false,
        });
        assert!(exact_page(&reply, None).is_err());
        assert!(exact_page(&reply, Some(potion)).is_err());
        reply.rows[0].definition_key = "potion".into();
        exact_page(&reply, Some(potion))?;
        reply.has_more = true;
        assert!(exact_page(&reply, Some(potion)).is_err());
        Ok(())
    }
}
