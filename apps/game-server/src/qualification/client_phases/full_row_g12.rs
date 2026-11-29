//! Use one authored proficiency catalyst on the equipped weapon, then apply a catalogue perk.
//! Ordinary perks unlock before shaping, which begins at proficiency level 3.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
use oteryn_protocol_oteryn::world_object::{
    self, MapUseTarget, UseDisposition, UseIntent, UseTarget,
};
use std::num::NonZeroU32;

const CATALYST: u32 = 54266;
// Global: https://tibia.fandom.com/wiki/Lesser_Proficiency_Catalyst
const CATALYST_EXPERIENCE: u32 = 5_000;
use oteryn_protocol_oteryn::{weapon_proficiency as catalogue, weapon_proficiency_state as wire};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "proficiency-state-and-perk-selected".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G12.full status={status} seconds={:.3} evidence={detail}",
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
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    require_accepted(command, status)?;
    Ok(payload)
}

fn require_accepted(command: u32, status: CommandStatus) -> TestResult {
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(())
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    let (result, reply, _, _) = logout_once(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={reply}").into());
    }
    Ok(())
}

async fn state(client: &mut DevClientSession, definition: u32) -> TestResult<wire::State> {
    let request = wire::encode_request(definition).ok_or("step=state observed=request-encode")?;
    let payload = accepted(
        client,
        wire::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
        wire::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE,
        &request,
    )
    .await?;
    decode_state(definition, &payload)
}

fn decode_state(definition: u32, payload: &[u8]) -> TestResult<wire::State> {
    let state = wire::State::decode(payload).ok_or("step=state observed=decode-failed")?;
    if state.definition != definition {
        return Err(format!("step=state observed=echo-{}", state.definition).into());
    }
    // Global unlocks ordinary perks with XP. Replacing a perk is a separate
    // operation, available from proficiency level 3.
    if state.slots.iter().any(Option::is_some) {
        return Err("step=state observed=unexpected-shaped-slot".into());
    }
    Ok(state)
}

async fn catalogue_page(
    client: &mut DevClientSession,
    offset: u32,
) -> TestResult<catalogue::ProficiencyCataloguePage> {
    let payload = accepted(
        client,
        catalogue::CAPABILITY_WEAPON_PROFICIENCY_V1,
        catalogue::COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        &offset.to_be_bytes(),
    )
    .await?;
    let page = catalogue::ProficiencyCataloguePage::decode(&payload)
        .ok_or("step=catalogue observed=decode-failed")?;
    if page.offset != offset || page.entries.is_empty() {
        return Err(format!(
            "step=catalogue observed=page-offset:{};expected:{offset};entries:{}",
            page.offset,
            page.entries.len()
        )
        .into());
    }
    Ok(page)
}

async fn weapon_entry(
    client: &mut DevClientSession,
    definitions: &[u32],
    check_page_zero_state: bool,
) -> TestResult<catalogue::ProficiencyCatalogueEntry> {
    let index = provisioning::item_index()?;
    let keys: Vec<_> = definitions
        .iter()
        .filter_map(|&reference| index.definition_at(NonZeroU32::new(reference)?))
        .map(|(key, _)| key)
        .collect();
    let data = oteryn_gameplay_content::content::import_committed_weapon_proficiency_data()?;
    let position = data
        .bindings()
        .keys()
        .position(|key| keys.contains(&key.as_str()))
        .ok_or_else(|| format!("step=catalogue observed=no-authored-track-for:{definitions:?}"))?;
    let page_size = catalogue::PROFICIENCY_CATALOGUE_PAGE_SIZE;
    let offset = u32::try_from(position / page_size * page_size)?;
    let first = catalogue_page(client, 0).await?;
    let expected_first = data
        .bindings()
        .keys()
        .take(page_size)
        .map(|key| {
            let definition = index
                .revision(key)
                .and_then(|revision| index.definition_ref("Item", key, revision))
                .map_or(0, NonZeroU32::get);
            (key.as_str(), definition)
        });
    if !first
        .entries
        .iter()
        .map(|entry| (entry.weapon.as_str(), entry.definition))
        .eq(expected_first)
    {
        return Err("step=catalogue observed=page-zero-identities-mismatch".into());
    }
    if check_page_zero_state {
        let mut checked = 0;
        for entry in first.entries.iter().filter(|entry| entry.definition != 0) {
            state(client, entry.definition).await?;
            checked += 1;
        }
        evidence(&format!("G12_CHECK step=page-zero-state checked={checked}"));
    }
    let page = if offset == 0 {
        first
    } else {
        let page = catalogue_page(client, offset).await?;
        if page.total != first.total {
            return Err("step=catalogue observed=page-total-changed".into());
        }
        page
    };
    page.entries
        .into_iter()
        .find(|entry| definitions.contains(&entry.definition))
        .ok_or_else(|| {
            format!("step=catalogue observed=no-served-track-for:{definitions:?}").into()
        })
}

fn catalyst_quantity(client: &DevClientSession, catalyst: NonZeroU32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("step=inventory observed=absent")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == catalyst)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

async fn earn_experience(
    client: &mut DevClientSession,
    catalyst: NonZeroU32,
    definition: u32,
) -> TestResult {
    let inventory = client.inventory().ok_or("step=inventory observed=absent")?;
    let source = inventory
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == catalyst)
        .ok_or("step=fixture observed=catalyst-missing")?;
    let weapon = inventory
        .equipment
        .iter()
        .find(|entry| entry.item.item_definition_ref.get() == definition)
        .ok_or("step=fixture observed=weapon-not-equipped")?;
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(weapon.item.handle)),
        use_with_position: None,
    })
    .map_err(|error| format!("step=catalyst observed=request-encode:{error:?}"))?;
    let session = client.session_mut();
    let command_id = session.next_command_id();
    let reply = session.world_context_use(&payload).await.map_err(|error| {
        format!(
            "step=catalyst command_id={command_id} last_server_sequence={} observed={error}",
            session.last_server_sequence()
        )
    })?;
    let result = world_object::decode_use_result(&reply.payload)
        .map_err(|error| format!("step=catalyst observed=reply-decode:{error:?}"))?;
    if reply.status != CommandStatus::Accepted || result != UseDisposition::Committed {
        return Err(format!("step=catalyst observed={:?}/{result:?}", reply.status).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while catalyst_quantity(client, catalyst)? != 0 {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=catalyst observed=unit-not-consumed".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

// Global Weapon Proficiency: standard unlock is 1,750 XP. The Scorcher
// level one offers 2 mana on hit.
fn check_scorcher_offer(entry: &catalogue::ProficiencyCatalogueEntry) -> TestResult {
    if entry.weapon != "oteryn:item.tibia.i21348"
        || entry.thresholds[0] != 1_750
        || entry.levels.len() != 3
        || entry.levels[0].perks != ["mana on hit (value: 2/1)"]
    {
        return Err(format!(
            "step=perk observed=wrong-scorcher-offer weapon={} threshold={} first={:?}",
            entry.weapon,
            entry.thresholds[0],
            entry.levels.first()
        )
        .into());
    }
    Ok(())
}

fn has_exact_selection(entry: &catalogue::ProficiencyCatalogueEntry) -> bool {
    entry
        .levels
        .iter()
        .map(|slot| slot.selected)
        .eq([Some(0), None, None])
}

async fn body(
    client: &mut DevClientSession,
    catalyst: NonZeroU32,
) -> TestResult<(u32, u8, u64, u32)> {
    let definitions: Vec<_> = client
        .inventory()
        .ok_or("step=inventory observed=absent")?
        .equipment
        .iter()
        .filter(|entry| {
            use oteryn_protocol_oteryn::item_view::EquipmentSlot;
            matches!(
                entry.slot,
                EquipmentSlot::LeftHand | EquipmentSlot::RightHand
            )
        })
        .map(|entry| entry.item.item_definition_ref.get())
        .collect();
    let equipped = provisioning::item_reference(&provisioning::item_index()?, 21348)?.get();
    if !definitions.contains(&equipped) {
        return Err("step=fixture observed=scorcher-not-equipped".into());
    }
    let initial = weapon_entry(client, &[equipped], true).await?;
    state(client, initial.definition).await?;
    check_scorcher_offer(&initial)?;
    evidence(&format!(
        "G12_CHECK step=initial-track definition={} experience={}",
        initial.definition, initial.experience
    ));
    if initial.experience != 0 || initial.levels.iter().any(|slot| slot.selected.is_some()) {
        return Err("step=fixture observed=existing-proficiency".into());
    }
    earn_experience(client, catalyst, initial.definition).await?;
    evidence("G12_CHECK step=catalyst-committed-and-debited");
    let entry = weapon_entry(client, &[initial.definition], false).await?;
    if entry.experience != CATALYST_EXPERIENCE {
        return Err(format!(
            "step=catalyst observed=xp:{};expected:{CATALYST_EXPERIENCE}",
            entry.experience
        )
        .into());
    }
    let level = 0;
    check_scorcher_offer(&entry)?;
    if entry.levels.iter().any(|slot| slot.selected.is_some()) {
        return Err("step=perk observed=selection-before-command".into());
    }
    let expected = [Some(0), None, None];
    let before = state(client, entry.definition).await?;
    let request = catalogue::SelectPerkRequest {
        definition: std::num::NonZeroU32::new(entry.definition).ok_or("step=perk observed=zero")?,
        level,
        perk: Some(0),
    };
    evidence(&format!(
        "G12_CHECK step=select level={level} experience={}",
        entry.experience
    ));
    let payload = accepted(
        client,
        catalogue::CAPABILITY_WEAPON_PROFICIENCY_V1,
        catalogue::COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
        &request.encode(),
    )
    .await?;
    let reply = catalogue::SelectPerkReply::decode(&payload)
        .ok_or("step=perk observed=reply-decode-failed")?;
    if reply.result != catalogue::SelectPerkResult::Accepted || reply.selections != expected {
        return Err(format!(
            "step=perk observed=reply:{:?}-selections:{:?}",
            reply.result, reply.selections
        )
        .into());
    }
    let after = state(client, entry.definition).await?;
    if after.revision <= before.revision {
        return Err(format!(
            "step=perk observed=revision:{}->{} needed=state-revision-advance",
            before.revision, after.revision
        )
        .into());
    }
    let selected = weapon_entry(client, &[entry.definition], false).await?;
    if selected.experience != entry.experience || !has_exact_selection(&selected) {
        return Err("step=perk observed=live-catalogue-selection-or-experience-mismatch".into());
    }
    check_scorcher_offer(&selected)?;
    Ok((entry.definition, level, after.revision, entry.experience))
}

async fn check_no_nested_containers(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};
    let entries = client
        .inventory()
        .ok_or("step=inventory observed=absent")?
        .entries
        .clone();
    for entry in entries {
        let outcome = client
            .session_mut()
            .container_view(ContainerViewIntent::Open {
                handle: entry.handle,
                replace_view: None,
            })
            .await?;
        if outcome != Some(ContainerViewOutcome::NotAContainer) {
            return Err(format!(
                "step=inventory observed=nested-container-probe:{outcome:?} item={}",
                entry.item_definition_ref
            )
            .into());
        }
    }
    Ok(())
}

fn check_item_frames(
    client: &mut DevClientSession,
    before: &CharacterInventory,
    expected: &CharacterInventory,
) -> TestResult {
    if !client.take_duplicate_outcomes().is_empty() {
        return Err("step=inventory observed=duplicate-command-reply".into());
    }
    check_item_publications(client.take_events(), before, expected)?;
    if client.inventory() != Some(expected) {
        return Err("step=inventory observed=missing-exact-catalyst-debit".into());
    }
    evidence("G12_CHECK step=inventory-through-logout exact-catalyst-debit");
    Ok(())
}

fn check_item_publications(
    events: impl IntoIterator<Item = SessionEvent>,
    before: &CharacterInventory,
    expected: &CharacterInventory,
) -> TestResult {
    let mut consumed = false;
    for event in events {
        match event {
            SessionEvent::Inventory(delta) if !consumed && delta.value == *expected => {
                consumed = true;
            }
            SessionEvent::Inventory(delta) if !consumed && delta.value == *before => {}
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_) => {
                return Err("step=inventory observed=collateral-or-late-item-frame".into());
            }
            _ => {}
        }
    }
    if !consumed {
        return Err("step=inventory observed=missing-exact-catalyst-debit".into());
    }
    Ok(())
}

fn same_inventory_contents(a: &CharacterInventory, b: &CharacterInventory) -> bool {
    let contents = |item: &ItemEntry| {
        (
            item.item_definition_ref,
            item.count,
            item.sub_type,
            item.appearance_id,
        )
    };
    a.main_backpack.as_ref().map(contents) == b.main_backpack.as_ref().map(contents)
        && a.entries
            .iter()
            .map(contents)
            .eq(b.entries.iter().map(contents))
        && a.equipment
            .iter()
            .map(|entry| (entry.slot, contents(&entry.item)))
            .eq(b
                .equipment
                .iter()
                .map(|entry| (entry.slot, contents(&entry.item))))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "G12",
        "one Lesser Proficiency Catalyst 54266",
        "earn the first ordinary proficiency perk through item use",
    );
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_G12_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let catalyst = provisioning::item_reference(&provisioning::item_index()?, CATALYST)?;
    let mut preparation = connect_character(clients, 0x71, 0).await?;
    if catalyst_quantity(&preparation, catalyst)? != 0 {
        return Err("step=fixture observed=existing-catalyst".into());
    }
    request_fixture_control(
        uuid_text(preparation.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "g12-catalyst".to_owned(),
    )
    .await?;
    finish(&mut preparation).await?;
    drop(preparation);

    let mut client = connect_character(clients, 0x72, 0).await?;
    if catalyst_quantity(&client, catalyst)? != 1 {
        return Err("step=fixture observed=expected-exactly-one-served-catalyst".into());
    }
    let before = client
        .inventory()
        .ok_or("step=inventory observed=absent")?
        .clone();
    let mut expected = before.clone();
    expected
        .entries
        .retain(|entry| entry.item_definition_ref != catalyst);
    client.take_events();
    check_no_nested_containers(&mut client).await?;
    let outcome = verdict::observe(body(&mut client, catalyst)).await;
    let closed = verdict::observe(finish(&mut client)).await;
    let (definition, level, revision, experience) = outcome?;
    closed?;
    check_item_frames(&mut client, &before, &expected)?;
    drop(client);

    let mut fresh = connect_character(clients, 0x73, 0).await?;
    check_no_nested_containers(&mut fresh).await?;
    let durable = verdict::observe(durable_selection(
        &mut fresh, definition, level, revision, experience, catalyst,
    ))
    .await;
    let closed = verdict::observe(finish(&mut fresh)).await;
    durable?;
    closed?;
    let relog = fresh
        .inventory()
        .ok_or("step=relog observed=inventory-absent")?;
    if !same_inventory_contents(&expected, relog) {
        return Err("step=relog observed=collateral-inventory-change".into());
    }
    if !fresh.take_duplicate_outcomes().is_empty() {
        return Err("step=relog observed=duplicate-command-reply".into());
    }
    if fresh.take_events().iter().any(|event| {
        matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        )
    }) {
        return Err("step=relog observed=unexpected-item-frame".into());
    }
    Ok(())
}

/// After relog the committed selection and the state revision must still be there.
async fn durable_selection(
    client: &mut DevClientSession,
    definition: u32,
    level: u8,
    revision: u64,
    experience: u32,
    catalyst: NonZeroU32,
) -> TestResult {
    let entry = weapon_entry(client, &[definition], false).await?;
    if entry.experience != experience || catalyst_quantity(client, catalyst)? != 0 {
        return Err("step=relog observed=catalyst-debit-or-proficiency-lost".into());
    }
    check_scorcher_offer(&entry)?;
    if !has_exact_selection(&entry) {
        return Err(format!("step=relog observed=wrong-selection-vector-for-level-{level}").into());
    }
    let after = state(client, definition).await?;
    if after.revision != revision {
        return Err(format!(
            "step=relog observed=revision:{} needed=exactly:{revision}",
            after.revision
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_second_catalyst_debit_publication() -> TestResult {
        use oteryn_dev_client::native_session::AppliedDelta;

        let expected = CharacterInventory::default();
        let before = CharacterInventory {
            entries: vec![ItemEntry {
                appearance_id: 7,
                handle: std::num::NonZeroU64::MIN,
                item_definition_ref: NonZeroU32::MIN,
                count: NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..Default::default()
        };
        let debit = |sequence| SessionEvent::Inventory(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: expected.clone(),
        });
        check_item_publications([debit(1)], &before, &expected)?;
        assert!(check_item_publications([debit(1), debit(2)], &before, &expected).is_err());
        Ok(())
    }

    #[test]
    fn relog_inventory_compares_contents_and_slots_across_new_handles() -> TestResult {
        let item = |handle, count| -> TestResult<ItemEntry> {
            Ok(ItemEntry {
                appearance_id: 7,
                handle: std::num::NonZeroU64::new(handle).ok_or("missing handle")?,
                item_definition_ref: NonZeroU32::new(42).ok_or("missing definition")?,
                count: NonZeroU32::new(count).ok_or("missing count")?,
                sub_type: 0,
            })
        };
        let expected = CharacterInventory {
            entries: vec![item(1, 2)?],
            ..Default::default()
        };
        let mut relog = CharacterInventory {
            entries: vec![item(2, 2)?],
            ..Default::default()
        };
        assert!(same_inventory_contents(&expected, &relog));
        relog.entries[0] = item(2, 3)?;
        assert!(!same_inventory_contents(&expected, &relog));
        Ok(())
    }

    #[test]
    fn first_catalogue_rejection_and_wrong_state_echo_fail() -> TestResult {
        assert!(
            require_accepted(
                catalogue::COMMAND_TYPE_PROFICIENCY_CATALOGUE,
                CommandStatus::Rejected
            )
            .is_err()
        );
        let state = wire::State {
            definition: 42,
            revision: 0,
            slots: [None, None],
            modify_dust: [0; 2],
            rank_dust: [0; 10],
            reshape_dust: 0,
            clear_dust: 0,
            orbs: 0,
        };
        let bytes = state.encode().ok_or("state encode failed")?;
        assert_eq!(decode_state(42, &bytes)?, state);
        assert!(decode_state(43, &bytes).is_err());
        assert!(decode_state(42, &bytes[..4]).is_err());
        Ok(())
    }

    #[test]
    fn rejects_wrong_scorcher_threshold_offer_and_extra_selection() -> TestResult {
        let mut entry = catalogue::ProficiencyCatalogueEntry {
            definition: 1,
            weapon: "oteryn:item.tibia.i21348".into(),
            name: "The Scorcher".into(),
            experience: 5_000,
            thresholds: [1_750; 9],
            levels: vec![
                catalogue::ProficiencyCatalogueLevel {
                    selected: None,
                    perks: vec!["mana on hit (value: 2/1)".into()],
                };
                3
            ],
        };
        check_scorcher_offer(&entry)?;
        entry.thresholds[0] = 1_751;
        assert!(check_scorcher_offer(&entry).is_err());
        entry.thresholds[0] = 1_750;
        entry.levels[0].perks[0] = "wrong perk".into();
        assert!(check_scorcher_offer(&entry).is_err());
        entry.levels[0].selected = Some(0);
        assert!(has_exact_selection(&entry));
        entry.levels[1].selected = Some(0);
        assert!(!has_exact_selection(&entry));
        Ok(())
    }

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }
}
