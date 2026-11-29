//! S04a full-row scenario, derived from the matrix/re-audit and the native VIP owner:
//! 1. Admit two ordinary node-boot characters, discover the target's served player name, and
//!    send `Query`; expect an accepted code-1 snapshot with a revisioned list and groups.
//! 2. Send `Add(target name)`; expect code 1 and a following `Query` delta containing exactly
//!    the returned list-local entry number and target name.
//! 3. Send `GroupAdd`, then `Edit(entry, comment, icon, notify, [group])`, `GroupRename`, and
//!    `Query`; expect each accepted code-1 reply and the queried entry/group metadata changes.
//! 4. Send duplicate `Add(target name)` as the refusal path; expect code 3 (ALREADY_LISTED),
//!    one receipt revision, and a following query identical to the pre-refusal view.
//! 5. While the target is admitted, consume the native VIP-presence delta and expect ONLINE;
//!    logout the target and expect OFFLINE, freshly admit it and expect ONLINE plus the login
//!    notification bit. These are server-pushed deltas, not inferred socket state.
//! 6. Logout the watcher, make a fresh admission, and `Query` again; expect the durable entry,
//!    group, comment/icon/notify assignment and revision to match the pre-logout view.
//! 7. Send `GroupRemove` while the entry still uses that group; expect code 1 and a query delta
//!    removing the group from both the catalogue and entry. Remove the entry itself, then logout.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::vip::vip as wire;
use oteryn_protocol_oteryn::vip_presence::Status;
use std::collections::BTreeSet;

const ACTIONS: &[&str] = &[
    "query",
    "add",
    "groups-and-metadata",
    "duplicate-refusal",
    "online-presence",
    "offline-presence",
    "login-notification",
    "fresh-admission-durability",
    "group-remove",
    "entry-remove",
    "logout",
];

#[derive(Default)]
struct Row {
    passed: BTreeSet<&'static str>,
    invalid: bool,
    started: Option<std::time::Instant>,
}

impl Row {
    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if !ACTIONS.contains(&action) || !self.passed.insert(action) {
            self.invalid = true;
            return;
        }
        evidence(&format!(
            "S04A_CHECK step={action} status=PASS observed={observed:?}"
        ));
    }

    fn finish(self, result: TestResult) {
        if let Err(error) = &result {
            evidence(&format!("S04A_GAP status=FAIL observed={error}"));
        }
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("S04A_GAP step={action} observed=not-completed"));
            }
        }
        let complete = !self.invalid && ACTIONS.iter().all(|item| self.passed.contains(item));
        evidence(&format!(
            "e2e_all scenario=S04a.full status={} seconds={:.3}{}",
            if result.is_ok() && complete {
                "CAPTURED"
            } else {
                "FAIL"
            },
            self.started
                .map_or(0.0, |started| started.elapsed().as_secs_f64()),
            result
                .err()
                .map(|error| format!(" evidence={}", compact(&error.to_string())))
                .unwrap_or_default()
        ));
    }
}

fn compact(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:=,".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row {
        started: Some(std::time::Instant::now()),
        ..Row::default()
    };
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => {
            Err("step=deadline observed=timeout-180s need=responsive-VIP-owner-and-relay".into())
        }
    });
}

fn entry_number(item: &serde_json::Value) -> Option<u64> {
    item["entry"].as_u64()
}

fn request(operation: wire::Operation, number: u64, text: &str) -> wire::Request {
    wire::Request {
        operation,
        number,
        text: text.to_owned(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    }
}

async fn command(
    client: &mut DevClientSession,
    request: &wire::Request,
    step: &str,
) -> TestResult<wire::ResultView> {
    let (_, result, _) = super::client_row_s04a::raw(client, request)
        .await
        .map_err(|error| format!("step={step} {error}"))?;
    Ok(result)
}

async fn ok(
    client: &mut DevClientSession,
    request: &wire::Request,
    step: &str,
) -> TestResult<wire::ResultView> {
    let result = command(client, request, step).await?;
    if result.code != 1 {
        return Err(format!(
            "step={step} observed=accepted-code:{}-revision:{} need=code-1-server-reply",
            result.code, result.revision
        )
        .into());
    }
    Ok(result)
}

fn view(result: &wire::ResultView, step: &str) -> TestResult<serde_json::Value> {
    serde_json::from_str(&result.view)
        .map_err(|error| format!("step={step} observed=invalid-view:{error}").into())
}

/// Read the committed starter inventory, including the complete nested tree.
async fn capacity_baseline(
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<(oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity, u64)> {
    use crate::content::ReferenceItemField::Known;
    use crate::content::native_gameplay::ItemProfilesDocument;
    use sqlx::Connection;
    use std::sync::OnceLock;

    static PROFILES: OnceLock<Result<ItemProfilesDocument, String>> = OnceLock::new();
    let profiles = PROFILES.get_or_init(|| {
        let input = super::native_input().map_err(|error| error.to_string())?;
        let profiles = input.item_profiles.as_ref().ok_or("missing pinned item profiles")?;
        serde_json::from_slice(&profiles.bytes).map_err(|error| error.to_string())
    }).as_ref().map_err(String::as_str)?;

    let character = clients.characters[index];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation, 'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_one(&mut database).await?;
    // The S04a starter Sorcerers use the fixed Global capacity curve. See
    // https://tibia.fandom.com/wiki/Capacity and the Newhaven starting-capacity packet.
    let capacity = match vocation.as_str() {
        "none" => 56_000_u64 + 2_000 * u64::try_from(level)?,
        "sorcerer" => 59_000_u64 + 1_000 * u64::try_from(level)?,
        _ => return Err(format!("unexpected S04a starter vocation {vocation}").into()),
    };
    let items = carried_items(clients, index).await?;
    let mut carried = 0_u64;
    for (family, key, revision, quantity, _) in items {
        let record = profiles.records.iter().find(|record| {
            let definition = &record.production_definition;
            definition.family == family && definition.production_key == key
                && definition.revision_ref == revision
        }).ok_or_else(|| format!("missing pinned weight definition {family}/{key}/{revision}"))?;
        let Known(physical) = &record.semantics.physical else {
            return Err(format!("missing pinned physical facts for {key}").into());
        };
        let Known(weight) = physical.weight else {
            return Err(format!("missing pinned weight for {key}").into());
        };
        carried += u64::from(weight) * u64::try_from(quantity)?;
    }
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    let expected = InventoryCapacity::from_carried(capacity, carried)
        .ok_or("invalid committed inventory capacity")?;
    Ok((expected, carried))
}

type CarriedItem = (String, String, String, i64, serde_json::Value);

pub(super) async fn carried_items(
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<Vec<CarriedItem>> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let items = sqlx::query_as(
        "WITH RECURSIVE carried(item_instance_id) AS (
           (SELECT item_instance_id FROM game_item_container_slots
              WHERE character_id=encode($1,'hex')::uuid
            UNION SELECT item_instance_id FROM game_character_equipment_slots
              WHERE character_id=encode($1,'hex')::uuid)
           UNION
           SELECT e.item_instance_id FROM carried c JOIN (
             SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
             UNION ALL SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
           ) e ON e.parent_item_instance_id=c.item_instance_id
         )
         SELECT i.definition_family, i.definition_production_key, i.definition_revision_ref,
                i.quantity::bigint, jsonb_build_array(
                    to_jsonb(i), to_jsonb(pack), to_jsonb(equipped), to_jsonb(entry), to_jsonb(nested)
                )
         FROM carried JOIN game_item_instances i USING (item_instance_id)
         LEFT JOIN game_item_container_slots pack USING (item_instance_id)
         LEFT JOIN game_character_equipment_slots equipped USING (item_instance_id)
         LEFT JOIN game_item_container_entries entry USING (item_instance_id)
         LEFT JOIN game_item_nested_entries nested USING (item_instance_id)
         WHERE i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1
         ORDER BY i.item_instance_id LIMIT 501",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    if items.len() > 500 {
        return Err("S04a carried inventory exceeded its bound".into());
    }
    Ok(items)
}

pub(super) async fn connect_vip(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    let mut client = connect_character(clients, tag, index).await?;
    let first_sequence = client.last_server_sequence().checked_add(1)
        .ok_or("S04a admission sequence overflow")?;
    let (expected, carried) = capacity_baseline(clients, index).await?;
    let mut capacity = harness_support::CapacityAssertions::new(
        client.selected_capabilities(), expected, carried, first_sequence,
    )?;
    let events = client.wait_for_events(Duration::from_secs(5)).await?;
    check_collateral_events(&events)?;
    let mut observed = false;
    for event in events {
        if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
            if observed {
                return Err("duplicate S04a admission capacity".into());
            }
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            observed = true;
        }
    }
    if !observed {
        return Err("first S04a admission update omitted committed capacity".into());
    }
    evidence(&format!("S04A_CAPACITY sequence={first_sequence} expected={expected:?}"));
    Ok(client)
}

pub(super) async fn peer_name(
    client: &mut DevClientSession,
    peer: &mut DevClientSession,
) -> TestResult<String> {
    let identity = *peer
        .world_entities()
        .ok_or("step=discover-target observed=peer-entity-domain-missing")?
        .own_identity();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let entities = client
            .world_entities()
            .ok_or("step=discover-target observed=watcher-entity-domain-missing")?;
        if let Some(name) = entities
            .iter()
            .find(|entity| entity.entity.identity == identity)
            .and_then(|entity| entity.display_name)
        {
            return name.as_str().map(str::to_owned).map_err(|error| {
                format!("step=discover-target observed=invalid-player-name:{error:?}").into()
            });
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            let peer_visible = entities
                .iter()
                .any(|entity| entity.entity.identity == identity);
            return Err(format!(
                "step=discover-target observed=visible-peer-name-missing need=served-player-name peer_visible={peer_visible} watcher={:?} peer={:?} named_capability={}",
                client.world_spatial().actor_position,
                peer.world_spatial().actor_position,
                client.selected_capabilities().contains(
                    &oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2
                ),
            )
            .into());
        }
        let slice = remaining.min(Duration::from_millis(100));
        let (watcher_live, peer_live) =
            tokio::join!(client.service_liveness(slice), peer.service_liveness(slice),);
        watcher_live?;
        peer_live?;
    }
}

async fn wait_presence(
    client: &mut DevClientSession,
    entry: u64,
    name: &str,
    status: Status,
    announce: bool,
    step: &str,
) -> TestResult<oteryn_protocol_oteryn::vip_presence::PresenceEntry> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        let mut matched = None;
        for event in checked_events(client)? {
            if matches!(event, oteryn_dev_client::SessionEvent::InventoryCapacity(_)) {
                return Err(format!("step={step} unexpected capacity change").into());
            }
            let oteryn_dev_client::SessionEvent::VipPresence(delta) = event else {
                continue;
            };
            let [value] = delta.value.entries.as_slice() else {
                // The initial empty presence snapshot can be queued before Add.
                if step == "presence-before-consent" && delta.value.entries.is_empty() && matched.is_none() {
                    continue;
                }
                return Err(format!("step={step} unexpected presence population: {delta:?}").into());
            };
            if value.entry != entry || value.name != name {
                return Err(format!("step={step} unexpected presence identity: {value:?}").into());
            }
            let duration = if value.status == Status::Online { 10_000 } else { 0 };
            if value.confirmed_for_ms != duration {
                return Err(format!("step={step} unexpected presence duration: {value:?}").into());
            }
            if value.status == status && value.announce == announce {
                if matched.replace(value.clone()).is_some() {
                    return Err(format!("step={step} duplicate presence outcome").into());
                }
            } else if value.announce || (value.status == status && step != "login-notification") {
                return Err(format!("step={step} unexpected first publication: {value:?}").into());
            }
        }
        if let Some(value) = matched {
            return Ok(value);
        }
        if tokio::time::Instant::now() >= deadline {
            let current = client.session_mut().vip_presence();
            return Err(format!(
                "step={step} observed=presence-timeout:current={current:?} need=VIP-presence-delta:{status:?}"
            )
            .into());
        }
    }
}

pub(super) fn assert_no_collateral(client: &mut DevClientSession) -> TestResult {
    for event in checked_events(client)? {
        if matches!(event, oteryn_dev_client::SessionEvent::InventoryCapacity(_)) {
            return Err(format!("S04a unexpected capacity publication: {event:?}").into());
        }
        if let oteryn_dev_client::SessionEvent::VipPresence(delta) = event
            && delta.value.entries.iter().any(|entry| entry.announce)
        {
            return Err("S04a unexpected late VIP announcement".into());
        }
    }
    Ok(())
}

fn checked_events(
    client: &mut DevClientSession,
) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("S04a duplicate outcomes: {duplicates:?}").into());
    }
    let events = client.take_events();
    check_collateral_events(&events)?;
    Ok(events)
}

fn check_collateral_events(events: &[oteryn_dev_client::SessionEvent]) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::AchievementEarned(_)
        ) {
            return Err(format!("S04a unexpected collateral update: {event:?}").into());
        }
    }
    Ok(())
}

/// Check the durable row independently of the VIP Query projection.
pub(super) async fn assert_saved_vip(
    clients: &SeamClients<'_>,
    entry: u64,
    group: Option<u64>,
    revision: u64,
    consent: i16,
) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let saved: serde_json::Value = sqlx::query_scalar(
        "WITH vip AS (
           SELECT account_id, world_id, revision FROM game_vip_lists
           WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid
         )
         SELECT jsonb_build_array(
           revision,
           (SELECT jsonb_agg(jsonb_build_array(e.character_id, entry_no, description, icon, notify))
            FROM game_vip_entries e JOIN vip USING (account_id, world_id)),
           (SELECT jsonb_agg(jsonb_build_array(group_no, name))
            FROM game_vip_groups g JOIN vip USING (account_id, world_id)),
           (SELECT jsonb_agg(jsonb_build_array(m.character_id, group_no))
            FROM game_vip_group_members m JOIN vip USING (account_id, world_id)),
           (SELECT jsonb_agg(jsonb_build_array(c.inviter_character_id, c.character_id, c.consent))
            FROM game_vip_consents c JOIN vip USING (account_id, world_id))
         ) FROM vip",
    )
    .bind(&clients.accounts[0])
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let watcher = uuid_text(&clients.characters[0]);
    let peer = uuid_text(&clients.characters[1]);
    let (entries, groups, memberships, consents) = group.map_or(
        (
            serde_json::Value::Null,
            serde_json::Value::Null,
            serde_json::Value::Null,
            serde_json::Value::Null,
        ),
        |group| {
            (
                serde_json::json!([[peer, entry, "node-boot friend", 7, true]]),
                serde_json::json!([[group, "Raid Team"]]),
                serde_json::json!([[peer, group]]),
                serde_json::json!([[watcher, peer, consent]]),
            )
        },
    );
    let expected = serde_json::json!([revision, entries, groups, memberships, consents]);
    if saved != expected {
        return Err(format!("S04a durable VIP mismatch: {saved}").into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_Q_S04A_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 0)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut watcher = connect_vip(clients, 0xb0, 0).await?;
    character_prep::grant_premium(&watcher).await?;
    evidence("FIXTURE row=S04a account=q_s04a input=premium");
    let mut target = connect_vip(clients, 0xb1, 1).await?;
    let watcher_inventory = carried_items(clients, 0).await?;
    let target_inventory = carried_items(clients, 1).await?;
    for capability in [7, 43, 258] {
        if !watcher.selected_capabilities().contains(&capability) {
            return Err(format!(
                "step=admission observed=capability-{capability}-not-selected need=VIP-list-chat-presence"
            )
            .into());
        }
    }
    let name = peer_name(&mut watcher, &mut target).await?;
    evidence("S04A_DIAG step=discover-target observed=served-player-name");

    let initial = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query",
    )
    .await?;
    let initial_view = view(&initial, "query")?;
    if initial_view["entries"] != serde_json::json!([])
        || initial_view["groups"] != serde_json::json!([])
        || initial_view["next_entry"].as_u64() != Some(0)
    {
        return Err("step=query observed=view-not-empty need=fresh-vip-list".into());
    }
    row.pass("query", (initial.revision, &initial_view));

    let added = ok(
        &mut watcher,
        &request(wire::Operation::Add, 0, &name),
        "add",
    )
    .await?;
    if added.number == 0 || initial.revision.checked_add(1) != Some(added.revision) {
        return Err(
            format!("step=add observed=reply:{added:?} need=new-entry-and-revision-delta").into(),
        );
    }
    let entry = added.number;
    let after_add = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-add",
    )
    .await?;
    let after_add_view = view(&after_add, "query-after-add")?;
    if after_add.revision != added.revision
        || after_add_view["groups"] != initial_view["groups"]
        || after_add_view["next_entry"].as_u64() != Some(0)
        || !matches!(after_add_view["entries"].as_array().map(Vec::as_slice),
            Some([item]) if entry_number(item) == Some(entry) && item["name"].as_str() == Some(&name))
    {
        return Err(format!(
            "step=add observed=entry-absent:{after_add_view} need=added-list-delta"
        )
        .into());
    }
    row.pass("add", (entry, added.revision));

    let group = ok(
        &mut watcher,
        &request(wire::Operation::GroupAdd, 0, "Raid Friends"),
        "group-add",
    )
    .await?;
    if !(4..=8).contains(&group.number) || added.revision.checked_add(1) != Some(group.revision) {
        return Err(
            format!("step=group-add observed=reply:{group:?} need=group-local-number").into(),
        );
    }
    let group_number = u8::try_from(group.number).map_err(|_| {
        format!(
            "step=group-add observed=out-of-range-number:{}",
            group.number
        )
    })?;
    let group_readback = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-group-add",
    )
    .await?;
    let group_view = view(&group_readback, "query-after-group-add")?;
    if group_view["groups"] != serde_json::json!([{"group": group.number, "name": "Raid Friends"}])
        || group_view["entries"] != after_add_view["entries"]
        || group_readback.revision != group.revision
    {
        return Err("step=group-add need=exact-new-group-and-unchanged-entry".into());
    }
    let expected_groups = serde_json::json!([group.number]);
    let entry_before = &group_view["entries"][0];
    if entry_before["description"].as_str() != Some("")
        || entry_before["icon"].as_u64() != Some(0)
        || entry_before["notify"].as_bool() != Some(false)
        || entry_before["groups"] != serde_json::json!([])
    {
        return Err("step=edit-entry need=unedited-entry-without-membership".into());
    }
    let edited = ok(
        &mut watcher,
        &wire::Request {
            operation: wire::Operation::Edit,
            number: entry,
            text: "node-boot friend".into(),
            icon: 7,
            notify: true,
            groups: vec![group_number],
        },
        "edit-entry",
    )
    .await?;
    let edit_readback = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-edit",
    )
    .await?;
    let edit_view = view(&edit_readback, "query-after-edit")?;
    let edited_entry = &edit_view["entries"][0];
    if group.revision.checked_add(1) != Some(edited.revision)
        || edit_view["entries"].as_array().map(Vec::len) != Some(1)
        || edited_entry["name"].as_str() != Some(&name)
        || entry_number(edited_entry) != Some(entry)
        || edited_entry["description"].as_str() != Some("node-boot friend")
        || edited_entry["icon"].as_u64() != Some(7)
        || edited_entry["notify"].as_bool() != Some(true)
        || edited_entry["groups"] != expected_groups
        || edit_view["groups"] != group_view["groups"]
        || edit_readback.revision != edited.revision
    {
        return Err("step=edit-entry need=exact-metadata-and-group-membership".into());
    }
    let renamed = ok(
        &mut watcher,
        &request(wire::Operation::GroupRename, group.number, "Raid Team"),
        "group-rename",
    )
    .await?;
    let retained = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-group-edit",
    )
    .await?;
    let retained_view = view(&retained, "query-after-group-edit")?;
    let mut expected_renamed = edit_view;
    expected_renamed["groups"][0]["name"] = "Raid Team".into();
    if renamed.number != group.number
        || edited.revision.checked_add(1) != Some(renamed.revision)
        || retained_view != expected_renamed
        || renamed.revision != retained.revision
    {
        return Err(format!("step=groups-and-metadata observed=view:{retained_view} need=edited-entry-and-renamed-group").into());
    }
    row.pass("groups-and-metadata", (group.number, retained.revision));

    let duplicate = command(
        &mut watcher,
        &request(wire::Operation::Add, 0, &name),
        "duplicate-add-refusal",
    )
    .await?;
    if duplicate.code != 3 || retained.revision.checked_add(1) != Some(duplicate.revision) {
        return Err(format!(
            "step=duplicate-refusal observed=reply:{duplicate:?} need=code-3-one-receipt-revision"
        )
        .into());
    }
    let unchanged = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-refusal",
    )
    .await?;
    if unchanged.revision != duplicate.revision
        || view(&unchanged, "query-after-refusal")? != retained_view
    {
        return Err("step=duplicate-refusal observed=view-changed need=atomic-refusal".into());
    }
    row.pass("duplicate-refusal", duplicate.code);

    wait_presence(
        &mut watcher,
        entry,
        &name,
        Status::Unconfirmed,
        false,
        "presence-before-consent",
    )
    .await?;
    let pending = ok(
        &mut target,
        &request(wire::Operation::Query, 0, ""),
        "target-query-pending-consent",
    )
    .await?;
    let pending_view = view(&pending, "target-query-pending-consent")?;
    let Some([invitation]) = pending_view["consents"].as_array().map(Vec::as_slice) else {
        return Err("step=presence-consent need=one-pending-invitation".into());
    };
    let handle = invitation["handle"]
        .as_u64()
        .filter(|handle| *handle != 0)
        .ok_or("step=presence-consent need=valid-invitation-handle")?;
    if invitation["name"].as_str() != Some("Vip Watcher")
        || invitation["accepted"].as_bool() != Some(false)
    {
        return Err("step=presence-consent need=unaccepted-invitation-from-watcher".into());
    }
    let accepted = ok(
        &mut target,
        &request(wire::Operation::Accept, handle, ""),
        "target-accept-consent",
    )
    .await?;
    let confirmed = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "watcher-query-confirmed-entry",
    )
    .await?;
    let mut confirmed_view = retained_view;
    if confirmed_view["entries"][0]["confirmed"].as_bool() != Some(false) {
        return Err("step=presence-consent need=unconfirmed-list-entry-before-accept".into());
    }
    confirmed_view["entries"][0]["confirmed"] = serde_json::Value::Bool(true);
    if accepted.revision <= pending.revision
        || unchanged.revision.checked_add(1) != Some(confirmed.revision)
        || view(&confirmed, "watcher-query-confirmed-entry")? != confirmed_view
    {
        return Err("step=presence-consent need=exact-confirmed-list-entry".into());
    }
    let online = wait_presence(
        &mut watcher,
        entry,
        &name,
        Status::Online,
        false,
        "online-presence",
    )
    .await?;
    row.pass("online-presence", online);
    harness_support::asserted_logout(&mut target, clients.url).await?;
    assert_no_collateral(&mut target)?;
    let offline = wait_presence(
        &mut watcher,
        entry,
        &name,
        Status::Offline,
        true,
        "offline-presence",
    )
    .await?;
    row.pass("offline-presence", offline);
    drop(target);
    let mut target = connect_vip(clients, 0xb2, 1).await?;
    if carried_items(clients, 1).await? != target_inventory {
        return Err("S04a peer inventory changed after fresh admission".into());
    }
    let login = wait_presence(
        &mut watcher,
        entry,
        &name,
        Status::Online,
        true,
        "login-notification",
    )
    .await?;
    row.pass("login-notification", login);

    let old_session = watcher.join_snapshot().game_session_id;
    assert_no_collateral(&mut watcher)?;
    harness_support::asserted_logout(&mut watcher, clients.url).await?;
    assert_no_collateral(&mut watcher)?;
    drop(watcher);
    let mut watcher = connect_vip(clients, 0xb3, 0).await?;
    if carried_items(clients, 0).await? != watcher_inventory {
        return Err("S04a watcher inventory changed after fresh admission".into());
    }
    if watcher.join_snapshot().game_session_id == old_session {
        return Err(
            "step=fresh-admission-durability observed=session-reused need=fresh-game-session"
                .into(),
        );
    }
    let fresh = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "fresh-query",
    )
    .await?;
    if fresh.revision != confirmed.revision || view(&fresh, "fresh-query")? != confirmed_view {
        return Err(format!(
            "step=fresh-admission-durability observed=reply:{fresh:?} need=identical-durable-view"
        )
        .into());
    }
    assert_saved_vip(clients, entry, Some(group.number), fresh.revision, 2).await?;
    row.pass("fresh-admission-durability", fresh.revision);

    let remove = ok(
        &mut watcher,
        &request(wire::Operation::GroupRemove, group.number, ""),
        "group-remove",
    )
    .await?;
    if fresh.revision.checked_add(1) != Some(remove.revision) {
        return Err(format!(
            "step=group-remove observed=reply:{remove:?} need=revisioned-code-1-delta"
        )
        .into());
    }
    let final_view = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-group-remove",
    )
    .await?;
    let final_value = view(&final_view, "query-after-group-remove")?;
    let mut expected_removed = confirmed_view;
    expected_removed["groups"] = serde_json::json!([]);
    expected_removed["entries"][0]["groups"] = serde_json::json!([]);
    if final_view.revision != remove.revision || final_value != expected_removed {
        return Err(format!(
            "step=group-remove observed=view:{final_value} need=group-and-membership-removed"
        )
        .into());
    }
    row.pass("group-remove", remove.revision);
    let removed = ok(
        &mut watcher,
        &request(wire::Operation::Remove, entry, ""),
        "entry-remove",
    )
    .await?;
    let queried = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "query-after-entry-remove",
    )
    .await?;
    let queried_view = view(&queried, "query-after-entry-remove")?;
    expected_removed["entries"] = serde_json::json!([]);
    if queried_view != expected_removed
        || remove.revision.checked_add(1) != Some(removed.revision)
        || queried.revision != removed.revision
    {
        return Err(
            "step=entry-remove observed=stale-revision-or-listed-entry need=durable-entry-removal"
                .into(),
        );
    }
    let removed_session = watcher.join_snapshot().game_session_id;
    assert_no_collateral(&mut watcher)?;
    harness_support::asserted_logout(&mut watcher, clients.url).await?;
    assert_no_collateral(&mut watcher)?;
    harness_support::asserted_logout(&mut target, clients.url).await?;
    assert_no_collateral(&mut target)?;
    drop(watcher);
    let mut watcher = connect_vip(clients, 0xb4, 0).await?;
    if carried_items(clients, 0).await? != watcher_inventory
        || carried_items(clients, 1).await? != target_inventory
    {
        return Err("S04a carried inventory changed during VIP removal or logout".into());
    }
    let persisted = ok(
        &mut watcher,
        &request(wire::Operation::Query, 0, ""),
        "fresh-query-after-removal",
    )
    .await?;
    if watcher.join_snapshot().game_session_id == removed_session
        || persisted.revision != removed.revision
        || view(&persisted, "fresh-query-after-removal")? != expected_removed
    {
        return Err("step=entry-remove need=exact-empty-list-after-fresh-admission".into());
    }
    assert_saved_vip(clients, entry, None, persisted.revision, 2).await?;
    harness_support::asserted_logout(&mut watcher, clients.url).await?;
    assert_no_collateral(&mut watcher)?;
    row.pass("entry-remove", removed.revision);
    row.pass("logout", "all-accepted");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_vip_lifecycle_removes_the_entry_before_logout() {
        assert!(ACTIONS.ends_with(&["group-remove", "entry-remove", "logout"]));
    }

    #[test]
    fn verdict_needs_every_unique_action() {
        let mut row = Row::default();
        for action in ACTIONS {
            row.pass(action, "test");
        }
        assert!(!row.invalid);
        assert!(ACTIONS.iter().all(|action| row.passed.contains(action)));
        row.pass(ACTIONS[0], "duplicate");
        assert!(row.invalid);
    }

    #[test]
    fn evidence_compaction_is_single_token() {
        assert_eq!(compact("step=x observed=code 5"), "step=x_observed=code_5");
    }
}

#[test]
fn vip_entry_identity_uses_the_served_field() {
    assert_eq!(entry_number(&serde_json::json!({"entry": 42})), Some(42));
}
