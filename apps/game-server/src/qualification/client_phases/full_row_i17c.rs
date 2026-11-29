//! I17c: hotkey hand displacement and ammunition transfer into the worn quiver.
use super::*;
use oteryn_dev_client::{CharacterInventory, DevClientSession, ItemMoveOutcome, SessionEvent};
use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome, ContainerViews};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemHandle};
use oteryn_protocol_oteryn::logout::LogoutResult;
use sqlx::Connection;

const SHIELD: u32 = 3412;
const BOW: u32 = 3350;
const QUIVER: u32 = 35848;
const ARROW: u32 = 3447;
const STARTER_LEFT_HAND: u32 = 21400;
const STARTER_RIGHT_HAND: u32 = 21348;
const ARROWS: u32 = 10;
const LEVEL: u32 = 100;
const VOCATION: &str = "paladin";
const TAG: u8 = 0xe3;
const INPUTS: [(u32, u32); 4] = [(SHIELD, 1), (BOW, 1), (QUIVER, 1), (ARROW, ARROWS)];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(600), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I17c.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Custody {
    carried: u64,
    worn: Option<EquipmentSlot>,
}

fn custody(client: &DevClientSession, definition: std::num::NonZeroU32) -> TestResult<Custody> {
    let inventory = client.inventory().ok_or("inventory snapshot absent")?;
    let mut matching_slots = inventory
        .equipment
        .iter()
        .filter(|entry| entry.item.item_definition_ref == definition)
        .map(|entry| entry.slot);
    let worn = matching_slots.next();
    if matching_slots.next().is_some() {
        return Err(format!("definition={definition} is worn in more than one slot").into());
    }
    Ok(Custody {
        carried: inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == definition)
            .map(|item| u64::from(item.count.get()))
            .sum(),
        worn,
    })
}

fn reference(id: u32) -> TestResult<std::num::NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

fn require_custody(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
    expected: Custody,
) -> TestResult<()> {
    let seen = custody(client, definition)?;
    if seen != expected {
        return Err(
            format!("definition={definition} observed={seen:?}; expected={expected:?}").into(),
        );
    }
    Ok(())
}

async fn await_custody(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    expected: Custody,
) -> TestResult<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while custody(client, definition)? != expected {
        if tokio::time::Instant::now() >= deadline {
            return require_custody(client, definition, expected);
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok(())
}

async fn hotkey(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    expected: ItemMoveOutcome,
) -> TestResult<()> {
    let seen = oteryn_dev_client::client_runtime::hotkey_equip::equip_definition(
        client.session_mut(),
        definition,
    )
    .await?;
    if seen != expected {
        return Err(format!(
            "hotkey definition={definition} observed={seen:?}; expected={expected:?}"
        )
        .into());
    }
    Ok(())
}

async fn logout_once(
    request: impl Future<Output = Result<oteryn_dev_client::native_session::LogoutOutcome, oteryn_dev_client::SessionError>>,
) -> TestResult {
    let reply = request.await?;
    if reply.status != CommandStatus::Accepted || reply.result != Some(LogoutResult::Accepted) {
        return Err(format!("I17c logout refused: {reply:?}").into());
    }
    Ok(())
}

pub(super) async fn logout(client: &mut DevClientSession) -> TestResult {
    logout_once(client.session_mut().logout()).await
}

async fn relog(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<DevClientSession> {
    let previous = client.join_snapshot().game_session_id;
    logout(client).await?;
    let fresh = connect_character(clients, TAG, 0).await?;
    if fresh.join_snapshot().game_session_id == previous {
        return Err("I17c relog reused the previous session".into());
    }
    Ok(fresh)
}

async fn assert_build(client: &mut DevClientSession) -> TestResult<()> {
    use oteryn_protocol_oteryn::{actor_spell, cyclopedia_character as general};
    let selected = general_stats::selected(client);
    let stats = client
        .session_mut()
        .gated_command(
            general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            general::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    if stats.status != CommandStatus::Accepted {
        return Err("I17c GeneralStats refused".into());
    }
    let vocation = general_stats::validate(&stats.payload, selected)?;
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    let vitals = client.actor_vitals().ok_or("I17c actor vitals absent")?;
    let (health, mana, _) = oteryn_gameplay_characters::vitals::maxima(
        VOCATION,
        LEVEL,
        actor_spell::MAX_VITAL_POOL,
        actor_spell::MAX_SOUL,
    )
    .ok_or("I17c seeded build has no source vitals")?;
    if vocation != general::vocation_id(VOCATION)
        || level != LEVEL
        || (vitals.max_health, vitals.max_mana) != (health, mana)
    {
        return Err(format!("I17c build observed={vocation:?}/{level}/{vitals:?}").into());
    }
    evidence(&format!(
        "I17C_CHECK build={VOCATION} level={level} max_health={health} max_mana={mana}"
    ));
    Ok(())
}

async fn prepared_character(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        "I17c.full",
        "Paladin build, wooden shield, two-handed bow, blue quiver, ten arrows",
        "the worn quiver requires an eligible vocation and the row verifies equipment moves",
    );
    let mut client = connect_character(clients, TAG, 0).await?;
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        VOCATION.to_owned(),
    )
    .await?;
    for (id, count) in INPUTS {
        character_prep::grant_item(&client, id, count).await?;
    }
    let mut client = relog(&mut client, clients).await?;
    assert_build(&mut client).await?;
    for (id, count) in INPUTS {
        require_custody(
            &client,
            reference(id)?,
            Custody {
                carried: u64::from(count),
                worn: None,
            },
        )?;
    }
    Ok(client)
}

fn check_quiver_view(
    views: Option<&ContainerViews>,
    handle: ItemHandle,
    arrow: std::num::NonZeroU32,
    expected: u32,
) -> TestResult {
    let view = views
        .and_then(|views| views.views.iter().find(|view| view.container_handle == handle))
        .ok_or("I17c equipped quiver view absent")?;
    match view.entries.as_slice() {
        [] if expected == 0 => Ok(()),
        [entry] if entry.item_definition_ref == arrow && entry.count.get() == expected => Ok(()),
        entries => Err(format!("I17c quiver view entries={entries:?}; expected {expected} of {arrow}").into()),
    }
}

async fn open_quiver(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<ItemHandle> {
    let handle = client.inventory()
        .and_then(|inventory| inventory.equipment.iter().find(|entry| {
            entry.slot == EquipmentSlot::LeftHand && entry.item.item_definition_ref == definition
        }))
        .ok_or("I17c quiver absent from left hand")?
        .item.handle;
    let outcome = client.session_mut().container_view(ContainerViewIntent::Open {
        handle,
        replace_view: None,
    }).await?;
    if outcome != Some(ContainerViewOutcome::Opened) {
        return Err(format!("I17c equipped quiver open refused: {outcome:?}").into());
    }
    Ok(handle)
}

async fn await_quiver_view(
    client: &mut DevClientSession,
    handle: ItemHandle,
    arrow: std::num::NonZeroU32,
    expected: u32,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let result = check_quiver_view(client.session_mut().container_views(), handle, arrow, expected);
        if result.is_ok() || tokio::time::Instant::now() >= deadline {
            return result;
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

// Consume all sequenced inventory and container frames received during this step.
fn check_step_frames(
    client: &mut DevClientSession,
    before: &CharacterInventory,
    affected: &[std::num::NonZeroU32],
    quiver: Option<(ItemHandle, std::num::NonZeroU32, &[u32])>,
) -> TestResult {
    let unaffected = |inventory: &CharacterInventory| {
        let mut inventory = inventory.clone();
        inventory.entries.retain(|entry| !affected.contains(&entry.item_definition_ref));
        inventory.equipment.retain(|entry| !affected.contains(&entry.item.item_definition_ref));
        inventory
    };
    let expected = unaffected(before);
    let transfer_arrow = quiver
        .filter(|(_, _, counts)| *counts == [0, ARROWS])
        .map(|(_, arrow, _)| arrow);
    let mut previous_ammo = None;
    let mut quiver_progress = 0;
    if !client.take_duplicate_outcomes().is_empty() {
        return Err("I17c received a duplicate command outcome".into());
    }
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(delta) => {
                let observed = unaffected(&delta.value);
                if observed != expected {
                    evidence(&format!(
                        "I17C_INVENTORY_FRAME_MISMATCH sequence={} affected={affected:?} expected={expected:?} observed={observed:?}",
                        delta.server_sequence
                    ));
                    return Err("I17c inventory frame changed unrelated custody".into());
                }
                for definition in affected {
                    let count: u64 = delta.value.entries.iter()
                        .chain(delta.value.equipment.iter().map(|entry| &entry.item))
                        .filter(|entry| entry.item_definition_ref == *definition)
                        .map(|entry| u64::from(entry.count.get())).sum();
                    let prior: u64 = before.entries.iter()
                        .chain(before.equipment.iter().map(|entry| &entry.item))
                        .filter(|entry| entry.item_definition_ref == *definition)
                        .map(|entry| u64::from(entry.count.get())).sum();
                    if transfer_arrow == Some(*definition) {
                        if (count != prior && count != 0)
                            || previous_ammo.is_some_and(|previous| count > previous)
                        {
                            return Err("I17c inventory frame split or restored the transferred stack".into());
                        }
                        previous_ammo = Some(count);
                    } else if count != prior {
                        return Err("I17c inventory frame changed the total of an equipment input".into());
                    }
                }
            }
            SessionEvent::ContainerViews(delta) => {
                let allowed = match quiver {
                    None => delta.value.views.is_empty(),
                    Some((handle, arrow, counts)) => {
                        let next = counts.iter().enumerate().skip(quiver_progress).find(|(_, count)| {
                            check_quiver_view(Some(&delta.value), handle, arrow, **count).is_ok()
                        });
                        if let Some((index, _)) = next {
                            quiver_progress = index;
                        }
                        delta.value.views.len() == 1 && next.is_some()
                    }
                };
                if !allowed {
                    return Err("I17c unexpected container frame".into());
                }
            }
            SessionEvent::OpenContainer(delta) if delta.value.container_handle.is_some()
                || !delta.value.entries.is_empty() =>
            {
                return Err("I17c unexpected corpse container frame".into());
            }
            _ => {}
        }
    }
    if client.inventory().is_none_or(|inventory| unaffected(inventory) != expected) {
        return Err("I17c inventory snapshot changed unrelated custody".into());
    }
    Ok(())
}

fn inventory(client: &DevClientSession) -> TestResult<CharacterInventory> {
    client.inventory().cloned().ok_or_else(|| "I17c inventory absent".into())
}

fn session_independent_inventory(mut inventory: CharacterInventory) -> CharacterInventory {
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
    {
        item.handle = ItemHandle::MIN;
    }
    inventory
}

// Independently verify durable custody for the tested character's equipped quiver.
async fn quiver_arrows(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let count = sqlx::query_scalar(
        "SELECT COALESCE(sum(a.quantity), 0)::bigint
         FROM game_character_equipment_slots s
         JOIN game_item_instances q ON q.item_instance_id = s.item_instance_id
         JOIN game_item_nested_entries e ON e.parent_item_instance_id = q.item_instance_id
         JOIN game_item_instances a ON a.item_instance_id = e.item_instance_id
         WHERE s.character_id = $1::uuid
           AND q.definition_production_key = $2 AND q.lifecycle = 1
           AND a.definition_production_key = $3 AND a.lifecycle = 1",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(format!("oteryn:item.tibia.i{QUIVER}"))
    .bind(format!("oteryn:item.tibia.i{ARROW}"))
    .fetch_one(&mut connection)
    .await?;
    Ok(count)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use EquipmentSlot::{LeftHand, RightHand};
    use ItemMoveOutcome::{Moved, SlotMismatch};

    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I17C_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let [shield, bow, quiver, arrow] = [
        reference(SHIELD)?,
        reference(BOW)?,
        reference(QUIVER)?,
        reference(ARROW)?,
    ];
    let starter_left = reference(STARTER_LEFT_HAND)?;
    let starter_right = reference(STARTER_RIGHT_HAND)?;
    let mut client = prepared_character(clients).await?;
    let mut baseline = inventory(&client)?;
    check_step_frames(&mut client, &baseline, &[], None)?;

    let shield_carried = Custody {
        carried: 1,
        worn: None,
    };
    let off_hand = Custody {
        carried: 0,
        worn: Some(LeftHand),
    };
    let weapon_hand = Custody {
        carried: 0,
        worn: Some(RightHand),
    };
    let arrows_carried = Custody {
        carried: u64::from(ARROWS),
        worn: None,
    };
    let arrows_nested = Custody {
        carried: 0,
        worn: None,
    };

    require_custody(&client, starter_left, off_hand)?;
    require_custody(&client, starter_right, weapon_hand)?;
    hotkey(&mut client, shield, Moved).await?;
    await_custody(&mut client, shield, off_hand).await?;
    await_custody(&mut client, starter_left, shield_carried).await?;
    check_step_frames(&mut client, &baseline, &[shield, starter_left], None)?;
    baseline = inventory(&client)?;
    hotkey(&mut client, bow, Moved).await?;
    await_custody(&mut client, bow, weapon_hand).await?;
    await_custody(&mut client, shield, shield_carried).await?;
    await_custody(&mut client, starter_right, shield_carried).await?;
    check_step_frames(&mut client, &baseline, &[bow, shield, starter_right], None)?;

    let before = client
        .inventory()
        .ok_or("I17c pre-refusal inventory absent")?
        .clone();
    hotkey(&mut client, arrow, SlotMismatch).await?;
    if client.inventory() != Some(&before) {
        return Err("I17c ammo refusal changed inventory or equipment".into());
    }
    check_step_frames(&mut client, &before, &[], None)?;
    require_custody(&client, quiver, shield_carried)?;
    hotkey(&mut client, quiver, Moved).await?;
    await_custody(&mut client, quiver, off_hand).await?;
    require_custody(&client, bow, weapon_hand)?;
    require_custody(&client, arrow, arrows_carried)?;
    let quiver_handle = open_quiver(&mut client, quiver).await?;
    await_quiver_view(&mut client, quiver_handle, arrow, 0).await?;
    check_step_frames(&mut client, &before, &[quiver], Some((quiver_handle, arrow, &[0])))?;
    if quiver_arrows(clients).await? != 0 {
        return Err("I17c quiver already contained arrows".into());
    }

    baseline = inventory(&client)?;
    hotkey(&mut client, arrow, Moved).await?;
    await_custody(&mut client, arrow, arrows_nested).await?;
    await_quiver_view(&mut client, quiver_handle, arrow, ARROWS).await?;
    check_step_frames(&mut client, &baseline, &[arrow], Some((quiver_handle, arrow, &[0, ARROWS])))?;
    let credited = quiver_arrows(clients).await?;
    if credited != i64::from(ARROWS) {
        return Err(format!("I17c quiver credit observed={credited}; expected={ARROWS}").into());
    }

    baseline = inventory(&client)?;
    let mut fresh = relog(&mut client, clients).await?;
    check_step_frames(&mut client, &baseline, &[], Some((quiver_handle, arrow, &[ARROWS])))?;
    for (item, expected) in [
        (shield, shield_carried),
        (bow, weapon_hand),
        (quiver, off_hand),
        (arrow, arrows_nested),
        (starter_left, shield_carried),
        (starter_right, shield_carried),
    ] {
        require_custody(&fresh, item, expected)?;
    }
    let fresh_inventory = inventory(&fresh)?;
    if session_independent_inventory(fresh_inventory.clone())
        != session_independent_inventory(baseline)
    {
        return Err("I17c inventory changed across relog".into());
    }
    let quiver_handle = open_quiver(&mut fresh, quiver).await?;
    await_quiver_view(&mut fresh, quiver_handle, arrow, ARROWS).await?;
    let reloaded = quiver_arrows(clients).await?;
    if reloaded != credited {
        return Err(
            format!("I17c reloaded quiver observed={reloaded}; expected={credited}").into(),
        );
    }
    logout(&mut fresh).await?;
    check_step_frames(&mut fresh, &fresh_inventory, &[], Some((quiver_handle, arrow, &[ARROWS])))?;
    Ok(format!(
        "shield-displaced;missing-quiver=SlotMismatch;quiver-wire-arrows={ARROWS};quiver-pg-arrows={reloaded};relog=verified"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::native_session::LogoutOutcome;
    use oteryn_protocol_oteryn::{
        container_tree::ContainerView,
        item_view::ItemEntry,
    };

    #[tokio::test]
    async fn first_logout_refusal_is_terminal() -> TestResult {
        for result in [None, Some(LogoutResult::Busy)] {
            let mut requests = 0;
            let response = logout_once(async {
                requests += 1;
                Ok(LogoutOutcome {
                    command_id: 1,
                    status: CommandStatus::Rejected,
                    result,
                    result_server_sequence: 1,
                })
            }).await;
            assert!(response.is_err(), "refusal became success: {result:?}");
            assert_eq!(requests, 1);
        }
        Ok(())
    }

    #[test]
    fn quiver_proof_rejects_missing_stale_and_wrong_client_contents() -> TestResult {
        let handle = ItemHandle::new(1).ok_or("test quiver handle")?;
        let other = ItemHandle::new(2).ok_or("test other handle")?;
        let arrow = std::num::NonZeroU32::new(ARROW).ok_or("test arrow definition")?;
        let count = std::num::NonZeroU32::new(ARROWS).ok_or("test stack count")?;
        let entry = ItemEntry {
            appearance_id: 0,
            handle: other,
            item_definition_ref: arrow,
            count,
            sub_type: 0,
        };
        let mut views = ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: handle,
                parent_handle: None,
                capacity: 6,
                entries: vec![],
                browse: None,
            }],
        };
        assert!(check_quiver_view(None, handle, arrow, ARROWS).is_err());
        check_quiver_view(Some(&views), handle, arrow, 0)?;
        assert!(check_quiver_view(Some(&views), handle, arrow, ARROWS).is_err());
        views.views[0].entries.push(entry);
        assert!(check_quiver_view(Some(&views), other, arrow, ARROWS).is_err());
        assert!(check_quiver_view(Some(&views), handle, arrow, ARROWS - 1).is_err());
        let wrong = std::num::NonZeroU32::new(SHIELD).ok_or("test wrong definition")?;
        assert!(check_quiver_view(Some(&views), handle, wrong, ARROWS).is_err());
        check_quiver_view(Some(&views), handle, arrow, ARROWS)?;
        Ok(())
    }
}
