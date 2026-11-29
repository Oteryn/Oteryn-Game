//! W19d ordinary USE of carried outfit acquisition items.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{appearance, world_object as use_wire};
use std::collections::BTreeMap;
use std::num::NonZeroU32;

const SPARKION_TOKEN: u32 = 23538;
const SPARKION_MOUNT: &str = "oteryn:content.mount.sparkion_mount";
const ADDON_DOLL: u32 = 6579;
const AFFLICTED_OUTFIT_PIECE: u32 = 12551;
const PROBES: [(&str, u32); 2] = [
    ("addon doll", ADDON_DOLL),
    ("afflicted outfit item", AFFLICTED_OUTFIT_PIECE),
];
const AFFLICTED_PIECES: [u32; 6] = [12551, 12552, 12553, 12554, 12555, 12556];
const DOLL_COMMAND_WINDOW: u64 = 1024;
// TibiaWiki Citizen Outfits supplies both looks and the first addon.
// Crystal 201189f8 addon_doll.lua supplies the Citizen draw slot and feedback.
const CITIZEN_KEYS: [&str; 2] = [
    "oteryn:outfit.citizen",
    "oteryn:content.outfit.citizen_outfits",
];
const AFFLICTED_GRANT: (&str, u32) = (
    "oteryn:item-grant.outfit.430-431.base",
    AFFLICTED_OUTFIT_PIECE,
);
const CITIZEN_GRANT: (&str, u32) = ("oteryn:item-grant.outfit.128-136.addon1", ADDON_DOLL);
// Global Sparkion look 883 maps to Crystal 201189f8 mount number 94.
const SPARKION_GRANT: (&str, u32) = ("oteryn:item-grant.mount.94", SPARKION_TOKEN);
const COWBOY: &str = "oteryn:achievement/natural_born_cowboy";
const VORTEX: &str = "oteryn:achievement/vortex_tamer";
#[path = "e2e_w19d.rs"]
mod e2e_w19d;
const NEEDED: &str = "needed:outfit-or-mount-item-6579-or-12551-in-inventory;no-npc-seller(content/services/trade);drops-only-from-high-level-creatures(content/loot)";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    // The duplicate can require hundreds of read-only exchanges before its single USE.
    let result =
        verdict::indexed_timeout(Duration::from_secs(900), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "afflicted-six-pieces-addon-doll-and-sparkion-mount-durable".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    if status == "PASS" {
        evidence("e2e_capture scenario=W19d.client status=CAPTURED");
    } else {
        evidence("e2e_all scenario=W19d.client status=FAIL evidence=server-journey-failed");
    }
    evidence(&format!(
        "e2e_all scenario=W19d.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(400)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut result = BTreeMap::new();
    for entry in &client
        .inventory()
        .ok_or("step=admit observed=no-inventory")?
        .entries
    {
        *result.entry(entry.item_definition_ref.get()).or_default() += u64::from(entry.count.get());
    }
    Ok(result)
}

async fn use_by_definition(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<(CommandStatus, use_wire::UseDisposition)> {
    let payload = use_wire::encode_item_use_intent(&use_wire::UseIntent {
        target: use_wire::UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("step=use observed=encode-{error:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    let (body, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|error| format!("step=refused-use observed=refusal-detail-{error:?}"))?;
    let disposition = use_wire::decode_use_result(body)
        .map_err(|error| format!("step=refused-use observed=decode-{error:?}"))?;
    evidence(&format!(
        "W19D_USE_BY_DEFINITION command_id={} server_sequence={} reference={reference} status={:?} disposition={disposition:?}",
        reply.command_id, reply.server_sequence, reply.status,
    ));
    Ok((reply.status, disposition))
}

async fn relog(
    client: DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<DevClientSession> {
    let old_session = client.join_snapshot().game_session_id;
    logout(client, clients).await?;
    let fresh = connect_character(clients, 0xd4, 0).await?;
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("step=relog observed=reused-session".into());
    }
    Ok(fresh)
}

async fn logout(mut client: DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok(())
}

async fn relog_after_use(
    client: DevClientSession,
    clients: &SeamClients<'_>,
    expected: oteryn_dev_client::CharacterInventory,
    consumed: &[u32],
) -> TestResult<DevClientSession> {
    let previous = client.join_snapshot().game_session_id;
    finish_item_use(client, clients, expected, consumed).await?;
    let fresh = connect_character(clients, 0xd4, 0).await?;
    if fresh.join_snapshot().game_session_id == previous {
        return Err("step=relog observed=reused-session".into());
    }
    Ok(fresh)
}

async fn finish_item_use(
    mut client: DevClientSession,
    clients: &SeamClients<'_>,
    mut expected: oteryn_dev_client::CharacterInventory,
    consumed: &[u32],
) -> TestResult {
    let index = provisioning::item_index()?;
    for id in consumed {
        let reference = provisioning::item_reference(&index, *id)?;
        expected
            .entries
            .retain(|item| item.item_definition_ref != reference);
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&expected) {
        return Err("step=use-custody observed=wrong-inventory-through-logout".into());
    }
    for event in client.take_events() {
        use oteryn_dev_client::{ChatLine, SessionEvent};
        let unexpected = match &event {
            SessionEvent::AchievementEarned(_) => true,
            SessionEvent::ChatLine(delta) => match &delta.value {
                ChatLine::Local { text, .. }
                | ChatLine::Private { text, .. }
                | ChatLine::System { text } => matches!(
                    text.as_str(),
                    "You have restored an outfit."
                        | "You already have this outfit with this addon."
                        | "You received the Citizen outfit with addon 1!"
                        | "You receive the permission to ride a sparkion."
                ),
                _ => false,
            },
            _ => false,
        };
        if unexpected {
            return Err(format!(
                "step=use-custody observed=late-feedback-or-achievement {event:?}"
            )
            .into());
        }
    }
    Ok(())
}

fn wire_inventory(client: &DevClientSession) -> TestResult<oteryn_dev_client::CharacterInventory> {
    Ok(client
        .inventory()
        .ok_or("step=use-custody observed=missing-inventory")?
        .clone())
}

async fn verify_male_catalogue(
    clients: &SeamClients<'_>,
    previous_session: crate::foundation::GameSessionId,
    expected: &BTreeMap<String, (u32, u8)>,
    mounts: &[String],
) -> TestResult<crate::foundation::GameSessionId> {
    let mut witness = connect_character(clients, 0xd4, 0).await?;
    let session = witness.join_snapshot().game_session_id;
    if session == previous_session
        || &outfits(&mut witness)? != expected
        || appearance_snapshot(&mut witness)?.catalogue.mounts != mounts
    {
        return Err("step=male-outfit-catalogue observed=wrong-outfit-or-mounts".into());
    }
    logout(witness, clients).await?;
    Ok(session)
}

fn appearance_snapshot(client: &mut DevClientSession) -> TestResult<appearance::Snapshot> {
    let state = client
        .session_mut()
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("step=appearance observed=no-admission-catalogue")?;
    appearance::Snapshot::decode(&state.payload)
        .map_err(|error| format!("step=appearance observed={error:?}").into())
}

fn outfits(client: &mut DevClientSession) -> TestResult<BTreeMap<String, (u32, u8)>> {
    let mut result = BTreeMap::new();
    for entry in appearance_snapshot(client)?.catalogue.outfits {
        if result
            .insert(entry.key, (entry.look_type, entry.permitted_addons))
            .is_some()
        {
            return Err("step=appearance observed=duplicate-outfit-entry".into());
        }
    }
    if result.is_empty() {
        return Err("step=appearance observed=empty-outfits".into());
    }
    Ok(result)
}

async fn expect_item_use(
    client: &mut DevClientSession,
    reference: NonZeroU32,
    expected: use_wire::UseDisposition,
) -> TestResult {
    let mut candidates = client
        .inventory()
        .ok_or("step=use observed=no-inventory")?
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == reference);
    let handle = candidates
        .next()
        .ok_or("step=use observed=no-handle")?
        .handle;
    if candidates.next().is_some() {
        return Err("step=use observed=ambiguous-handle".into());
    }
    let reply = client.use_item(handle).await?;
    evidence(&format!(
        "W19D_USE command_id={} server_sequence={} reference={reference} status={:?} disposition={:?}",
        reply.command_id, reply.result_server_sequence, reply.status, reply.disposition
    ));
    require_mechanic_acceptance(reply.status, "W19d item USE")?;
    if reply.disposition != expected {
        return Err(format!("step=use reference={reference} observed={reply:?}").into());
    }
    Ok(())
}

fn citizen_addon(
    before: &BTreeMap<String, (u32, u8)>,
    look: u32,
) -> TestResult<BTreeMap<String, (u32, u8)>> {
    let mut expected = before.clone();
    for key in CITIZEN_KEYS {
        if expected.insert(key.to_owned(), (look, 1)) != Some((look, 0)) {
            return Err(format!("step=doll observed=wrong-citizen-baseline key={key}").into());
        }
    }
    Ok(expected)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CarriedItem {
    identity: sqlx::types::Uuid,
    key: String,
    state: serde_json::Value,
    location: serde_json::Value,
}

async fn carried_items(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult<Vec<CarriedItem>> {
    let rows: Vec<(
        sqlx::types::Uuid,
        String,
        serde_json::Value,
        serde_json::Value,
    )> = sqlx::query_as(
        "WITH RECURSIVE locations(id, location) AS (
           SELECT item_instance_id, to_jsonb(s) FROM game_item_container_slots s
               WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(e) FROM game_character_equipment_slots e
               WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(e) FROM game_item_container_entries e
               WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           UNION ALL
           SELECT n.item_instance_id, to_jsonb(n) FROM game_item_nested_entries n
               JOIN locations p ON p.id=n.parent_item_instance_id
               WHERE n.world_id=encode($2,'hex')::uuid
         )
         SELECT l.id, i.definition_production_key, to_jsonb(i), l.location
         FROM locations l JOIN game_item_instances i ON i.item_instance_id=l.id
         ORDER BY l.id",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(identity, key, state, location)| CarriedItem {
            identity,
            key,
            state,
            location,
        })
        .collect())
}

async fn custody_before(clients: &SeamClients<'_>) -> TestResult<Vec<CarriedItem>> {
    use sqlx::Connection as _;
    carried_items(
        &mut sqlx::PgConnection::connect(clients.url).await?,
        clients,
    )
    .await
}

async fn assert_custody(
    clients: &SeamClients<'_>,
    mut before: Vec<CarriedItem>,
    consumed: &[u32],
) -> TestResult {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    for id in consumed {
        let key = format!("oteryn:item.tibia.i{id}");
        let matches: Vec<_> = before.iter().filter(|item| item.key == key).collect();
        let [source] = matches.as_slice() else {
            return Err(
                format!("step=custody item={id} observed=missing-or-ambiguous-source").into(),
            );
        };
        let identity = source.identity;
        let retired: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_item_instances
             WHERE item_instance_id=$1 AND lifecycle=2 AND quantity=0)",
        )
        .bind(identity)
        .fetch_one(&mut db)
        .await?;
        if !retired {
            return Err(
                format!("step=custody item={id} identity={identity} observed=not-retired").into(),
            );
        }
        before.retain(|item| item.identity != identity);
    }
    let after = carried_items(&mut db, clients).await?;
    if after != before {
        return Err(format!("step=custody observed=collateral-item-or-location-change expected={before:?} actual={after:?}").into());
    }
    Ok(())
}

async fn doll_source(clients: &SeamClients<'_>) -> TestResult<[u8; 16]> {
    let carried = custody_before(clients).await?;
    let sources: Vec<_> = carried
        .iter()
        .filter(|item| item.key == "oteryn:item.tibia.i6579")
        .collect();
    let [source] = sources.as_slice() else {
        return Err("step=doll observed=missing-or-ambiguous-input-instance".into());
    };
    if source.state["quantity"] != 1
        || source.location.get("character_id").is_none()
        || source.location.get("parent_item_instance_id").is_none()
    {
        return Err("step=doll observed=wrong-input-location-or-quantity".into());
    }
    Ok(*source.identity.as_bytes())
}

fn is_citizen_addon_draw(
    client: &DevClientSession,
    source: [u8; 16],
    command: u64,
) -> TestResult<bool> {
    let session = *client.join_snapshot().game_session_id.as_bytes();
    use sha2::{Digest, Sha256};

    let draw = |domain: u8, upper: u64| {
        (0_u32..=u32::MAX)
            .find_map(|counter| {
                let mut hash = Sha256::new();
                hash.update(b"oteryn:reward-bag-draw:v1");
                hash.update(session);
                hash.update(command.to_be_bytes());
                hash.update(source);
                hash.update([domain]);
                hash.update(counter.to_be_bytes());
                let bytes: [u8; 8] = hash.finalize()[..8].try_into().ok()?;
                let value = u64::from_be_bytes(bytes);
                (value < u64::MAX - u64::MAX % upper).then_some(value % upper)
            })
            .ok_or("step=doll observed=draw-exhausted")
    };
    Ok(draw(224, 44)? == 0 && draw(225, 2)? == 0)
}

async fn plan_citizen_doll_use(client: &mut DevClientSession, source: [u8; 16]) -> TestResult {
    use oteryn_protocol_oteryn::server_info;

    let first = client.next_command_id();
    let mut scheduled = None;
    for command in first..first + DOLL_COMMAND_WINDOW {
        if is_citizen_addon_draw(client, source, command)? {
            scheduled = Some(command);
            break;
        }
    }
    let scheduled = scheduled.ok_or("step=doll-duplicate observed=no-owned-draw-in-window")?;
    // Schedule the command before sending any USE for this doll. Read-only catalogue
    // queries advance command IDs without consuming the inventory USE allowance.
    let query = server_info::Query::Quests;
    let payload = query
        .encode()
        .ok_or("step=doll-duplicate-sequence observed=bad-query")?;
    let mut baseline = None;
    for command in first..scheduled {
        let response = client
            .session_mut()
            .gated_command(
                server_info::CAPABILITY_SERVER_INFO_V1,
                server_info::COMMAND_TYPE_SERVER_INFO_QUERY,
                &payload,
            )
            .await?;
        if response.status != CommandStatus::Accepted {
            evidence(&format!(
                "W19D_DRAW_PREPARATION_REFUSAL command_id={} server_sequence={} status={:?} payload={:?}",
                response.command_id, response.server_sequence, response.status, response.payload,
            ));
        }
        require_mechanic_acceptance(response.status, "W19d read-only sequence preparation")?;
        let reply = server_info::Reply::decode(&response.payload)
            .ok_or("step=doll-duplicate-sequence observed=bad-query-response")?;
        if !reply.matches(&query)
            || baseline.as_ref().is_some_and(|prior| prior != &reply)
            || response.command_id != command
            || client.next_command_id() != command + 1
        {
            return Err(format!(
                "step=doll-duplicate-sequence command={command} observed=unexpected-query-result"
            )
            .into());
        }
        baseline.get_or_insert(reply);
        if (command - first).is_multiple_of(32) {
            evidence(&format!(
                "W19D_DRAW_PREPARATION_CHECK PASS command={command} scheduled={scheduled}"
            ));
        }
    }
    Ok(())
}

fn private_feedback(client: &DevClientSession, expected: &str) -> oteryn_dev_client::ChatLine {
    use oteryn_dev_client::ChatLine;
    if client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::chat::CAPABILITY_CHAT_SYSTEM_MESSAGE_V1)
    {
        ChatLine::System {
            text: expected.into(),
        }
    } else {
        ChatLine::Private {
            speaker_name: "Game".into(),
            text: expected.into(),
        }
    }
}

async fn require_feedback(
    client: &mut DevClientSession,
    before: u64,
    step: &str,
    matches_message: impl Fn(&oteryn_dev_client::ChatLine) -> bool,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let events = client.wait_for_events(Duration::from_secs(3)).await?;
            let lines: Vec<_> = events
                .into_iter()
                .filter_map(|event| match event {
                    oteryn_dev_client::SessionEvent::ChatLine(delta)
                        if delta.server_sequence > before =>
                    {
                        Some(delta.value)
                    }
                    _ => None,
                })
                .collect();
            match lines.as_slice() {
                [] => continue,
                [line] if matches_message(line) => return Ok::<(), Box<dyn std::error::Error>>(()),
                _ => return Err(format!("step={step} observed=wrong-feedback {lines:?}").into()),
            }
        }
    })
    .await
    .map_err(|_| {
        format!("step={step} observed=missing-exact-feedback after_sequence={before}")
    })??;
    Ok(())
}

async fn vortex_progress(clients: &SeamClients<'_>) -> TestResult<i64> {
    use sqlx::Connection as _;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT progress FROM game_character_achievement_progress
         WHERE character_id = encode($1, 'hex')::uuid AND achievement_key = $2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(VORTEX)
    .fetch_optional(&mut connection)
    .await?;
    Ok(count.unwrap_or(0))
}

async fn fixture_item(client: &DevClientSession, id: u32) -> TestResult {
    evidence(&format!("FIXTURE row=W19d.full item={id} quantity=1"));
    character_prep::grant_item(client, id, 1).await
}

async fn appearance_receipts(clients: &SeamClients<'_>, expected: &[(&str, u32)]) -> TestResult {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT r.unlock_key, i.definition_production_key,
                coalesce(r.source_kind='item_action' AND f.grant_occurrence_id=r.grant_occurrence_id
                  AND r.granting_character_id=t.character_id AND t.character_id=encode($2,'hex')::uuid
                  AND t.world_id=encode($3,'hex')::uuid, false)
         FROM game_account_appearance_unlock_receipts r
         LEFT JOIN game_account_appearance_unlocks f USING (account_id, unlock_key)
         LEFT JOIN game_item_consume_transform_records t ON uuid_send(t.transaction_id)=r.source_event_id
         LEFT JOIN game_item_instances i ON i.item_instance_id=t.source_item_instance_id
         WHERE r.account_id=$1::uuid ORDER BY r.unlock_key",
    )
    .bind(&clients.accounts[0])
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice()).fetch_all(&mut db).await?;
    let mut expected: Vec<_> = expected
        .iter()
        .map(|(key, item)| {
            (
                key.to_string(),
                Some(format!("oteryn:item.tibia.i{item}")),
                true,
            )
        })
        .collect();
    expected.sort();
    if rows != expected {
        return Err(
            format!("step=appearance expected-receipts={expected:?} observed={rows:?}").into(),
        );
    }
    Ok(())
}

async fn mount_achievements(clients: &SeamClients<'_>, earned: bool) -> TestResult {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let requests: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT r.achievement_key, r.source_kind,
                r.character_id=encode($2,'hex')::uuid AND f.source_event_id=r.source_event_id
                AND r.source_event_id=(SELECT source_event_id FROM game_account_appearance_unlock_receipts
                                       WHERE account_id=r.account_id AND unlock_key='oteryn:item-grant.mount.94')
         FROM game_account_achievement_grant_requests r
         JOIN game_account_achievements f USING (account_id, achievement_key)
         WHERE r.account_id=$1::uuid ORDER BY r.achievement_key",
    )
    .bind(&clients.accounts[0])
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut db).await?;
    if (!earned && !requests.is_empty())
        || (earned
            && !matches!(requests.as_slice(), [(key, source, true)] if key == COWBOY && source == "item_action"))
    {
        return Err(
            format!("step=sparkion observed=wrong-achievement-requests {requests:?}").into(),
        );
    }
    Ok(())
}

fn achievement_watermark(
    client: &mut DevClientSession,
    expected: oteryn_protocol_oteryn::achievement_notices::AchievementWatermark,
) -> TestResult {
    use oteryn_protocol_oteryn::achievement_notices::{
        STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, decode_achievement_notices_snapshot,
    };
    let snapshot = client
        .session_mut()
        .gated_snapshot(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES)
        .ok_or("step=sparkion observed=missing-achievement-watermark")?;
    let observed = decode_achievement_notices_snapshot(&snapshot.payload)
        .map_err(|error| format!("step=sparkion invalid-watermark {error:?}"))?;
    if observed != expected {
        return Err(format!("step=sparkion expected={expected:?} observed={observed:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let male = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_W19D_ACCOUNT",
        Some("Outfit Catalogue Witness"),
    )
    .await?;
    let dedicated = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_W19D_ACCOUNT",
        Some("Outfit Item Tester"),
    )
    .await?;
    let male_clients = male.clients(clients);
    let clients = dedicated.clients(clients);
    let mut witness = connect_character(&male_clients, 0xd4, 0).await?;
    let mut male_expected = outfits(&mut witness)?;
    if male_expected.get("oteryn:outfit.citizen") != Some(&(128, 0)) {
        return Err("step=male-outfit-catalogue observed=wrong-starter-look".into());
    }
    let male_mounts = appearance_snapshot(&mut witness)?.catalogue.mounts;
    let male_initial_session = witness.join_snapshot().game_session_id;
    logout(witness, &male_clients).await?;
    let mut client = connect_character(&clients, 0xd4, 0).await?;
    let initial_inventory = quantities(&client)?;
    let initial_outfits = outfits(&mut client)?;
    let initial_mounts = appearance_snapshot(&mut client)?.catalogue.mounts;
    if !initial_mounts.is_empty() {
        return Err("step=mount observed=preexisting-mount".into());
    }
    appearance_receipts(&clients, &[]).await?;
    let index = provisioning::item_index()?;
    let reference = |id| provisioning::item_reference(&index, id);
    for (label, id) in PROBES {
        let reference = reference(id)?;
        if initial_inventory.contains_key(&reference.get()) {
            return Err(
                format!("step=refused-use observed={label}-already-carried {NEEDED}").into(),
            );
        }
        let (status, disposition) = use_by_definition(&mut client, reference).await?;
        if (status, disposition)
            != (
                CommandStatus::Accepted,
                use_wire::UseDisposition::NothingToUse,
            )
        {
            return Err(format!(
                "step=use-{label} without-item observed={status:?}/{disposition:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        if quantities(&client)? != initial_inventory
            || outfits(&mut client)? != initial_outfits
            || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
        {
            return Err(format!("step=refused-use item={label} observed=state-changed").into());
        }
    }
    let (&last_piece, partial_set) = AFFLICTED_PIECES
        .split_last()
        .ok_or("step=fund observed=empty-afflicted-set")?;
    let mut funded = initial_inventory.clone();
    for id in partial_set.iter().copied().chain([ADDON_DOLL]) {
        if funded.insert(reference(id)?.get(), 1).is_some() {
            return Err(format!("step=fund observed=preexisting-item-{id}").into());
        }
        fixture_item(&client, id).await?;
    }
    let mut client = relog(client, &clients).await?;
    if quantities(&client)? != funded
        || outfits(&mut client)? != initial_outfits
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=fund observed=unexpected-carried-items-or-appearance".into());
    }
    let mut expected_outfits = initial_outfits.clone();
    for key in [
        "oteryn:content.outfit.afflicted_outfits",
        "oteryn:outfit.afflicted",
    ] {
        if expected_outfits.insert(key.to_owned(), (431, 0)).is_some() {
            return Err(format!("step=afflicted observed=outfit-already-owned key={key}").into());
        }
        if male_expected.insert(key.to_owned(), (430, 0)).is_some() {
            return Err(
                format!("step=afflicted observed=male-outfit-already-owned key={key}").into(),
            );
        }
    }
    let afflicted_reference = reference(AFFLICTED_OUTFIT_PIECE)?;
    let missing_reference = reference(last_piece)?;
    if funded.contains_key(&missing_reference.get()) {
        return Err("step=afflicted-incomplete observed=complete-set-already-carried".into());
    }
    character_prep::grant_premium(&client).await?;
    evidence("FIXTURE row=W19d.full input=Premium");
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    expect_item_use(
        &mut client,
        afflicted_reference,
        use_wire::UseDisposition::RequirementNotMet,
    )
    .await?;
    let mut client = relog_after_use(client, &clients, before_wire, &[]).await?;
    assert_custody(&clients, custody, &[]).await?;
    if quantities(&client)? != funded
        || outfits(&mut client)? != initial_outfits
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=afflicted-incomplete observed=state-changed".into());
    }
    appearance_receipts(&clients, &[]).await?;
    evidence("W19D_AFFLICTED_INCOMPLETE_ASSERT disposition=RequirementNotMet persisted=unchanged");
    fixture_item(&client, last_piece).await?;
    funded.insert(missing_reference.get(), 1);
    let mut client = relog(client, &clients).await?;
    if quantities(&client)? != funded
        || outfits(&mut client)? != initial_outfits
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=afflicted-complete-fund observed=unexpected-state".into());
    }
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    expect_item_use(
        &mut client,
        afflicted_reference,
        use_wire::UseDisposition::PremiumRequired,
    )
    .await?;
    let mut client = relog_after_use(client, &clients, before_wire, &[]).await?;
    assert_custody(&clients, custody, &[]).await?;
    if quantities(&client)? != funded
        || outfits(&mut client)? != initial_outfits
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=non-premium-afflicted observed=state-changed".into());
    }
    appearance_receipts(&clients, &[]).await?;
    evidence("W19D_PREMIUM_REFUSAL_ASSERT disposition=PremiumRequired persisted=unchanged");
    // Current Premium proof is released on logout. Prepare it on the session that uses the pieces.
    character_prep::grant_premium(&client).await?;
    evidence("FIXTURE row=W19d.full input=Premium");
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    let before_feedback = client.last_server_sequence();
    expect_item_use(
        &mut client,
        afflicted_reference,
        use_wire::UseDisposition::Committed,
    )
    .await?;
    require_feedback(&mut client, before_feedback, "afflicted", |line| {
        matches!(line, oteryn_dev_client::ChatLine::Local { text, .. } if text == "You have restored an outfit.")
    }).await?;
    let mut client = relog_after_use(client, &clients, before_wire, &AFFLICTED_PIECES).await?;
    assert_custody(&clients, custody, &AFFLICTED_PIECES).await?;
    for id in AFFLICTED_PIECES {
        funded.remove(&reference(id)?.get());
    }
    let afflicted = outfits(&mut client)?;
    if afflicted != expected_outfits {
        let changed: Vec<_> = afflicted
            .iter()
            .filter(|(key, value)| expected_outfits.get(*key) != Some(*value))
            .collect();
        let missing: Vec<_> = expected_outfits
            .keys()
            .filter(|key| !afflicted.contains_key(*key))
            .collect();
        return Err(format!("step=afflicted changed={changed:?} missing={missing:?}").into());
    }
    let carried = quantities(&client)?;
    if carried != funded || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts {
        return Err(
            format!("step=afflicted observed=carried-{carried:?} expected={funded:?}").into(),
        );
    }
    appearance_receipts(&clients, &[AFFLICTED_GRANT]).await?;
    evidence("W19D_AFFLICTED_ASSERT consumed=12551,12552,12553,12554,12555,12556 outfit=afflicted");
    logout(client, &clients).await?;
    let male_afflicted_session = verify_male_catalogue(
        &male_clients,
        male_initial_session,
        &male_expected,
        &male_mounts,
    )
    .await?;
    evidence("W19D_MALE_AFFLICTED_ASSERT outfit=430 addons=0 mounts=unchanged");
    let mut client = connect_character(&clients, 0xd4, 0).await?;
    plan_citizen_doll_use(&mut client, doll_source(&clients).await?).await?;
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    let before_doll = client.last_server_sequence();
    expect_item_use(
        &mut client,
        reference(ADDON_DOLL)?,
        use_wire::UseDisposition::Committed,
    )
    .await?;
    let feedback = private_feedback(&client, "You received the Citizen outfit with addon 1!");
    require_feedback(&mut client, before_doll, "doll", |line| line == &feedback).await?;
    let mut client = relog_after_use(client, &clients, before_wire, &[ADDON_DOLL]).await?;
    assert_custody(&clients, custody, &[ADDON_DOLL]).await?;
    if quantities(&client)? != initial_inventory {
        return Err("step=doll observed=wrong-consumption".into());
    }
    appearance_receipts(&clients, &[AFFLICTED_GRANT, CITIZEN_GRANT]).await?;
    let after_doll = outfits(&mut client)?;
    if after_doll != citizen_addon(&afflicted, 136)? {
        return Err("step=doll observed=wrong-female-catalogue".into());
    }
    if appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts {
        return Err("step=outfit-use observed=unexpected-mount-grant".into());
    }
    logout(client, &clients).await?;
    let male_after = citizen_addon(&male_expected, 128)?;
    verify_male_catalogue(
        &male_clients,
        male_afflicted_session,
        &male_after,
        &male_mounts,
    )
    .await?;
    evidence("W19D_MALE_DOLL_ASSERT addon=expected mounts=unchanged");
    let client = connect_character(&clients, 0xd4, 0).await?;
    let doll_reference = reference(ADDON_DOLL)?;
    let mut with_duplicate_doll = initial_inventory.clone();
    with_duplicate_doll.insert(doll_reference.get(), 1);
    fixture_item(&client, ADDON_DOLL).await?;
    let mut client = relog(client, &clients).await?;
    if quantities(&client)? != with_duplicate_doll
        || outfits(&mut client)? != after_doll
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=doll-duplicate-fund observed=unexpected-state".into());
    }
    plan_citizen_doll_use(&mut client, doll_source(&clients).await?).await?;
    if quantities(&client)? != with_duplicate_doll
        || outfits(&mut client)? != after_doll
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=doll-duplicate-sequence observed=state-changed".into());
    }
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    let before_duplicate = client.last_server_sequence();
    expect_item_use(
        &mut client,
        doll_reference,
        use_wire::UseDisposition::Committed,
    )
    .await?;
    let feedback = private_feedback(&client, "You already have this outfit with this addon.");
    require_feedback(&mut client, before_duplicate, "doll-duplicate", |line| {
        line == &feedback
    })
    .await?;
    let mut client = relog_after_use(client, &clients, before_wire, &[]).await?;
    assert_custody(&clients, custody, &[]).await?;
    if quantities(&client)? != with_duplicate_doll
        || outfits(&mut client)? != after_doll
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=doll-duplicate observed=state-changed".into());
    }
    appearance_receipts(&clients, &[AFFLICTED_GRANT, CITIZEN_GRANT]).await?;
    evidence("W19D_DOLL_DUPLICATE_ASSERT outfit=citizen addon=1 persisted=unchanged");
    let mut duplicate_inputs = with_duplicate_doll;
    for id in AFFLICTED_PIECES {
        duplicate_inputs.insert(reference(id)?.get(), 1);
        fixture_item(&client, id).await?;
    }
    let mut client = relog(client, &clients).await?;
    if quantities(&client)? != duplicate_inputs
        || outfits(&mut client)? != after_doll
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=afflicted-duplicate-fund observed=unexpected-state".into());
    }
    character_prep::grant_premium(&client).await?;
    evidence("FIXTURE row=W19d.full input=Premium");
    let custody = custody_before(&clients).await?;
    let before_wire = wire_inventory(&client)?;
    expect_item_use(
        &mut client,
        afflicted_reference,
        use_wire::UseDisposition::Committed,
    )
    .await?;
    let mut client = relog_after_use(client, &clients, before_wire, &[]).await?;
    assert_custody(&clients, custody, &[]).await?;
    if quantities(&client)? != duplicate_inputs
        || outfits(&mut client)? != after_doll
        || appearance_snapshot(&mut client)?.catalogue.mounts != initial_mounts
    {
        return Err("step=afflicted-duplicate observed=state-changed".into());
    }
    appearance_receipts(&clients, &[AFFLICTED_GRANT, CITIZEN_GRANT]).await?;
    evidence("W19D_AFFLICTED_DUPLICATE_ASSERT persisted=unchanged");
    let expected_mounts = initial_mounts;
    if expected_mounts.iter().any(|mount| mount == SPARKION_MOUNT) {
        return Err("step=mount observed=already-owned".into());
    }
    let mut mounted = expected_mounts.clone();
    mounted.push(SPARKION_MOUNT.to_owned());
    mounted.sort();
    let mount_reference = reference(SPARKION_TOKEN)?;
    let mut mount_inputs = duplicate_inputs.clone();
    if mount_inputs.insert(mount_reference.get(), 1).is_some() {
        return Err("step=mount observed=preexisting-token".into());
    }
    fixture_item(&client, SPARKION_TOKEN).await?;
    let outgoing_session = client.join_snapshot().game_session_id;
    logout(client, &clients).await?;
    let (mount_result, frames) = oteryn_dev_client::native_session::capture_frames(async {
        let mut client = connect_character(&clients, 0xd4, 0).await?;
        if client.join_snapshot().game_session_id == outgoing_session {
            return Err("step=mount observed=reused-session".into());
        }
        if quantities(&client)? != mount_inputs
            || outfits(&mut client)? != after_doll
            || appearance_snapshot(&mut client)?.catalogue.mounts != expected_mounts
        {
            return Err("step=mount-fund observed=unexpected-input-or-appearance".into());
        }
        character_prep::grant_premium(&client).await?;
        evidence("FIXTURE row=W19d.full input=Premium");
        use oteryn_dev_client::{ChatLine, SessionEvent};
        use oteryn_protocol_oteryn::achievement_notices::AchievementWatermark;
        // Tibia Fandom: Natural Born Cowboy requires the first mount and awards one point.
        // Sparkion counts as one of the three required mounts for Vortex Tamer.
        let earned = AchievementWatermark {
            fact_count: 1,
            total_points: 1,
        };
        mount_achievements(&clients, false).await?;
        achievement_watermark(&mut client, AchievementWatermark::default())?;
        if vortex_progress(&clients).await? != 0 {
            return Err("step=sparkion observed=preexisting-vortex-progress".into());
        }
        let custody = custody_before(&clients).await?;
        let before_wire = wire_inventory(&client)?;
        let before_feedback = client.last_server_sequence();
        expect_item_use(
            &mut client,
            mount_reference,
            use_wire::UseDisposition::Committed,
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(3), async {
            let mut feedback = false;
            let mut achievement = false;
            loop {
                for event in client.wait_for_events(Duration::from_secs(3)).await? {
                    match event {
                        SessionEvent::ChatLine(delta)
                            if delta.server_sequence > before_feedback =>
                        {
                            if feedback
                                || !matches!(delta.value, ChatLine::Local { ref text, .. }
                            if text == "You receive the permission to ride a sparkion.")
                            {
                                return Err(format!(
                                    "step=sparkion observed=wrong-feedback {delta:?}"
                                )
                                .into());
                            }
                            feedback = true;
                        }
                        SessionEvent::AchievementEarned(delta)
                            if delta.server_sequence > before_feedback =>
                        {
                            if achievement
                                || delta.value.key != COWBOY
                                || delta.value.name != "Natural Born Cowboy"
                                || delta.value.watermark != earned
                            {
                                return Err(format!(
                                    "step=sparkion observed=wrong-achievement {delta:?}"
                                )
                                .into());
                            }
                            achievement = true;
                        }
                        _ => {}
                    }
                }
                if feedback && achievement {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
            }
        })
        .await
        .map_err(|_| "step=sparkion observed=missing-feedback-or-first-mount-achievement")??;
        let mount_session = client.join_snapshot().game_session_id;
        finish_item_use(client, &clients, before_wire, &[SPARKION_TOKEN]).await?;
        Ok::<_, Box<dyn std::error::Error>>((mount_session, custody, earned))
    })
    .await;
    let (mount_session, custody, earned) = mount_result?;
    e2e_w19d::save_capture(clients.characters[0], *mount_session.as_bytes(), frames)?;
    let mut client = connect_character(&clients, 0xd4, 0).await?;
    if client.join_snapshot().game_session_id == mount_session {
        return Err("step=mount observed=reused-session-after-logout".into());
    }
    assert_custody(&clients, custody, &[SPARKION_TOKEN]).await?;
    let mut observed_mounts = appearance_snapshot(&mut client)?.catalogue.mounts;
    observed_mounts.sort();
    if quantities(&client)? != duplicate_inputs
        || outfits(&mut client)? != after_doll
        || observed_mounts != mounted
    {
        return Err("step=mount observed=unexpected-persisted-outcome".into());
    }
    appearance_receipts(&clients, &[AFFLICTED_GRANT, CITIZEN_GRANT, SPARKION_GRANT]).await?;
    mount_achievements(&clients, true).await?;
    achievement_watermark(&mut client, earned)?;
    if vortex_progress(&clients).await? != 1 {
        return Err("step=sparkion observed=wrong-persisted-vortex-progress".into());
    }
    evidence("W19D_MOUNT_ASSERT grant=sparkion_mount consumed=23538");
    logout(client, &clients).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needed_precondition_is_one_report_token() {
        assert!(NEEDED.starts_with("needed:"));
        assert!(!compact(NEEDED).contains(char::is_whitespace));
    }

    #[test]
    fn citizen_projection_requires_both_exact_sex_specific_keys() -> TestResult {
        let mut baseline = BTreeMap::from([
            (CITIZEN_KEYS[0].to_string(), (136, 0)),
            (CITIZEN_KEYS[1].to_string(), (136, 0)),
            ("unrelated".into(), (431, 2)),
        ]);
        let after = citizen_addon(&baseline, 136)?;
        assert_eq!(after.get(CITIZEN_KEYS[0]), Some(&(136, 1)));
        assert_eq!(after.get(CITIZEN_KEYS[1]), Some(&(136, 1)));
        assert_eq!(after.get("unrelated"), baseline.get("unrelated"));
        assert!(citizen_addon(&baseline, 128).is_err());
        baseline.remove(CITIZEN_KEYS[1]);
        assert!(citizen_addon(&baseline, 136).is_err());
        Ok(())
    }

    #[test]
    fn compact_bounds_and_joins() {
        assert_eq!(compact("a  b\nc"), "a-b-c");
        assert_eq!(compact(" "), "unknown");
        assert_eq!(compact(&"x".repeat(900)).len(), 400);
    }
}
