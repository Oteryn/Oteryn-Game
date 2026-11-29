//! P08 client replay capture: real weapon-proficiency catalogue (660), browse (641), perk
//! selection (378) and a stale-revision RankUp refusal. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0195-weapon-proficiency/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::weapon_proficiency as wire;
use oteryn_protocol_oteryn::weapon_proficiency_state as shaping;
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;

const WAND: u32 = 3074;
// https://www.tibiawiki.com.br/wiki/Wand_of_Vortex
const WAND_NAME: &str = "Wand of Vortex";
// https://www.tibiawiki.com.br/wiki/Weapon_Proficiency
const STANDARD_THRESHOLDS: [u32; 9] = [
    1_750, 25_000, 100_000, 400_000, 2_000_000, 8_000_000, 30_000_000, 60_000_000, 90_000_000,
];
const KNIGHT_THRESHOLDS: [u32; 9] = [
    1_250, 20_000, 80_000, 300_000, 1_500_000, 6_000_000, 20_000_000, 40_000_000, 60_000_000,
];
const CROSSBOW_THRESHOLDS: [u32; 9] = [
    600, 8_000, 30_000, 150_000, 650_000, 2_500_000, 10_000_000, 20_000_000, 30_000_000,
];
pub(super) const RAT_PROFICIENCY_XP: u32 = 30; // Global Rat is Trivial.

async fn track(
    client: &mut DevClientSession,
    definition: NonZeroU32,
) -> TestResult<wire::ProficiencyRow> {
    let mut offset = 0_u32;
    loop {
        let reply = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_WEAPON_PROFICIENCY_V1,
                wire::COMMAND_TYPE_PROFICIENCY_BROWSE,
                &offset.to_be_bytes(),
            )
            .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("P08 track browse refused: {reply:?}").into());
        }
        let page = wire::ProficiencyPage::decode(&reply.payload).ok_or("P08 track browse page")?;
        if page.offset != offset || page.rows.is_empty() {
            return Err("P08 track browse did not advance".into());
        }
        let count = u32::try_from(page.rows.len())?;
        if let Some(row) = page
            .rows
            .into_iter()
            .find(|row| row.definition == definition)
        {
            return Ok(row);
        }
        offset = offset
            .checked_add(count)
            .ok_or("P08 browse offset overflow")?;
        if offset >= page.total {
            return Err("P08 wand omitted from browse".into());
        }
    }
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P08 live capture directory missing")?;
    use std::io::Write;
    std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    Ok(())
}

async fn command(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
    name: &str,
) -> TestResult<Vec<u8>> {
    let capability = if kind == shaping::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE {
        shaping::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1
    } else {
        wire::CAPABILITY_WEAPON_PROFICIENCY_V1
    };
    let reply = client
        .session_mut()
        .gated_command(capability, kind, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "{name} command_id={} server_sequence={} status={:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
        .into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let metadata = format!(
        "{session} {} {} {}",
        reply.command_id, reply.server_sequence, reply.status as u32
    );
    capture(&format!("p08-{name}.meta"), metadata.as_bytes())?;
    capture(&format!("p08-{name}.bin"), &reply.payload)?;
    let request = [
        capability.to_be_bytes().as_slice(),
        kind.to_be_bytes().as_slice(),
        payload,
    ]
    .concat();
    capture(&format!("p08-{name}.request"), &request)?;
    Ok(reply.payload)
}

pub(super) async fn shaping_state(
    client: &mut DevClientSession,
    definition: NonZeroU32,
    capture_name: Option<&str>,
) -> TestResult<shaping::State> {
    let kind = shaping::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE;
    let request = definition.get().to_be_bytes();
    let payload = if let Some(name) = capture_name {
        command(client, kind, &request, name).await?
    } else {
        let reply = client
            .session_mut()
            .gated_command(
                shaping::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
                kind,
                &request,
            )
            .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("P08 shaping read refused: {reply:?}").into());
        }
        reply.payload
    };
    let state = shaping::State::decode(&payload).ok_or("P08 invalid shaping state")?;
    if state.definition != definition.get() || state.revision == 0 {
        return Err(format!("P08 wrong committed shaping state: {state:?}").into());
    }
    Ok(state)
}

pub(super) async fn dust(clients: &SeamClients<'_>) -> TestResult<(i64, Option<String>)> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query_as(
        "SELECT COALESCE(d.balance, 0), d.last_entry_id::text
         FROM game_character_roots r
         LEFT JOIN game_character_forge_dust d USING (character_id)
         WHERE r.character_id = $1::uuid",
    )
    .bind(uuid_text(&clients.characters[1]))
    .fetch_one(&mut db)
    .await?;
    Ok(result)
}

pub(super) async fn durable(clients: &SeamClients<'_>) -> TestResult<serde_json::Value> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let snapshot = sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'tracks', (SELECT jsonb_agg(to_jsonb(t) ORDER BY t.item_key)
                FROM game_character_proficiency t WHERE t.character_id = r.character_id),
            'slots', (SELECT jsonb_agg(to_jsonb(m) ORDER BY m.item_key, m.slot)
                FROM game_character_proficiency_modifications m WHERE m.character_id = r.character_id),
            'modification_lines', (SELECT count(*)
                FROM game_character_proficiency_modification_lines l
                JOIN game_character_proficiency_receipts h USING (proficiency_occurrence_id)
                WHERE h.character_id = r.character_id),
            'dust_entries', (SELECT count(*) FROM game_character_forge_dust_entries e
                WHERE e.character_id = r.character_id))
         FROM game_character_roots r WHERE r.character_id = $1::uuid",
    )
    .bind(uuid_text(&clients.characters[1]))
    .fetch_one(&mut db)
    .await?;
    Ok(snapshot)
}

fn assert_track_snapshot(
    snapshot: &serde_json::Value,
    experience: u32,
    revision: u64,
) -> TestResult {
    let track = snapshot["tracks"]
        .as_array()
        .and_then(|tracks| {
            tracks
                .iter()
                .find(|track| track["item_key"] == "oteryn:item.tibia.i3074")
        })
        .ok_or("P08 committed Wand track missing")?;
    if track["progress"] != experience
        || track["selections"] != serde_json::json!([0, null, null])
        || track["committed_character_revision"] != revision
    {
        return Err(format!("P08 committed Wand track mismatch: {track}").into());
    }
    Ok(())
}

pub(super) fn assert_no_inventory_publications(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!("P08 unexpected inventory publication: {event:?}").into());
        }
    }
    Ok(())
}

fn capture_digest() -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P08 capture directory missing")?;
    let mut files = std::fs::read_dir(root)?.collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(std::fs::DirEntry::file_name);
    let mut digest = Sha256::new();
    for file in files {
        let name = file.file_name();
        if !name.as_encoded_bytes().starts_with(b"p08-") {
            continue;
        }
        let bytes = std::fs::read(file.path())?;
        digest.update((name.len() as u64).to_be_bytes());
        digest.update(name.as_encoded_bytes());
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) async fn visible_dust(client: &mut DevClientSession) -> TestResult<(i64, i64)> {
    use oteryn_protocol_oteryn::item_forge::{
        CAPABILITY_ITEM_FORGE_V1, COMMAND_TYPE_FORGE_DUST_QUERY,
    };
    let reply = client
        .session_mut()
        .gated_command(CAPABILITY_ITEM_FORGE_V1, COMMAND_TYPE_FORGE_DUST_QUERY, &[])
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P08 dust read refused: {reply:?}").into());
    }
    let value: serde_json::Value = serde_json::from_slice(&reply.payload)?;
    Ok((
        value["current_dust"]
            .as_i64()
            .ok_or("P08 dust balance missing")?,
        value["dust_limit"]
            .as_i64()
            .ok_or("P08 dust limit missing")?,
    ))
}

// The catalogue is an Oteryn projection of the pinned authoring records. Build its
// expected label from the authored fields and compare the target separately to Global.
fn authored_perk_label(perk: &serde_json::Value) -> TestResult<String> {
    let fields = perk
        .as_object()
        .ok_or("P08 authored perk must be an object")?;
    let kind = fields
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or("P08 authored perk kind missing")?
        .replace('_', " ");
    let mut properties = Vec::new();
    for (field, value) in fields {
        if field == "kind" {
            continue;
        }
        let text = match value {
            serde_json::Value::Object(ratio) => {
                let n = ratio
                    .get("numerator")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or("P08 invalid authored ratio numerator")?;
                let d = ratio
                    .get("denominator")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or("P08 invalid authored ratio denominator")?;
                format!("{n}/{d}")
            }
            serde_json::Value::String(text) => text.replace('_', " "),
            serde_json::Value::Number(value) => value.to_string(),
            _ => return Err("P08 unsupported authored perk parameter".into()),
        };
        properties.push(format!("{}: {text}", field.replace('_', " ")));
    }
    Ok(format!("{kind} ({})", properties.join(", ")))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x2a).await?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let definition = provisioning::item_reference(&provisioning::item_index()?, WAND)?;
    let initial = track(&mut client, definition).await?;
    if initial.experience != 0
        || initial.level != 0
        || initial.selections.iter().any(Option::is_some)
    {
        return Err(format!("P08 expected unstarted Wand track: {initial:?}").into());
    }
    // Gold funds the live purchase. The fixture grants no weapon or proficiency.
    let funding_session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(funding_session.as_bytes()),
        "--profile",
        Some("p08-gold".to_owned()),
    )
    .await?;
    evidence("FIXTURE row=P08.client tibia_item=3035 count=5 value_gold=500");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_world(clients, 0x2c).await?;
    if client.join_snapshot().game_session_id == funding_session {
        return Err("P08 gold funding reused its original session".into());
    }
    full_row_c02::buy(&mut client, world, &metadata.npcs, WAND, 1, Some(500)).await?;
    full_row_p08::equip_weapon(&mut client, definition).await?;
    let mut before = track(&mut client, definition).await?;
    for _ in 0..STANDARD_THRESHOLDS[0].div_ceil(RAT_PROFICIENCY_XP) {
        if before.experience >= STANDARD_THRESHOLDS[0] {
            break;
        }
        full_row_p05::hunt_for_race(&mut client, world, &metadata.spawns, "oteryn:creature.rat")
            .await?;
        let earned = track(&mut client, definition).await?;
        if earned.experience.checked_sub(before.experience) != Some(RAT_PROFICIENCY_XP) {
            return Err(format!(
                "P08 wrong Wand XP credit for one Trivial Rat: {before:?} -> {earned:?}"
            )
            .into());
        }
        before = earned;
    }
    if before.level != 1
        || !(STANDARD_THRESHOLDS[0]..STANDARD_THRESHOLDS[1]).contains(&before.experience)
        || before.selections != [None; 3]
    {
        return Err(
            format!("P08 did not earn an unselected level-one Wand track: {before:?}").into(),
        );
    }
    full_row_p08::enter_protection_zone(&mut client, world).await?;
    let training_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_world(clients, 0x2b).await?;
    if client.join_snapshot().game_session_id == training_session
        || track(&mut client, definition).await? != before
    {
        return Err("P08 fresh admission did not restore earned Wand XP".into());
    }

    use crate::content::{
        ProjectV2ProficiencyThresholdClass as Class, import_committed_weapon_proficiency_data,
    };
    let data = import_committed_weapon_proficiency_data()?;
    let index = provisioning::item_index()?;
    let catalogue_total = u32::try_from(data.bindings().len())?;
    let ordinal = data
        .bindings()
        .keys()
        .position(|key| key == "oteryn:item.tibia.i3074")
        .ok_or("P08 pinned catalogue lacks Wand")?;
    let page_size = wire::PROFICIENCY_CATALOGUE_PAGE_SIZE;
    let wand_offset = ordinal / page_size * page_size;
    for offset in (0..data.bindings().len()).step_by(page_size) {
        let expected_count = (data.bindings().len() - offset).min(page_size);
        let payload = command(
            &mut client,
            wire::COMMAND_TYPE_PROFICIENCY_CATALOGUE,
            &u32::try_from(offset)?.to_be_bytes(),
            &format!("catalogue-{offset}"),
        )
        .await?;
        let page = wire::ProficiencyCataloguePage::decode(&payload).ok_or("P08 catalogue page")?;
        if page.offset != u32::try_from(offset)?
            || page.total != catalogue_total
            || page.entries.len() != expected_count
        {
            return Err(format!("P08 wrong catalogue bounds at {offset}").into());
        }
        for (entry, (key, binding)) in page.entries.iter().zip(data.bindings().iter().skip(offset))
        {
            let profile = &data.definitions()[&binding.profile_binding.key];
            let reference = index
                .definition_ref("Item", key, &binding.item.revision)
                .map_or(0, NonZeroU32::get);
            let thresholds = match binding.threshold_class {
                Class::Standard => STANDARD_THRESHOLDS,
                Class::Knight => KNIGHT_THRESHOLDS,
                Class::Crossbow => CROSSBOW_THRESHOLDS,
            };
            let xp = if reference == definition.get() {
                before.experience
            } else {
                0
            };
            let name = if reference == definition.get() {
                WAND_NAME
            } else {
                &profile.name
            };
            if entry.weapon != *key
                || entry.definition != reference
                || entry.name != name
                || entry.experience != xp
                || entry.thresholds != thresholds
                || entry.levels.len() != profile.levels.len()
                || entry.levels.iter().any(|level| level.selected.is_some())
            {
                return Err(
                    format!("P08 catalogue differs from pinned binding {key}: {entry:?}").into(),
                );
            }
            for (actual, expected) in entry.levels.iter().zip(&profile.levels) {
                let labels = expected
                    .perks
                    .iter()
                    .map(|perk| authored_perk_label(&serde_json::to_value(perk)?))
                    .collect::<TestResult<Vec<_>>>()?;
                if actual.perks != labels {
                    return Err(
                        format!("P08 wrong perk labels for {key}: {:?}", actual.perks).into(),
                    );
                }
            }
        }
        if offset == wand_offset {
            let wand = page
                .entries
                .get(ordinal - offset)
                .ok_or("P08 Wand missing at its catalogue ordinal")?;
            if wand.definition != definition.get()
                || wand.thresholds[..3] != STANDARD_THRESHOLDS[..3]
                || wand
                    .levels
                    .iter()
                    .map(|level| level.perks.iter().map(String::as_str).collect::<Vec<_>>())
                    .ne([
                        &["auto attack critical hit chance (value: 1/50)"][..],
                        &[
                            "skill scaled auto attack damage (skill: magic level, value: 1/10)",
                            "mana on kill (value: 5/1)",
                        ][..],
                        &["spell augment (augment: base damage, spell client id: 177, value: 1/5)"]
                            [..],
                    ])
            {
                return Err(format!("P08 Global Wand proficiency mismatch: {wand:?}").into());
            }
        }
    }
    let browse = command(
        &mut client,
        wire::COMMAND_TYPE_PROFICIENCY_BROWSE,
        &0_u32.to_be_bytes(),
        "browse",
    )
    .await?;
    let browse = wire::ProficiencyPage::decode(&browse).ok_or("browse page")?;
    const FIRST_BROWSE_NAMES: [&str; 20] = [
        "drakinata",
        "traditional sai",
        "Zaoan sword",
        "drachaku",
        "twin hooks",
        "Zaoan halberd",
        "twiceslicer",
        "snake god's sceptre",
        "blade of corruption",
        "wand of dimensions",
        "wooden sword",
        "heavy trident",
        "shimmer sword",
        "shimmer rod",
        "shimmer bow",
        "shimmer wand",
        "deepling staff",
        "deepling axe",
        "ornate mace",
        "warrior's axe",
    ];
    let admitted = data
        .bindings()
        .iter()
        .filter_map(|(key, binding)| {
            index
                .definition_ref("Item", key, &binding.item.revision)
                .map(|reference| (reference, &data.definitions()[&binding.profile_binding.key]))
        })
        .collect::<Vec<_>>();
    if browse.offset != 0
        || usize::try_from(browse.total)? != admitted.len()
        || browse.rows.len() != FIRST_BROWSE_NAMES.len()
        || browse
            .rows
            .iter()
            .zip(&admitted)
            .zip(FIRST_BROWSE_NAMES)
            .any(|((row, (reference, profile)), name)| {
                row.definition != *reference
                    || row.name != name
                    || row.experience != 0
                    || row.level != 0
                    || row.selections != vec![None; profile.levels.len()]
            })
    {
        return Err(format!("P08 Browse differs from pinned first page: {browse:?}").into());
    }
    let prior_shaping = shaping_state(&mut client, definition, Some("state")).await?;
    let select = command(
        &mut client,
        wire::COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
        &wire::SelectPerkRequest {
            definition,
            level: 0,
            perk: Some(0),
        }
        .encode(),
        "select",
    )
    .await?;
    let select = wire::SelectPerkReply::decode(&select).ok_or("select reply")?;
    let mut selected = before;
    selected.selections[0] = Some(0);
    if select.result != wire::SelectPerkResult::Accepted
        || select.selections != selected.selections
        || track(&mut client, definition).await? != selected
    {
        return Err(
            format!("P08 first selection did not change the exact track: {select:?}").into(),
        );
    }
    let committed = shaping_state(&mut client, definition, None).await?;
    if committed.revision <= prior_shaping.revision || committed.slots != prior_shaping.slots {
        return Err(
            "P08 selection did not advance the revision with shaping slots unchanged".into(),
        );
    }
    let durable_before = durable(clients).await?;
    assert_track_snapshot(&durable_before, selected.experience, committed.revision)?;
    let dust_before = dust(clients).await?;
    let balance_before = visible_dust(&mut client).await?;
    if balance_before.0 != dust_before.0 {
        return Err("P08 initial dust wire/database mismatch".into());
    }
    let inventory_before = client.inventory().cloned();
    let containers_before = client.session_mut().container_views().cloned();
    client.take_events();
    let operation = wire::ModificationOperation::RankUp;
    let stale = command(
        &mut client,
        operation.command_type(),
        &wire::ModificationRequest {
            definition,
            slot: 1,
            operation,
            expected_revision: prior_shaping.revision,
        }
        .encode(),
        "stale",
    )
    .await?;
    let stale = wire::ModificationReply::decode(&stale).ok_or("stale reply")?;
    if stale.result != wire::ModificationResult::StaleRevision || stale.slot.is_some() {
        return Err(
            format!("RankUp did not return StaleRevision without a slot: {stale:?}").into(),
        );
    }
    if track(&mut client, definition).await? != selected
        || shaping_state(&mut client, definition, None).await? != committed
        || durable(clients).await? != durable_before
        || dust(clients).await? != dust_before
        || visible_dust(&mut client).await? != balance_before
    {
        return Err("P08 stale RankUp changed the track or dust".into());
    }
    if client.inventory() != inventory_before.as_ref()
        || client.session_mut().container_views() != containers_before.as_ref()
    {
        return Err("P08 stale RankUp changed inventory".into());
    }
    assert_no_inventory_publications(&mut client)?;
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_no_inventory_publications(&mut client)?;
    drop(client);
    let mut client = connect_world(clients, 0x2c).await?;
    if client.join_snapshot().game_session_id == session
        || track(&mut client, definition).await? != selected
        || shaping_state(&mut client, definition, None).await? != committed
        || durable(clients).await? != durable_before
        || dust(clients).await? != dust_before
        || visible_dust(&mut client).await? != balance_before
    {
        return Err("P08 fresh admission did not restore the exact selected track".into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let session = uuid_text(session.as_bytes());
    let expected = format!(
        "session={session}\ncatalogue_total={catalogue_total}\nwand_offset={wand_offset}\nmutation_definition={definition}\nbrowse_total={}\nbrowse_rows={}\n",
        admitted.len(),
        FIRST_BROWSE_NAMES.len(),
    );
    capture("p08-expected.txt", expected.as_bytes())?;
    Ok(format!("session={session};sha256={}", capture_digest()?))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P08.client status=CAPTURED evidence={}",
            expected.replace(' ', "_")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P08.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P08.client status=FAIL evidence=timeout"),
    }
}
