//! P12a client replay capture: real CHARACTER_INFO QuerySelf replies and the refusal of selecting
//! a title the character has not earned. The consumer is `apply` in
//! `apps/client/src/features/0097-character-info/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::character_info_panel as info;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?
        .write_all(bytes)?;
    Ok(())
}

fn response_metadata(
    response: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> String {
    format!(
        "{},{},{:?}",
        response.command_id, response.server_sequence, response.status
    )
}

async fn send(
    client: &mut DevClientSession,
    operation: info::CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &info::encode_operation(operation),
        )
        .await?)
}

/// The summary values, deaths, PvP kills, earned title ids and selected id of a QuerySelf reply.
fn summary(bytes: &[u8]) -> TestResult<String> {
    if bytes.first() != Some(&0) || bytes.len() < 71 {
        return Err(format!("malformed character-info reply len={}", bytes.len()).into());
    }
    let mut values = Vec::new();
    for at in 0..8 {
        values.push(i64::from_le_bytes(bytes[1 + at * 8..9 + at * 8].try_into()?).to_string());
    }
    let count = usize::from(bytes[69]);
    if bytes.len() != 71 + count {
        return Err(format!("title projection count={count} len={}", bytes.len()).into());
    }
    let earned: Vec<String> = bytes[70..70 + count].iter().map(u8::to_string).collect();
    Ok(format!(
        "values={}\ndeaths={}\nkills={}\nearned={}\nselected={}\n",
        values.join(","),
        u16::from_le_bytes(bytes[65..67].try_into()?),
        u16::from_le_bytes(bytes[67..69].try_into()?),
        earned.join(","),
        bytes[70 + count]
    ))
}

async fn durable_titles(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<(Option<i16>, Option<i64>, String, Vec<i16>)> {
    Ok(sqlx::query_as(
        "SELECT s.title, s.revision, COALESCE((
            SELECT jsonb_agg(to_jsonb(t) ORDER BY t.title)::text
            FROM game_character_titles t WHERE t.character_id = r.character_id
         ), '[]'), ARRAY(
            SELECT t.title FROM game_character_titles t
            WHERE t.character_id = r.character_id ORDER BY t.title
         )
         FROM game_character_roots r
         LEFT JOIN game_character_title_selection s USING (character_id)
         WHERE r.character_id = encode($1, 'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?)
}

// The level-100 sorcerer has 1590 oz capacity and carries the 222.70 oz
// packet-character loadout. Title commands must never change either value.
const OPENING_CAPACITY: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity =
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
        capacity: 159_000,
        free: 136_730,
    };

fn validate_opening_capacity(
    seen: bool,
    value: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
) -> TestResult {
    if seen || value != OPENING_CAPACITY {
        return Err(format!("P12a unexpected opening capacity: seen={seen} value={value:?} expected={OPENING_CAPACITY:?}").into());
    }
    Ok(())
}

fn selected_capabilities_csv(client: &DevClientSession) -> String {
    client
        .selected_capabilities()
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

async fn require_opening_capacity(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;

    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err("P12a inventory capacity capability was not negotiated".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    verdict::Harness::global().bounded_wait(deadline, "opening capacity");
    let mut opening = false;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::InventoryCapacity(delta) => {
                    validate_opening_capacity(opening, delta.value)?;
                    opening = true;
                    evidence(&format!(
                        "P12A_OPENING_CAPACITY session={} sequence={} capacity={} free={}",
                        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                        delta.server_sequence,
                        delta.value.capacity,
                        delta.value.free
                    ));
                }
                SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::QuestLog(_)
                | SessionEvent::NpcConversation(_)
                | SessionEvent::NpcTradeWindow(_) => {
                    return Err(format!(
                        "P12a unexpected delta before titles in domain {}",
                        event.domain_id()
                    )
                    .into());
                }
                _ => {}
            }
        }
        if opening {
            return full_row_p12a::check_queued_frames(client, "opening capacity", &mut 0);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P12a missing opening capacity before title commands".into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P12a capture directory absent")?;
    let root = Path::new(&root);
    character_prep::declare_seeded("P12a.client", "level-100", "exercise both level titles");
    let mut client = full_row_p12a::prepare_level_fixture(clients, 0x30, 0x32).await?;
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let page = info::PageRequest::new(0, 50).ok_or("page")?;
    let character = clients.characters.get(1).ok_or("P12a character absent")?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let level: i64 = sqlx::query_scalar(
        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if level != 100 {
        return Err(format!("P12a persisted level={level}, expected 100").into());
    }
    let inventory = full_row_p12a::carried_inventory(&mut database, character).await?;
    require_opening_capacity(&mut client).await?;
    let initial = send(&mut client, info::CharacterInfoOperation::QuerySelf(page)).await?;
    let earned_title = info::CharacterTitle::Trolltrasher;
    let unearned = info::CharacterTitle::ReigningDromeChampion;
    if initial.status != CommandStatus::Accepted
        || initial.payload.get(69..)
            != Some(&[
                2,
                info::CharacterTitle::Cyclopscamper.id(),
                earned_title.id(),
                0,
            ])
    {
        return Err(format!(
            "P12a expected exactly Cyclopscamper and Trolltrasher, neither selected: {initial:?}"
        )
        .into());
    }
    let preselect = durable_titles(&mut database, character).await?;
    let expected_earned = [
        i16::from(info::CharacterTitle::Cyclopscamper.id()),
        i16::from(earned_title.id()),
    ];
    if preselect.3 != expected_earned {
        return Err(format!(
            "P12a durable earned titles {:?}, expected {expected_earned:?}",
            preselect.3
        )
        .into());
    }
    if preselect.0.is_some() || initial.payload.last() != Some(&0) {
        return Err("P12a fixture already has a selected title".into());
    }
    let select = send(
        &mut client,
        info::CharacterInfoOperation::Select(Some(earned_title)),
    )
    .await?;
    let durable = durable_titles(&mut database, character).await?;
    let revision = u64::try_from(preselect.1.unwrap_or(0))?
        .checked_add(1)
        .ok_or("P12a selection revision overflow")?;
    let mut expected_select = vec![3];
    expected_select.extend(revision.to_le_bytes());
    if select.status != CommandStatus::Accepted
        || select.payload != expected_select
        || durable.0 != Some(i16::from(earned_title.id()))
        || durable.1 != Some(i64::try_from(revision)?)
        || durable.2 != preselect.2
        || durable.3 != expected_earned
    {
        return Err(format!(
            "P12a earned Select did not persist the expected title and revision: {select:?}"
        )
        .into());
    }
    let query = send(&mut client, info::CharacterInfoOperation::QuerySelf(page)).await?;
    if query.status != CommandStatus::Accepted {
        return Err(format!(
            "QuerySelf status={:?} session={} command_id={} server_sequence={} payload={:?}",
            query.status,
            uuid_text(&session),
            query.command_id,
            query.server_sequence,
            query.payload
        )
        .into());
    }
    let before = summary(&query.payload)?;
    if query.payload.get(69..)
        != Some(&[
            2,
            info::CharacterTitle::Cyclopscamper.id(),
            earned_title.id(),
            earned_title.id(),
        ])
    {
        return Err(format!("P12a selected title absent from query: {query:?}").into());
    }
    let refused = send(
        &mut client,
        info::CharacterInfoOperation::Select(Some(unearned)),
    )
    .await?;
    if refused.status != CommandStatus::Rejected
        || info::decode_ineligible_title(&refused.payload) != Some(unearned)
    {
        return Err(format!("unearned Select was not rejected: {refused:?}").into());
    }
    if durable_titles(&mut database, character).await? != durable {
        return Err("P12a refused Select changed durable title state before refresh".into());
    }
    let same = send(&mut client, info::CharacterInfoOperation::QuerySelf(page)).await?;
    if same.status != CommandStatus::Accepted
        || same.payload != query.payload
        || durable_titles(&mut database, character).await? != durable
    {
        return Err(format!("P12a refusal changed same-session title state: {same:?}").into());
    }
    full_row_p12a::logout_once(&mut client, "durability", &mut 0).await?;
    let initial_capabilities = selected_capabilities_csv(&client);
    drop(client);
    let mut fresh = connect_world(clients, 0x31).await?;
    let after_session = *fresh.join_snapshot().game_session_id.as_bytes();
    if after_session == session || durable_titles(&mut database, character).await? != durable {
        return Err("P12a relog did not preserve the original selection and earned rows".into());
    }
    require_opening_capacity(&mut fresh).await?;
    let after = send(&mut fresh, info::CharacterInfoOperation::QuerySelf(page)).await?;
    if after.status != CommandStatus::Accepted
        || after.payload != query.payload
        || durable_titles(&mut database, character).await? != durable
    {
        return Err(format!("P12a relog query did not preserve titles: {after:?}").into());
    }
    if full_row_p12a::carried_inventory(&mut database, character).await? != inventory {
        return Err("P12a durable carried inventory changed across selection and relog".into());
    }
    fresh.service_liveness(Duration::from_millis(250)).await?;
    full_row_p12a::check_queued_frames(&mut fresh, "fresh relog", &mut 0)?;
    evidence(&format!(
        "P12A_CLIENT_DURABLE earned={expected_earned:?} selected={} revision={revision} unchanged_after_refusal_and_relog=true",
        earned_title.id()
    ));
    let after_capabilities = selected_capabilities_csv(&fresh);
    let expected = format!(
        "{before}refused_title={}\nsession={}\nafter_session={}\ncapabilities={initial_capabilities}\nafter_capabilities={after_capabilities}\ninitial_result={}\nselect_result={}\nquery_result={}\nrefused_result={}\nsame_result={}\nafter_result={}\n",
        unearned.id(),
        uuid_text(&session),
        uuid_text(&after_session),
        response_metadata(&initial),
        response_metadata(&select),
        response_metadata(&query),
        response_metadata(&refused),
        response_metadata(&same),
        response_metadata(&after)
    );
    capture(root, "p12a-initial.bin", &initial.payload)?;
    capture(root, "p12a-select.bin", &select.payload)?;
    capture(root, "p12a-same.bin", &same.payload)?;
    capture(root, "p12a-query.bin", &query.payload)?;
    capture(root, "p12a-refused.bin", &refused.payload)?;
    capture(root, "p12a-query-after.bin", &after.payload)?;
    capture(root, "p12a-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P12a.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P12a.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P12a.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
#[test]
fn p12a_opening_capacity_rejects_changed_values_and_duplicate_publications() -> TestResult {
    validate_opening_capacity(false, OPENING_CAPACITY)?;
    for wrong in [
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
            capacity: OPENING_CAPACITY.capacity + 1,
            ..OPENING_CAPACITY
        },
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
            free: OPENING_CAPACITY.free - 1,
            ..OPENING_CAPACITY
        },
    ] {
        assert!(validate_opening_capacity(false, wrong).is_err());
    }
    assert!(validate_opening_capacity(true, OPENING_CAPACITY).is_err());
    Ok(())
}
