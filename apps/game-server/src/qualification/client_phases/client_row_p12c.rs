//! P12c client replay capture: real CHARACTER_INFO QuerySelf replies (full and paged) and the
//! refused QueryVisible of another character. The consumer is `apply` in
//! `apps/client/src/features/0097-character-info/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::character_info_panel as info;

pub(super) async fn connect_p12c(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    connect_p12c_world(clients, tag, index, false).await
}

pub(super) async fn connect_p12c_pvp(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    connect_p12c_world(clients, tag, index, true).await
}

async fn connect_p12c_world(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    native_map_cues: bool,
) -> TestResult<DevClientSession> {
    use oteryn_protocol_oteryn::{
        analyser, attack, capability_tables, container_tree, cyclopedia_character, entity_names,
        item_view, logout, native_map_cues, npc_service, presentation, pvp_expert, trade_details,
        vip, world_interaction, world_map, world_object, world_spatial, world_spatial_entities,
    };

    let mut supported = vec![
        npc_service::CAPABILITY_NPC_SERVICE_V1,
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
        world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
        container_tree::CAPABILITY_CONTAINER_TREE_V1,
        world_object::CAPABILITY_ITEM_USE_V1,
        attack::CAPABILITY_ATTACK_V1,
        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        logout::CAPABILITY_LOGOUT_V1,
        capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
        vip::CAPABILITY_VIP_V1,
        item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
        pvp_expert::CAPABILITY_PVP_EXPERT_V1,
        info::CAPABILITY_CHARACTER_INFO_V1,
        cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
        cyclopedia_character::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1,
        trade_details::CAPABILITY_TRADE_DETAILS_V1,
        info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
        vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1,
        oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
    ];
    if native_map_cues {
        supported.extend([
            presentation::CAPABILITY_PRESENTATION_V1,
            native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1,
            analyser::CAPABILITY_ANALYSER_V1,
            analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
        ]);
        supported.sort_unstable();
    }
    supported.sort_unstable();
    let mut client = connect_character_with_capabilities(clients, tag, index, &supported).await?;
    for capability in supported {
        if !client.selected_capabilities().contains(&capability) {
            return Err(format!("P12c admission did not select capability {capability}").into());
        }
    }
    let (capacity, carried, _) =
        committed_inventory(clients.url, clients.characters[index]).await?;
    harness_support::capacity_baseline(&mut client, capacity, carried).await?;
    Ok(client)
}

/// Read exact carried instances and their pinned item weights independently of the wire.
pub(super) async fn committed_inventory(
    url: &str,
    character: [u8; 16],
) -> TestResult<(u64, u64, Vec<(String, String, String, i64)>)> {
    use crate::content::{ReferenceItemField as Field, native_gameplay::ItemProfilesDocument};
    use std::{collections::BTreeMap, sync::OnceLock};
    type Weights = BTreeMap<(String, String), u64>;
    static WEIGHTS: OnceLock<Result<Weights, String>> = OnceLock::new();
    let weights = WEIGHTS
        .get_or_init(|| {
            let load = || -> TestResult<Weights> {
                let profiles = native_input()?
                    .item_profiles
                    .as_ref()
                    .ok_or("missing item weight profiles")?;
                let items: ItemProfilesDocument = serde_json::from_slice(&profiles.bytes)?;
                Ok(items
                    .records
                    .into_iter()
                    .filter_map(|item| {
                        let Field::Known(physical) = item.semantics.physical else {
                            return None;
                        };
                        let Field::Known(weight) = physical.weight else {
                            return None;
                        };
                        Some((
                            (
                                item.production_definition.production_key,
                                item.production_definition.revision_ref,
                            ),
                            u64::from(weight),
                        ))
                    })
                    .collect())
            };
            load().map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let mut db = sqlx::PgConnection::connect(url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, coalesce(b.vocation,'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    // TibiaWiki Formulae, Global common 600 oz base at level two.
    let capacity = match (level, vocation.as_str()) {
        (1, "none") => 58_000,
        (1..=7, "knight" | "sorcerer") => 59_000 + 1_000 * u64::try_from(level)?,
        (8, "knight" | "sorcerer") => 67_000,
        _ => {
            return Err(format!(
                "unsupported P12c capacity fixture level={level} vocation={vocation}"
            )
            .into());
        }
    };
    let items: Vec<(String, String, String, i64)> = sqlx::query_as(
        "WITH RECURSIVE links AS (
           SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
           UNION ALL SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
         ), carried(item_instance_id) AS (
           (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
            UNION SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid)
           UNION SELECT l.item_instance_id FROM links l JOIN carried c ON l.parent_item_instance_id=c.item_instance_id
         )
         SELECT i.item_instance_id::text, i.definition_production_key, i.definition_revision_ref, i.quantity::bigint
         FROM carried c JOIN game_item_instances i USING(item_instance_id) ORDER BY i.item_instance_id",
    ).bind(character.as_slice()).fetch_all(&mut db).await?;
    let mut carried = 0;
    for (_, key, revision, quantity) in &items {
        let weight = weights
            .get(&(key.clone(), revision.clone()))
            .ok_or_else(|| format!("missing exact weight for {key}/{revision}"))?;
        carried += weight * u64::try_from(*quantity)?;
    }
    Ok((capacity, carried, items))
}

fn frame(
    client: &mut DevClientSession,
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> TestResult<serde_json::Value> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let wire = client
        .session_mut()
        .take_character_info_reply()
        .ok_or("missing original Character Info command result")?;
    Ok(serde_json::json!({
        "session": session,
        "command_id": reply.command_id,
        "server_sequence": reply.server_sequence,
        "status": format!("{:?}", reply.status),
        "payload": reply.payload,
        "wire": wire,
    }))
}

pub(super) async fn send(
    client: &mut DevClientSession,
    operation: info::CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let custody = full_row_p12c::StableCustody::begin(client);
    let reply = client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &info::encode_operation(operation),
        )
        .await?;
    custody.verify(client, "character info query")?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "P12C_REFUSAL operation=character-info command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload,
        ));
    }
    Ok(reply)
}

/// The summary values, deaths and PvP kills of a QuerySelf reply.
fn summary(bytes: &[u8]) -> TestResult<String> {
    if bytes.first() != Some(&0) || bytes.len() != 71 || bytes[69..] != [0, 0] {
        return Err(format!("malformed character-info reply len={}", bytes.len()).into());
    }
    let mut values = Vec::new();
    for at in 0..8 {
        values.push(i64::from_le_bytes(bytes[1 + at * 8..9 + at * 8].try_into()?).to_string());
    }
    Ok(format!(
        "values={}|deaths={}|kills={}",
        values.join(","),
        u16::from_le_bytes(bytes[65..67].try_into()?),
        u16::from_le_bytes(bytes[67..69].try_into()?)
    ))
}

async fn expected_summary(
    client: &DevClientSession,
    database_url: &str,
    character: [u8; 16],
) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(database_url).await?;
    let (level, experience): (i64, i64) = sqlx::query_as(
        "SELECT level, total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    let inventory = client
        .inventory()
        .ok_or("P12c independent inventory absent")?;
    let carried = usize::from(inventory.main_backpack.is_some())
        + inventory.equipment.len()
        + inventory.entries.len();
    Ok(format!("values={level},{experience},0,0,{carried},0,0,0"))
}

async fn vip_command(
    client: &mut DevClientSession,
    operation: oteryn_protocol_oteryn::vip::Operation,
    number: u64,
    text: &str,
) -> TestResult<serde_json::Value> {
    use oteryn_dev_client::client_runtime::vip;
    let request = oteryn_protocol_oteryn::vip::Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    };
    let command = vip::VipCommand::new(&request).ok_or("P12c invalid VIP request")?;
    let custody = full_row_p12c::StableCustody::begin(client);
    let command_id = client.session_mut().next_command_id();
    let reply = vip::send(client.session_mut(), &command).await?;
    let server_sequence = client.session_mut().last_server_sequence();
    custody.verify(client, "VIP consent")?;
    if reply.status != CommandStatus::Accepted || reply.result.code != 1 {
        evidence(&format!(
            "P12C_REFUSAL operation=VIP::{operation:?} command_id={command_id} server_sequence={server_sequence} status={:?} code={} detail={:?}",
            reply.status, reply.result.code, reply.result.view
        ));
        return Err(format!(
            "P12c VIP {operation:?}: status={:?} code={} detail={:?}",
            reply.status, reply.result.code, reply.result.view
        )
        .into());
    }
    if operation == oteryn_protocol_oteryn::vip::Operation::Query {
        Ok(serde_json::from_str(&reply.result.view)?)
    } else {
        Ok(serde_json::Value::Null)
    }
}

pub(super) async fn authorize_foreign(
    viewer: &mut DevClientSession,
    target: &mut DevClientSession,
    url: &str,
    characters: [[u8; 16]; 2],
) -> TestResult {
    use oteryn_protocol_oteryn::vip::Operation;
    let mut db = sqlx::PgConnection::connect(url).await?;
    let (viewer_name, target_name): (String, String) = sqlx::query_as(
        "SELECT viewer.name, target.name FROM game_character_roots viewer
         CROSS JOIN game_character_roots target WHERE viewer.character_id=encode($1,'hex')::uuid
         AND target.character_id=encode($2,'hex')::uuid AND viewer.character_id <> target.character_id",
    )
    .bind(characters[0].as_slice())
    .bind(characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    vip_command(viewer, Operation::Add, 0, &target_name).await?;
    let pending = vip_command(target, Operation::Query, 0, "").await?;
    let handle = pending["consents"]
        .as_array()
        .and_then(|entries| {
            entries.iter().find(|entry| {
                entry["name"].as_str() == Some(viewer_name.as_str())
                    && entry["accepted"].as_bool() == Some(false)
            })
        })
        .and_then(|entry| entry["handle"].as_u64())
        .ok_or("P12c target did not receive the viewer's pending VIP consent")?;
    vip_command(target, Operation::Accept, handle, "").await?;
    let accepted = vip_command(target, Operation::Query, 0, "").await?;
    if !accepted["consents"].as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            entry["handle"].as_u64() == Some(handle)
                && entry["name"].as_str() == Some(viewer_name.as_str())
                && entry["accepted"].as_bool() == Some(true)
        })
    }) {
        return Err("P12c accepted VIP consent did not persist in the target's query".into());
    }
    evidence(&format!("P12C_VIP_CONSENT handle={handle} state=accepted"));
    Ok(())
}

pub(super) async fn verify_committed_consent(
    url: &str,
    viewer: [u8; 16],
    target: [u8; 16],
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(url).await?;
    let consent: i16 = sqlx::query_scalar(
        "SELECT c.consent FROM game_vip_consents c JOIN game_character_roots v
         ON v.account_id=c.account_id AND v.world_id=c.world_id
         WHERE v.character_id=encode($1,'hex')::uuid AND c.character_id=encode($2,'hex')::uuid",
    )
    .bind(viewer.as_slice())
    .bind(target.as_slice())
    .fetch_one(&mut db)
    .await?;
    if consent != 2 {
        return Err(format!("P12c consent did not persist after relog: {consent}").into());
    }
    Ok(())
}

fn confirm_summary(
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    expected: &str,
    step: &str,
) -> TestResult {
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P12c {step} refused: {reply:?}").into());
    }
    let observed = summary(&reply.payload)?;
    if observed != expected {
        return Err(format!("P12c {step}: expected {expected}, observed {observed}").into());
    }
    Ok(())
}

struct Encounter {
    client: DevClientSession,
    temple: TilePos,
    target_summary: String,
    creature: oteryn_dev_client::EntityRef,
}

async fn prepare_encounter(clients: &SeamClients<'_>) -> TestResult<Encounter> {
    let target = clients.characters[1];
    let mut peer = connect_p12c(clients, 0x30, 1).await?;
    // A distinct target oracle prevents a cached self-page from passing as foreign.
    let index = provisioning::item_index()?;
    let platinum = provisioning::item_reference(&index, 3035)?;
    let before = peer
        .inventory()
        .ok_or("P12c target inventory absent")?
        .clone();
    let session = peer.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(session.as_bytes()),
        "--profile",
        "item-3035-1".to_owned(),
    )
    .await?;
    evidence("P12C_FIXTURE role=foreign-target platinum=1 purpose=distinct-inventory-summary");
    full_row_p05::wait_for_inventory(&mut peer, "p12c-target-gold-precondition", |peer| {
        peer.inventory().is_some_and(|inventory| {
            full_row_p12c::inventory_adds_exact_stack(&before, inventory, platinum, 1)
        })
    })
    .await?;
    let (capacity, weight, _) = committed_inventory(clients.url, target).await?;
    if (capacity, weight) != (60_000, 22_280) {
        return Err(
            format!("P12c foreign gold fixture capacity={capacity} carried={weight}").into(),
        );
    }
    let peer_values = expected_summary(&peer, clients.url, target).await?;
    if peer_values != "values=1,0,0,0,16,0,0,0" {
        return Err(format!("P12c foreign target fixture: observed {peer_values}").into());
    }
    // This out-of-band fixture may reach the advisory refresh after logout.
    // The new admission checks its first capacity frame against the committed weight.
    full_row_p12c::logout_with_capacity(&mut peer, clients.url, Some((capacity, weight))).await?;
    evidence(&format!(
        "P12C_FIXTURE scope=foreign-character-info phase=target-admitted-and-logged-out {peer_values}"
    ));
    let target_summary = format!("{peer_values}|deaths=0|kills=0");

    let mut client = connect_p12c(clients, 0x31, 0).await?;
    let self_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(0, 50).ok_or("full page")?);
    let empty = format!(
        "{}|deaths=0|kills=0",
        expected_summary(&client, clients.url, clients.characters[0]).await?
    );
    confirm_summary(
        &send(&mut client, self_query).await?,
        &empty,
        "pre-death self",
    )?;

    let world = full_e2ef7::qualification_world(clients)?;
    let temple = full_row_p12c::expected_home_temple(clients, world, clients.characters[0]).await?;
    full_row_p12c::stow_combat_equipment(&mut client).await?;
    let creature =
        full_row_p12c::place_encounter_creature(&mut client, world, "NODE_BOOT_CONTROL_SOCKET")
            .await?;
    Ok(Encounter {
        client,
        temple,
        target_summary,
        creature,
    })
}

async fn place_released_viewer(clients: &SeamClients<'_>) -> TestResult {
    let at = full_row_p12c::ENCOUNTER_CLEARING;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let update = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    if update.rows_affected() != 1 {
        return Err("P12c released viewer has no saved position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=P12c.client purpose=next-live-death tile={at:?}"
    ));
    Ok(())
}

fn require_projected_deaths(
    log: &str,
    session: &str,
    offset: u16,
    limit: u16,
    expected: &[i64],
) -> TestResult {
    let offset = format!("offset={offset}");
    let limit = format!("limit={limit}");
    let session = format!("session={session}");
    let selected: Vec<_> = log
        .lines()
        .filter(|line| {
            let fields = || line.split_ascii_whitespace();
            fields().any(|field| field == "event=qualification_character_info_page")
                && fields().any(|field| field == session)
                && fields().any(|field| field == offset)
                && fields().any(|field| field == limit)
        })
        .collect();
    let death = format!(
        "deaths={}",
        expected
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    if !matches!(selected.as_slice(), [line] if line.split_ascii_whitespace().any(|field| field == death))
    {
        return Err(format!("P12c expected exactly one populated projection for {session} selecting {death}, got {selected:?}").into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn populated_character_info_projection_rejects_same_count_wrong_offset() -> TestResult {
    let log = "event=qualification_character_info_page session=abc offset=1 limit=1 deaths=31";
    require_projected_deaths(log, "abc", 1, 1, &[31])?;
    assert!(require_projected_deaths(log, "abc", 1, 1, &[21]).is_err());
    assert!(require_projected_deaths(log, "def", 1, 1, &[31]).is_err());
    assert!(require_projected_deaths(&format!("{log}\n{log}"), "abc", 1, 1, &[31]).is_err());
    for session in ["initial", "relog"] {
        for (offset, expected) in [(0, &[41, 31, 21][..]), (1, &[31, 21][..])] {
            let prefix = format!(
                "event=qualification_character_info_page session={session} offset={offset} limit=50 deaths="
            );
            let correct = if offset == 0 { "41,31,21" } else { "31,21" };
            require_projected_deaths(&format!("{prefix}{correct}"), session, offset, 50, expected)?;
            let wrong = if offset == 0 {
                ["41,31,11", "41,21,31", "41,31,31"]
            } else {
                ["31,11", "21,31", "31,31"]
            };
            for deaths in wrong {
                assert!(
                    require_projected_deaths(
                        &format!("{prefix}{deaths}"),
                        session,
                        offset,
                        50,
                        expected
                    )
                    .is_err()
                );
            }
        }
    }
    Ok(())
}

fn verify_projection(
    client: &DevClientSession,
    offset: u16,
    limit: u16,
    expected: &[i64],
) -> TestResult {
    let node_log = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG")
        .ok_or("P12c requires the live node projection log")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes()).replace('-', "");
    require_projected_deaths(
        &std::fs::read_to_string(node_log)?,
        &session,
        offset,
        limit,
        expected,
    )
}

async fn verify_populated_offset(
    client: &mut DevClientSession,
    values: &str,
    deaths: &[i64],
) -> TestResult {
    let reply = send(
        client,
        info::CharacterInfoOperation::QuerySelf(
            info::PageRequest::new(1, 50).ok_or("populated offset page")?,
        ),
    )
    .await?;
    confirm_summary(
        &reply,
        &format!("{values}|deaths=2|kills=0"),
        "wide populated offset",
    )?;
    verify_projection(client, 1, 50, deaths)
}

async fn finish_journey(clients: &SeamClients<'_>, encounter: Encounter) -> TestResult<String> {
    let Encounter {
        mut client,
        temple,
        target_summary,
        creature,
    } = encounter;
    let target = clients.characters[1];
    let mut death_times = [0; 3];
    for encounter_index in 0..death_times.len() {
        if encounter_index != 0 {
            let previous_session = client.join_snapshot().game_session_id;
            full_row_p12c::logout(&mut client, clients.url).await?;
            place_released_viewer(clients).await?;
            client = connect_p12c(clients, 0x34 + u8::try_from(encounter_index)?, 0).await?;
            if client.join_snapshot().game_session_id == previous_session
                || tile(client.world_spatial().actor_position)? != full_row_p12c::ENCOUNTER_CLEARING
            {
                return Err("P12c next encounter did not freshly admit at its fixture tile".into());
            }
        }
        full_row_p12c::observe_temple_respawn(&mut client, temple, creature, None).await?;
        let at = full_row_p12c::death_timestamp(clients, clients.characters[0]).await?;
        if encounter_index != 0 && at <= death_times[encounter_index - 1] {
            return Err("P12c encounter did not commit a distinct new death".into());
        }
        full_row_p12c::verify_encounter_death(&mut client, at, 1).await?;
        death_times[encounter_index] = at;
    }
    death_times.reverse();
    let session_id = client.join_snapshot().game_session_id;
    let session = uuid_text(session_id.as_bytes());
    let self_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(0, 50).ok_or("full page")?);

    let (_, _, inventory_before_relog) =
        committed_inventory(clients.url, clients.characters[0]).await?;
    let visible_before_relog = full_row_p12c::visible_inventory(&client)?;
    let self_values = expected_summary(&client, clients.url, clients.characters[0]).await?;
    if self_values != "values=1,0,0,0,15,0,0,0" {
        return Err(format!("P12c self fixture summary changed: {self_values}").into());
    }
    let full = format!("{self_values}|deaths=3|kills=0");
    let paged = format!("{self_values}|deaths=1|kills=0");
    let query = send(&mut client, self_query).await?;
    let query_frame = frame(&mut client, &query)?;
    confirm_summary(&query, &full, "full self after death")?;
    verify_projection(&client, 0, 50, &death_times)?;
    let page_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(1, 1).ok_or("offset page")?);
    let page = send(&mut client, page_query).await?;
    let page_frame = frame(&mut client, &page)?;
    confirm_summary(&page, &paged, "offset one after death")?;
    verify_projection(&client, 1, 1, &death_times[1..2])?;
    evidence(&format!(
        "P12C_POPULATED_OFFSET offset=1 limit=1 selected_death={}",
        death_times[1]
    ));

    let exhausted = format!("{self_values}|deaths=0|kills=0");
    let exhausted_reply = send(
        &mut client,
        info::CharacterInfoOperation::QuerySelf(
            info::PageRequest::new(3, 1).ok_or("exhausted page")?,
        ),
    )
    .await?;
    let exhausted_frame = frame(&mut client, &exhausted_reply)?;
    confirm_summary(&exhausted_reply, &exhausted, "offset past the last death")?;

    let foreign = info::CharacterInfoOperation::QueryVisible {
        character: target,
        page: info::PageRequest::new(0, 1).ok_or("foreign page")?,
    };
    let refused = send(&mut client, foreign).await?;
    let refused_frame = frame(&mut client, &refused)?;
    if refused.status != CommandStatus::Rejected
        || refused.payload != [info::CharacterInfoRefusal::AuthorizationDenied as u8]
    {
        return Err(format!("QueryVisible expected authorization denied, got {refused:?}").into());
    }
    let viewer_custody = full_row_p12c::StableCustody::begin(&mut client);
    let mut peer = full_row_p12c::complete_with_peer(connect_p12c(clients, 0x33, 1), async || {
        client.service_liveness(Duration::from_millis(100)).await?;
        viewer_custody.drain(&mut client, "viewer during consent peer admission", true)?;
        Ok(())
    })
    .await?;
    let peer_values = expected_summary(&peer, clients.url, target).await?;
    if format!("{peer_values}|deaths=0|kills=0") != target_summary {
        return Err(format!("P12c foreign gold fixture changed after relog: {peer_values}").into());
    }
    authorize_foreign(
        &mut client,
        &mut peer,
        clients.url,
        [clients.characters[0], target],
    )
    .await?;
    let visible = send(&mut client, foreign).await?;
    let visible_frame = frame(&mut client, &visible)?;
    confirm_summary(
        &visible,
        &target_summary,
        "same foreign query after consent",
    )?;
    full_row_p12c::logout(&mut peer, clients.url).await?;

    verify_populated_offset(&mut client, &self_values, &death_times[1..]).await?;
    full_row_p12c::verify_death_history(&mut client, &death_times).await?;

    full_row_p12c::logout(&mut client, clients.url).await?;
    let mut fresh = connect_p12c(clients, 0x32, 0).await?;
    let fresh_id = fresh.join_snapshot().game_session_id;
    if fresh_id == session_id {
        return Err("P12c replay reused the original session".into());
    }
    let durable = send(&mut fresh, self_query).await?;
    let durable_frame = frame(&mut fresh, &durable)?;
    confirm_summary(&durable, &full, "fresh-session history")?;
    verify_projection(&fresh, 0, 50, &death_times)?;
    verify_populated_offset(&mut fresh, &self_values, &death_times[1..]).await?;
    full_row_p12c::verify_death_history(&mut fresh, &death_times).await?;
    let (_, _, inventory_after_relog) =
        committed_inventory(clients.url, clients.characters[0]).await?;
    if inventory_before_relog != inventory_after_relog
        || visible_before_relog != full_row_p12c::visible_inventory(&fresh)?
    {
        return Err("P12c durable carried instances changed on relog".into());
    }
    let visible_again = send(&mut fresh, foreign).await?;
    confirm_summary(&visible_again, &target_summary, "fresh-session consent")?;
    verify_committed_consent(clients.url, clients.characters[0], target).await?;
    full_row_p12c::logout(&mut fresh, clients.url).await?;

    let target: String = target.iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = format!(
        "query={full}\npaged={paged}\nexhausted={exhausted}\nvisible_target={target}\nrefused_status=Rejected\nvisible={target_summary}\n",
    );
    let frames = [
        query_frame,
        page_frame,
        exhausted_frame,
        refused_frame,
        visible_frame,
        durable_frame,
    ];
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("P12c requires this run's capture directory")?
        .join(format!("p12c-live-{session}"));
    std::fs::create_dir(&root)?;
    let capture = serde_json::json!({
        "session": session,
        "relog_session": uuid_text(fresh_id.as_bytes()),
        "frames": frames,
        "expected": expected,
    });
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("p12c-capture.json"))?;
    use sha2::{Digest, Sha256};
    use std::io::Write as _;
    let bytes = serde_json::to_vec(&capture)?;
    (&file).write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let replay_dir = root.clone();
    evidence(&format!(
        "P12C_CLIENT_CAPTURE session={session} sha256={digest} last_command={} last_sequence={}",
        visible.command_id, visible.server_sequence
    ));

    const REPLAY: &str = concat!(
        "play::feature_0097_character_info::protocol::e2e_p12c::",
        "e2e_p12c_replays_paged_summary_and_refused_visible_query",
    );
    let replay_digest = digest.clone();
    let output = tokio::task::spawn_blocking(move || -> Result<std::process::Output, String> {
        let artifact = replay_executable().map_err(|error| error.to_string())?;
        std::process::Command::new(artifact)
            .args([REPLAY, "--ignored", "--exact", "--nocapture"])
            .env("E2E_ALL_CAPTURE_DIR", root)
            .env("E2E_P12C_CAPTURE_SESSION", session)
            .env("E2E_P12C_CAPTURE_SHA256", replay_digest)
            .output()
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("P12c replay task: {error}"))??;
    if Sha256::digest(std::fs::read(replay_dir.join("p12c-capture.json"))?)
        != Sha256::digest(&bytes)
    {
        return Err("P12c replay capture changed after publication".into());
    }
    let stdout = String::from_utf8(output.stdout)?;
    std::fs::write(replay_dir.join("p12c-replay.log"), &stdout)?;
    let result = stdout
        .lines()
        .find(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"));
    if !output.status.success()
        || !stdout
            .lines()
            .any(|line| line == format!("test {REPLAY} ... ok"))
    {
        return Err(format!(
            "P12c client replay failed: {stdout} {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    if std::fs::read_to_string(replay_dir.join("p12c-replay.sha256"))? != format!("{digest}\n") {
        return Err("P12c workspace replay did not attest the current capture".into());
    }
    evidence(&format!(
        "P12C_CLIENT_REPLAY {}",
        result.ok_or("P12c replay result absent")?
    ));

    Ok(expected.replace('\n', ";"))
}

fn replay_build_command() -> std::process::Command {
    let mut cargo = std::process::Command::new(env!("CARGO"));
    cargo
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args([
            "test",
            "--locked",
            "-p",
            "oteryn-client",
            "--lib",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ]);
    cargo
}

fn client_libtest_artifact(messages: &[u8], source: &Path) -> TestResult<std::path::PathBuf> {
    let mut artifact = None;
    for line in std::str::from_utf8(messages)?.lines() {
        let message: serde_json::Value = serde_json::from_str(line)?;
        let target = &message["target"];
        if message["reason"] != "compiler-artifact"
            || message["profile"]["test"] != true
            || target["name"] != "oteryn_client"
            || target["kind"] != serde_json::json!(["lib"])
            || target["src_path"].as_str().map(Path::new) != Some(source)
        {
            continue;
        }
        let executable = message["executable"]
            .as_str()
            .ok_or("P12c missing client libtest executable")?;
        if artifact
            .replace(std::path::PathBuf::from(executable))
            .is_some()
        {
            return Err("P12c ambiguous client libtest artifact".into());
        }
    }
    artifact.ok_or_else(|| "P12c build produced no workspace client libtest".into())
}

fn replay_executable() -> TestResult<std::path::PathBuf> {
    let output = replay_build_command().output()?;
    if !output.status.success() {
        return Err(format!(
            "P12c client libtest build failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../client/src/lib.rs")
        .canonicalize()?;
    let path = client_libtest_artifact(&output.stdout, &source)?;
    if !path.is_absolute() || !path.symlink_metadata()?.is_file() {
        return Err("P12c client libtest artifact is not an absolute regular file".into());
    }
    Ok(path)
}

#[cfg(test)]
#[test]
fn p12c_launcher_requires_an_artifact_and_bypasses_cargo_runner() {
    let command = replay_build_command();
    assert!(Path::new(command.get_program()).is_absolute());
    assert!(command.get_args().any(|arg| arg == "--no-run"));
    assert!(
        client_libtest_artifact(
            b"test result: ok. 1 passed; 0 failed; 0 ignored;",
            Path::new("/workspace/apps/client/src/lib.rs"),
        )
        .is_err()
    );
}

pub(super) async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    const PHASE_BUDGET: Duration = Duration::from_secs(420);
    let encounter = verdict::indexed_timeout(PHASE_BUDGET, prepare_encounter(clients))
        .await
        .map_err(|_| "P12c encounter preparation timed out")??;
    verdict::indexed_timeout(PHASE_BUDGET, finish_journey(clients, encounter))
        .await
        .map_err(|_| "P12c encounter verification and replay timed out")?
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(journey(clients)).await {
        Ok(expected) => evidence(&format!(
            "e2e_all scenario=P12c.client status=PASS evidence={expected}"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario=P12c.client status=FAIL evidence={error}"
        )),
    }
}

#[cfg(test)]
#[test]
fn p12c_summary_rejects_malformed_title_suffix_and_trailing_data() {
    let mut valid = vec![0; 71];
    valid[1] = 1;
    assert!(summary(&valid).is_ok());
    for (index, value) in [(69, 1), (70, 1)] {
        let mut malformed = valid.clone();
        malformed[index] = value;
        assert!(summary(&malformed).is_err());
    }
    let mut trailing = valid;
    trailing.push(0);
    assert!(summary(&trailing).is_err());
}
