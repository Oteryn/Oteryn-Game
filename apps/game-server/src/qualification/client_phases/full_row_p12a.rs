//! P12a concrete player scenario, derived from the matrix/re-audit and the
//! `character_title` durability owner:
//! 1. Send `QuerySelf`; require an accepted, well-formed character-info projection and retain
//!    its earned titles and selected title.
//! 2. Send `Unlock` for a title whose qualification was earned by the packet's ordinary player
//!    actions; require the correlated `[2, title]` reply, then query and require the earned set.
//! 3. Send `Select(title)`; require an accepted revision reply, then query and require the
//!    selected-title state delta.
//! 4. Send `Select` for a title not earned by the character; require rejection and query again
//!    to prove that the earned set and selected title did not change.
//! 5. Send `Unlock(Reigning Drome Champion)` to exercise the expiring-title path. If accepted,
//!    select it and require it in the projection; if the playable server cannot establish the
//!    preceding-rota top-five fact, report the observed refusal and the missing server path.
//! 6. Send ordinary logout, make a fresh admission, and query again; require a different game
//!    session and the same durable earned/selected state established by steps 2-4.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterInfoOperation,
    CharacterTitle, PageRequest,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Titles {
    earned: Vec<CharacterTitle>,
    selected: Option<CharacterTitle>,
}

async fn command(
    client: &mut DevClientSession,
    operation: CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let payload = encode_operation(operation);
    Ok(client
        .session_mut()
        .gated_command(
            CAPABILITY_CHARACTER_INFO_V1,
            COMMAND_TYPE_CHARACTER_INFO,
            &payload,
        )
        .await?)
}

// The dev client exposes the generic native command adapter but no character-info helper.
// Keep this packet-local encoder byte-for-byte aligned with protocol-oteryn's operation shape.
fn encode_operation(operation: CharacterInfoOperation) -> Vec<u8> {
    match operation {
        CharacterInfoOperation::QueryPremium => vec![5],
        CharacterInfoOperation::QuerySelf(page) => {
            let [a, b] = page.offset.to_le_bytes();
            vec![0, a, b, page.limit]
        }
        CharacterInfoOperation::QueryVisible { character, page } => {
            let mut bytes = vec![1];
            bytes.extend_from_slice(&character);
            bytes.extend_from_slice(&page.offset.to_le_bytes());
            bytes.push(page.limit);
            bytes
        }
        CharacterInfoOperation::Unlock(title) => vec![2, title.id()],
        CharacterInfoOperation::Select(title) => {
            vec![3, title.map_or(0, CharacterTitle::id)]
        }
        CharacterInfoOperation::LookVisible { character } => {
            let mut bytes = vec![4];
            bytes.extend_from_slice(&character);
            bytes
        }
    }
}

fn titles(payload: &[u8]) -> TestResult<Titles> {
    if payload.first() != Some(&0) || payload.len() < 71 {
        return Err(format!(
            "step query: malformed character-info reply len={}",
            payload.len()
        )
        .into());
    }
    let count = usize::from(payload[69]);
    if count > oteryn_protocol_oteryn::character_info::TITLE_COUNT || payload.len() != 71 + count {
        return Err(format!(
            "step query: invalid title projection count={count} len={}",
            payload.len()
        )
        .into());
    }
    let mut earned = Vec::with_capacity(count);
    for raw in &payload[70..70 + count] {
        let title = CharacterTitle::from_id(*raw)
            .ok_or_else(|| format!("step query: unknown earned title id={raw}"))?;
        if earned.contains(&title) {
            return Err(format!("step query: duplicate earned title id={raw}").into());
        }
        earned.push(title);
    }
    let selected = match payload[70 + count] {
        0 => None,
        raw => Some(
            CharacterTitle::from_id(raw)
                .ok_or_else(|| format!("step query: unknown selected title id={raw}"))?,
        ),
    };
    if selected.is_some_and(|selected| !earned.contains(&selected)) {
        return Err("step query: selected title absent from earned set".into());
    }
    Ok(Titles { earned, selected })
}

async fn query(client: &mut DevClientSession) -> TestResult<Titles> {
    let page = PageRequest::new(0, 1).ok_or("step query: invalid page")?;
    let reply = command(client, CharacterInfoOperation::QuerySelf(page)).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step query: session={} reply={reply:?}",
            uuid_text(client.join_snapshot().game_session_id.as_bytes())
        )
        .into());
    }
    titles(&reply.payload)
}

// The session validates wire envelopes and result correlation while draining
// through the one logout request. Inspect every queued delta and duplicate reply.
pub(super) async fn logout_once(
    client: &mut DevClientSession,
    step: &str,
    capacity_publications: &mut u8,
) -> TestResult {
    let reply = client.session_mut().logout().await?;
    check_queued_frames(client, step, capacity_publications)?;
    if reply.status != CommandStatus::Accepted
        || reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err(format!("step {step} logout: observed reply={reply:?}").into());
    }
    Ok(())
}

pub(super) fn check_queued_frames(
    client: &mut DevClientSession,
    step: &str,
    capacity_publications: &mut u8,
) -> TestResult {
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("P12a {step} duplicate command replies: {duplicates:?}").into());
    }
    for event in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &event
            && *capacity_publications > 0
        {
            *capacity_publications -= 1;
            evidence(&format!(
                "P12A_CAPACITY step={step:?} sequence={} value={:?}",
                delta.server_sequence, delta.value
            ));
            continue;
        }
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::QuestLog(_)
                | SessionEvent::NpcConversation(_)
                | SessionEvent::NpcTradeWindow(_)
        ) {
            return Err(format!(
                "P12a {step} unexpected delta in domain {}",
                event.domain_id()
            )
            .into());
        }
    }
    Ok(())
}

/// Check the durable carried graph, including each item's exact parent and slot.
pub(super) async fn carried_inventory(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE carried(item_instance_id, placement) AS (
             SELECT item_instance_id, to_jsonb(b)
             FROM game_item_container_slots b WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, to_jsonb(e)
             FROM game_character_equipment_slots e WHERE character_id=encode($1,'hex')::uuid
         ), edges AS (
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e) AS placement
             FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e)
             FROM game_item_nested_entries e
         ), items(item_instance_id, placement) AS (
             SELECT item_instance_id,placement FROM carried
             UNION
             SELECT e.item_instance_id,e.placement FROM edges e
             JOIN items i ON i.item_instance_id=e.parent_item_instance_id
         )
         SELECT COALESCE(jsonb_agg(jsonb_build_array(to_jsonb(t),i.placement)
             ORDER BY i.item_instance_id,i.placement)::text, '[]')
         FROM items i JOIN game_item_instances t USING (item_instance_id)",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?)
}

fn inert_refusal(
    status: CommandStatus,
    payload: &[u8],
    title: CharacterTitle,
    before: &Titles,
    after: &Titles,
) -> bool {
    status == CommandStatus::Rejected
        && oteryn_protocol_oteryn::character_info::decode_ineligible_title(payload) == Some(title)
        && before == after
}

pub(super) async fn prepare_level_fixture(
    clients: &SeamClients<'_>,
    preparation_tag: u8,
    fresh_tag: u8,
) -> TestResult<DevClientSession> {
    let mut preparation = connect_world(clients, preparation_tag).await?;
    let preparation_session = preparation.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        "p12a-level".into(),
    )
    .await?;
    // The seed can publish both the opening capacity and its level adjustment.
    logout_once(&mut preparation, "level fixture", &mut 2).await?;
    drop(preparation);
    let client = connect_world(clients, fresh_tag).await?;
    if client.join_snapshot().game_session_id == preparation_session {
        return Err("P12a preparation reused the old session".into());
    }
    Ok(client)
}

const ROTATION_SECONDS: u32 = oteryn_gameplay_durability::durability::tibiadrome::ROTATION_SECONDS;
const OBSERVATION_WINDOW: Duration = Duration::from_secs(120);
// Leave ten seconds inside the observation window for the post-boundary replies.
const OBSERVATION_START_LEAD_MS: i64 = 110_000;

async fn server_now_ms(database: &mut sqlx::PgConnection) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(database)
            .await?,
    )
}

async fn wait_for_observation_window(
    database: &mut sqlx::PgConnection,
    client: &mut DevClientSession,
    boundary: u32,
    capacity_publications: &mut u8,
) -> TestResult {
    let boundary_ms = i64::from(boundary) * 1000;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(u64::from(ROTATION_SECONDS));
    verdict::Harness::global().bounded_wait(deadline, "wait-for-drome-window");
    loop {
        let now = server_now_ms(database).await?;
        let remaining = boundary_ms - now;
        evidence(&format!(
            "P12A_PREWAIT server_now_ms={now} server_rotation_ends={boundary} remaining_ms={remaining}"
        ));
        if remaining <= 0 {
            return Err("P12a rotation crossed before the observation window opened".into());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P12a timed out waiting for the rotation observation window".into());
        }
        if remaining <= OBSERVATION_START_LEAD_MS {
            return Ok(());
        }
        let service_ms = u64::try_from(remaining - OBSERVATION_START_LEAD_MS)?.min(60_000);
        client
            .service_liveness(Duration::from_millis(service_ms))
            .await?;
        check_queued_frames(client, "before rotation window", capacity_publications)?;
    }
}

async fn prepare_title_inputs(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        "P12a.full",
        "level-100,preceding-drome-score",
        "ordinary title qualification and a completed rotation exceed the live row budget",
    );
    let client = prepare_level_fixture(clients, 0xc0, 0xc1).await?;
    let character = clients.characters.get(1).ok_or("P12a character absent")?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut transaction = database.begin().await?;
    let level: i64 = sqlx::query_scalar(
        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *transaction)
    .await?;
    if level != 100 {
        return Err(format!("P12a persisted level={level}, expected 100").into());
    }
    let rotation: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) / $1)::bigint - 1")
            .bind(i64::from(ROTATION_SECONDS))
            .fetch_one(&mut *transaction)
            .await?;
    sqlx::query(
        "INSERT INTO game_tibiadrome_scores(world_id,rotation,character_id,level,experience)
         VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,20,1000)",
    )
    .bind(clients.world.as_slice())
    .bind(rotation)
    .bind(character.as_slice())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    evidence(&format!(
        "P12A_FIXTURE level={level} previous_rotation={rotation} score_level=20 experience=1000"
    ));
    Ok(client)
}

async fn rotation_boundary(client: &mut DevClientSession) -> TestResult<u32> {
    use oteryn_protocol_oteryn::arena::{
        ArenaAction, CAPABILITY_ARENA_V1, COMMAND_TYPE_ARENA_MATCH, DromeAction, DromeResult,
        encode_match_request,
    };
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ARENA_V1)
    {
        return Err(format!(
            "P12a Arena capability {CAPABILITY_ARENA_V1} was not selected at admission"
        )
        .into());
    }
    let payload = encode_match_request(ArenaAction::Drome(DromeAction::Status))
        .map_err(|error| format!("Drome schedule request: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(CAPABILITY_ARENA_V1, COMMAND_TYPE_ARENA_MATCH, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Drome schedule refused: {reply:?}").into());
    }
    let status = DromeResult::decode(&reply.payload)
        .map_err(|error| format!("Drome schedule decode: {error:?}, reply={reply:?}"))?;
    if status.disposition != 1 || status.rotation_ends == 0 {
        return Err(format!("Drome schedule unavailable: {reply:?}").into());
    }
    Ok(status.rotation_ends)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut client = prepare_title_inputs(clients).await?;
    let character = clients.characters.get(1).ok_or("P12a character absent")?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let inventory = carried_inventory(&mut database, character).await?;
    let initial_session = client.join_snapshot().game_session_id;
    let initial = query(&mut client).await?;
    let earned = CharacterTitle::Trolltrasher;
    if !initial.earned.contains(&earned) || initial.selected == Some(earned) {
        return Err(format!("P12a unexpected initial ordinary title state {initial:?}").into());
    }

    let unlock = command(&mut client, CharacterInfoOperation::Unlock(earned)).await?;
    if unlock.status != CommandStatus::Accepted || unlock.payload != [2, earned.id()] {
        return Err(format!("step 2 unlock {}: observed reply={unlock:?}", earned.name()).into());
    }
    let after_unlock = query(&mut client).await?;
    if !after_unlock.earned.contains(&earned) {
        return Err(format!(
            "step 2 unlock {}: accepted reply missing earned-state delta",
            earned.name()
        )
        .into());
    }

    let select = command(&mut client, CharacterInfoOperation::Select(Some(earned))).await?;
    if select.status != CommandStatus::Accepted
        || select.payload.len() != 9
        || select.payload[0] != 3
    {
        return Err(format!("step 3 select {}: observed reply={select:?}", earned.name()).into());
    }
    let selected = query(&mut client).await?;
    if selected.selected != Some(earned) {
        return Err(format!("step 3 select {}: projection={selected:?}", earned.name()).into());
    }

    let refused = CharacterTitle::AdeptEnhancer;
    if selected.earned.contains(&refused) {
        return Err("P12a refusal title is already earned".into());
    }
    let rejection = command(&mut client, CharacterInfoOperation::Select(Some(refused))).await?;
    let retained = query(&mut client).await?;
    if !inert_refusal(
        rejection.status,
        &rejection.payload,
        refused,
        &selected,
        &retained,
    ) {
        return Err(format!(
            "step=select-unearned title={} observed={rejection:?} retained={retained:?}",
            refused.name()
        )
        .into());
    }

    let drome = CharacterTitle::ReigningDromeChampion;
    let expiry = command(&mut client, CharacterInfoOperation::Unlock(drome)).await?;
    if expiry.status != CommandStatus::Accepted || expiry.payload != [2, drome.id()] {
        return Err(format!("step 5 expiring unlock: observed reply={expiry:?}").into());
    }
    let selected_drome = command(&mut client, CharacterInfoOperation::Select(Some(drome))).await?;
    let revision = match selected_drome.payload.as_slice() {
        [3, revision @ ..] if selected_drome.status == CommandStatus::Accepted => {
            i64::from_le_bytes(revision.try_into()?)
        }
        _ => {
            return Err(
                format!("step 5 expiring select: observed reply={selected_drome:?}").into(),
            );
        }
    };
    let champion = query(&mut client).await?;
    if champion.selected != Some(drome) || !champion.earned.contains(&drome) {
        return Err(format!("P12a champion projection after select: {champion:?}").into());
    }

    logout_once(&mut client, "selection", &mut 1).await?;
    drop(client);
    let mut fresh = connect_character_with_capabilities(
        clients,
        0xc2,
        1,
        &[oteryn_protocol_oteryn::arena::CAPABILITY_ARENA_V1],
    )
    .await?;
    if fresh.join_snapshot().game_session_id == initial_session {
        return Err("step 6 fresh admission reused prior game session".into());
    }
    let mut capacity_publications = 1;
    if carried_inventory(&mut database, character).await? != inventory {
        return Err("P12a durable carried inventory changed across selection and relog".into());
    }
    let durable = query(&mut fresh).await?;
    if durable != champion {
        return Err(
            format!("P12a titles changed on relog: {durable:?}, expected {champion:?}").into(),
        );
    }
    let boundary = rotation_boundary(&mut fresh).await?;
    let boundary_ms = i64::from(boundary) * 1000;
    let champion_id = i16::from(drome.id());
    let previous_rotation = i64::from(boundary / ROTATION_SECONDS) - 2;
    let award: (i64, i32, i32) = sqlx::query_as(
        "SELECT rank, potions, claimed FROM game_tibiadrome_awards
         WHERE world_id=encode($1,'hex')::uuid AND rotation=$2
           AND character_id=encode($3,'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .bind(previous_rotation)
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if award != (1, 3, 0) {
        return Err(format!("P12a wrong server-published Drome award: {award:?}").into());
    }
    let expiry_ms: i64 = sqlx::query_scalar(
        "SELECT expires_at_unix_ms FROM game_character_titles
         WHERE character_id=encode($1,'hex')::uuid AND title=$2",
    )
    .bind(character.as_slice())
    .bind(champion_id)
    .fetch_one(&mut database)
    .await?;
    if expiry_ms != boundary_ms {
        return Err(format!("P12a durable expiry {expiry_ms}, expected {boundary_ms}").into());
    }
    wait_for_observation_window(
        &mut database,
        &mut fresh,
        boundary,
        &mut capacity_publications,
    )
    .await?;
    let deadline = tokio::time::Instant::now() + OBSERVATION_WINDOW;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let expired = tokio::time::timeout_at(deadline, async {
        if query(&mut fresh).await? != champion {
            return Err::<_, Box<dyn std::error::Error>>(
                "P12a champion was not observed before the boundary inside the window".into(),
            );
        }
        let before = server_now_ms(&mut database).await?;
        if before >= boundary_ms {
            return Err("P12a pre-expiry observation crossed the boundary".into());
        }
        evidence(&format!(
            "P12A_ROTATION_WAIT server_now_ms={before} server_rotation_ends={boundary} limit_seconds=120"
        ));
        loop {
            fresh.service_liveness(Duration::from_millis(250)).await?;
            check_queued_frames(&mut fresh, "rotation wait", &mut capacity_publications)?;
            let now = server_now_ms(&mut database).await?;
            if now >= boundary_ms {
                let next = rotation_boundary(&mut fresh).await?;
                if Some(next) != boundary.checked_add(ROTATION_SECONDS) {
                    return Err(format!("P12a after boundary: next={next}, previous={boundary}").into());
                }
                evidence(&format!(
                    "P12A_ROTATION_ADVANCED server_now_ms={now} previous_end={boundary} next_end={next}"
                ));
                break;
            }
        }
        query(&mut fresh).await
    })
    .await
    .map_err(|_| format!("step 5 expiry: server rotation boundary {boundary} was not observed within 120s"))??;
    if carried_inventory(&mut database, character).await? != inventory {
        return Err("P12a durable carried inventory changed at expiry".into());
    }
    let mut expected_expired = champion;
    expected_expired.selected = None;
    expected_expired.earned.retain(|title| *title != drome);
    if expired != expected_expired {
        return Err(format!("Drome title survived rotation: {expired:?}").into());
    }
    let final_session = fresh.join_snapshot().game_session_id;
    logout_once(&mut fresh, "expiry", &mut capacity_publications).await?;
    drop(fresh);
    let mut final_client = connect_world(clients, 0xc3).await?;
    let selection: (Option<i16>, i64) = sqlx::query_as(
        "SELECT title, revision FROM game_character_title_selection
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if final_client.join_snapshot().game_session_id == final_session
        || query(&mut final_client).await? != expected_expired
        || selection
            != (
                None,
                revision.checked_add(1).ok_or("P12a revision overflow")?,
            )
        || carried_inventory(&mut database, character).await? != inventory
    {
        return Err("P12a expired selection or inventory changed across final relog".into());
    }
    check_queued_frames(&mut final_client, "final relog", &mut 1)?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(u64::from(ROTATION_SECONDS) + 180),
        verdict::observe(journey(clients)),
    )
    .await;
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step=title-journey observed=rotation-budget-timeout".into()),
    };
    if let Some(error) = &failure {
        evidence(&format!("P12A_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario=P12a.full status={} seconds={:.3}",
        if failure.is_none() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_cannot_carry_a_title_receipt() {
        let empty = Titles {
            earned: Vec::new(),
            selected: None,
        };
        let title = CharacterTitle::Trolltrasher;
        assert!(inert_refusal(
            CommandStatus::Rejected,
            &[title.id()],
            title,
            &empty,
            &empty
        ));
        assert!(!inert_refusal(
            CommandStatus::Rejected,
            &[],
            title,
            &empty,
            &empty
        ));
        assert!(!inert_refusal(
            CommandStatus::Rejected,
            &[3],
            title,
            &empty,
            &empty
        ));
    }

    #[test]
    fn title_projection_requires_correlated_selected_earned_state() -> TestResult {
        let mut payload = vec![0; 71];
        payload[69] = 1;
        payload.insert(70, CharacterTitle::AdeptArmorer.id());
        payload[71] = CharacterTitle::AdeptArmorer.id();
        assert_eq!(
            titles(&payload)?.selected,
            Some(CharacterTitle::AdeptArmorer)
        );
        payload[71] = CharacterTitle::Globetrotter.id();
        assert!(titles(&payload).is_err());
        Ok(())
    }
}
