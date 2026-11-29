//! G34: ENGNPC NPC/quest receipts (#3050). A quest NPC offer commits its track write and the
//! quest receipt atomically (`crates/gameplay/dispatch/src/gameplay_transport/npc_command/
//! reward_callbacks.rs`).
//! Start Hanna's citizen-hat mission through the authored prompt and confirmation.
//! Require the NPC conversation reply, then verify each track and its bound receipt
//! before logout and after fresh admission.
use super::harness_support;
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_dev_client::{
    client_runtime::npc_dialogue::send_talk as native_talk, client_ui::npc_dialogue,
};
use oteryn_protocol_oteryn::{CommandStatus, npc_service as wire};
use sqlx::Connection;

const NPC: &str = "oteryn:npc.hanna";
const HANNA_PLACEMENT: TilePos = TilePos {
    x: 32408,
    y: 32220,
    floor: -7,
};
const QUEST: &str = "oteryn:quest.outfit_and_addon_quests";
const TRANSITION: &str = "oteryn:quest-reward/qb-citizen-hat-start";

const TRACKS: [&str; 2] = [
    "oteryn:quest-progress/quest/u7_8/citizen_outfits/addon_hat",
    "oteryn:quest-progress/quest/u7_8/citizen_outfits/mission_hat",
];
const PROMPT: &str = "Pretty, isn't it? My friend Amber taught me how to make it, but I could help you with one if you like. What do you say?";
// Tibia Fandom, Citizen Outfits Quest/Spoiler, Feather Hat transcript.
const CONFIRMATION: &str = "Okay, here we go, listen closely! I need a few things... a basic hat of course, maybe a legion helmet would do. Then about 100 chicken feathers... and 50 honeycombs as glue. That's it, come back to me once you gathered it!";
const RETURN_PROMPT: &str = "Oh, you're back already? Did you bring a legion helmet, 100 chicken feathers and 50 honeycombs?";
// Crystal 201189f8, data-global/npc/hanna.lua, topic 2 with no legion helmet.
const HELMET_REFUSAL: &str = "Sorry, but I can't see a legion helmet.";

#[path = "../../../tests/support/authority_cases/engnpc_atomic_tracks.rs"]
mod engnpc_atomic_tracks;

fn is_citizen_hat_grant(key: &str) -> bool {
    matches!(
        key.strip_prefix("oteryn:outfit.citizen/quest-grant/"),
        Some("2" | "3" | "female/2" | "female/3" | "male/2" | "male/3")
    )
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G34.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn dialogue_matches(lines: &[String], expected: &str) -> bool {
    lines == [expected]
}

fn greeting(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("missing own entity view")?;
    let name = entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .and_then(|entity| entity.display_name)
        .ok_or("missing own display name")?;
    Ok(format!(
        "Oh, please come in, {}. What do you need? Have a look at my wonderful {{offers}} in gems and jewellery.",
        name.as_str().map_err(|_| "invalid own display name")?
    ))
}

type AccountUnlocks = Vec<(String, String)>;

async fn account_unlocks(clients: &SeamClients<'_>) -> TestResult<AccountUnlocks> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let grants = sqlx::query_as(
        "SELECT u.unlock_key, u.grant_occurrence_id::text FROM game_account_appearance_unlocks u \
         JOIN game_character_roots r ON r.account_id = u.account_id \
         WHERE r.character_id = encode($1, 'hex')::uuid ORDER BY u.unlock_key, u.grant_occurrence_id",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    Ok(grants)
}

fn check_account_unlocks(expected: &AccountUnlocks, observed: &AccountUnlocks) -> TestResult<()> {
    if observed != expected {
        return Err(format!("step=appearance;expected={expected:?};observed={observed:?}").into());
    }
    Ok(())
}

async fn require_unchanged_unlocks(
    clients: &SeamClients<'_>,
    expected: &AccountUnlocks,
) -> TestResult<()> {
    check_account_unlocks(expected, &account_unlocks(clients).await?)
}

async fn track_value(clients: &SeamClients<'_>, track: &str) -> TestResult<Option<i64>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE character_id = encode($1, 'hex')::uuid AND track_key = $2",
    )
    .bind(clients.characters[1].as_slice())
    .bind(track)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(value)
}

fn receipt_effect_matches(keys: &[String], before: &[i64], after: &[i64], completes: bool) -> bool {
    !completes
        && keys.len() == TRACKS.len()
        && TRACKS
            .iter()
            .all(|track| keys.iter().any(|key| key == track))
        && before == [0, 0]
        && after == [1, 1]
}

type ReceiptRow = (String, String, Vec<String>, Vec<i64>, Vec<i64>, bool, bool);

fn validate_receipt(track: &str, receipts: &[ReceiptRow]) -> TestResult<Option<String>> {
    match receipts {
        [] => Ok(None),
        [(identity, transition, keys, before, after, completes, bound)] => {
            if transition != TRANSITION
                || !bound
                || !receipt_effect_matches(keys, before, after, *completes)
            {
                return Err(format!(
                    "step=receipt;transition={transition};bound={bound};keys={keys:?};before={before:?};after={after:?};completes={completes}"
                ).into());
            }
            Ok(Some(identity.clone()))
        }
        _ => Err(format!(
            "track={track};expected=one-command-receipt;observed={}",
            receipts.len()
        )
        .into()),
    }
}

/// Count all receipts for this wire command before checking transition and track binding.
async fn bound_receipt(
    clients: &SeamClients<'_>,
    track: &str,
    session: &[u8; 16],
    command: u64,
) -> TestResult<Option<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let receipts: Vec<ReceiptRow> = sqlx::query_as(
        "SELECT concat_ws(':', r.cause_id, r.cause_ordinal, r.committed_character_revision), \
                r.transition_key, r.track_keys, r.values_before, r.values_after, r.completes, \
                r.cause_kind = 'command' AND r.quest_key = $7 AND COALESCE(r.values_after[array_position(r.track_keys, $2)] = $3 \
                    AND r.values_before[array_position(r.track_keys, $2)] = $4, FALSE) \
                AND EXISTS(SELECT 1 FROM game_character_quest_tracks t \
                    WHERE t.character_id = r.character_id AND t.track_key = $2 \
                      AND t.committed_character_revision = r.committed_character_revision \
                      AND t.quest_key = $7 AND t.value = $3 \
                      AND t.xmin::text = mod(r.created_xact_id::text::numeric, 4294967296)::text) \
         FROM game_character_quest_receipts r \
         WHERE r.character_id = encode($1, 'hex')::uuid \
           AND r.cause_id = encode($5, 'hex')::uuid \
           AND r.cause_ordinal = $6::text::numeric LIMIT 2",
    )
    .bind(clients.characters[1].as_slice())
    .bind(track)
    .bind(1_i64)
    // The quest-start receipt encodes the unstarted state as zero.
    .bind(0_i64)
    .bind(session.as_slice())
    .bind(command.to_string())
    .bind(QUEST)
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    validate_receipt(track, &receipts)
}

async fn require_receipt_count(clients: &SeamClients<'_>, expected: i64) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts \
         WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    if count != expected {
        return Err(format!(
            "step=receipt;expected-character-receipts={expected};observed={count}"
        )
        .into());
    }
    Ok(())
}

fn expect_no_conversation(events: Vec<SessionEvent>) -> TestResult {
    for event in &events {
        check_collateral(event)?;
    }
    if let Some(SessionEvent::NpcConversation(delta)) = events
        .into_iter()
        .find(|event| matches!(event, SessionEvent::NpcConversation(_)))
    {
        return Err(format!(
            "step=reply;observed=unsolicited-conversation;sequence={};reply={:?}",
            delta.server_sequence, delta.value
        )
        .into());
    }
    Ok(())
}

async fn logout(client: &mut DevClientSession, url: &str) -> TestResult {
    expect_no_conversation(client.take_events())?;
    harness_support::asserted_logout(client, url).await?;
    expect_no_conversation(client.take_events())
}

fn conversation_batch_matches(
    replies: &[wire::NpcConversation],
    actor: oteryn_dev_client::EntityRef,
    expected_line: &str,
) -> bool {
    matches!(replies, [reply]
        if reply.open == Some((actor, wire::NpcConversationState::Open))
            && dialogue_matches(&reply.lines, expected_line))
}

fn conversation_after_result(
    events: Vec<SessionEvent>,
    result_sequence: u64,
) -> TestResult<Vec<wire::NpcConversation>> {
    let mut replies = Vec::new();
    for event in events {
        check_collateral(&event)?;
        if let SessionEvent::NpcConversation(delta) = event {
            if result_sequence.checked_add(1) != Some(delta.server_sequence) {
                return Err(format!(
                    "step=reply;observed=conversation-outside-command-publication;sequence={}",
                    delta.server_sequence
                )
                .into());
            }
            replies.push(delta.value);
        }
    }
    Ok(replies)
}

async fn send_talk(
    client: &mut DevClientSession,
    actor: oteryn_dev_client::EntityRef,
    text: &str,
    expected: wire::NpcIntentDisposition,
) -> TestResult<(u64, u64)> {
    expect_no_conversation(client.take_events())?;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: actor,
        text: text.into(),
    })
    .map_err(|error| format!("step=talk;encode={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let status = if expected == wire::NpcIntentDisposition::Rejected {
        CommandStatus::Rejected
    } else {
        CommandStatus::Accepted
    };
    if reply.status != status
        || wire::decode_npc_intent_result(&reply.payload).ok() != Some(expected)
    {
        return Err(format!("step=talk;text={text};observed={reply:?}").into());
    }
    Ok((reply.command_id, reply.server_sequence))
}

// A yes outside a quest topic is accepted as speech and publishes no reply.
async fn expect_inactive_yes(
    client: &mut DevClientSession,
    inputs: &mut Vec<ReplayInput>,
    actor: oteryn_dev_client::EntityRef,
) -> TestResult<()> {
    let marker = client.session_mut().frame_marker();
    send_talk(client, actor, "yes", wire::NpcIntentDisposition::Ok).await?;
    expect_no_conversation(client.take_events())?;
    inputs.push(talk_input(marker, client, actor, "yes", None));
    Ok(())
}

fn talk_disposition(expected: Option<&str>) -> wire::NpcIntentDisposition {
    if expected == Some(HELMET_REFUSAL) {
        wire::NpcIntentDisposition::Rejected
    } else {
        wire::NpcIntentDisposition::Ok
    }
}

async fn talk(
    client: &mut DevClientSession,
    inputs: &mut Vec<ReplayInput>,
    actor: oteryn_dev_client::EntityRef,
    text: &str,
    expected_line: &str,
) -> TestResult<u64> {
    let marker = client.session_mut().frame_marker();
    let (command_id, result_sequence) =
        send_talk(client, actor, text, talk_disposition(Some(expected_line))).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let replies = conversation_after_result(client.take_events(), result_sequence)?;
        if !replies.is_empty() {
            if !conversation_batch_matches(&replies, actor, expected_line) {
                return Err(format!(
                    "step=reply;npc={NPC};keyword={text};observed={replies:?};expected={expected_line:?}"
                )
                .into());
            }
            inputs.push(talk_input(marker, client, actor, text, Some(expected_line)));
            return Ok(command_id);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=reply;npc={NPC};keyword={text};observed=expected-conversation-effect-missing"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn same_inventory_contents(
    before: &oteryn_dev_client::CharacterInventory,
    after: &oteryn_dev_client::CharacterInventory,
) -> bool {
    fn item(item: &oteryn_protocol_oteryn::item_view::ItemEntry) -> (u16, u32, u32, u32) {
        (
            item.appearance_id,
            item.item_definition_ref.get(),
            item.count.get(),
            item.sub_type,
        )
    }
    before.main_backpack.as_ref().map(item) == after.main_backpack.as_ref().map(item)
        && before
            .entries
            .iter()
            .map(item)
            .eq(after.entries.iter().map(item))
        && before
            .equipment
            .iter()
            .map(|entry| (entry.slot, item(&entry.item)))
            .eq(after
                .equipment
                .iter()
                .map(|entry| (entry.slot, item(&entry.item))))
}

fn require_planned_position(planned: TilePos, actual: TilePos) -> TestResult {
    if planned != actual {
        return Err(format!(
            "step=walk;observed=unsolicited-displacement;planned={planned:?};actual={actual:?}"
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let npc = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == NPC)
        .ok_or("step=select;needed=hanna-placement")?;
    if !matches!(npc.placements.as_slice(), [placement]
        if (placement.x, placement.y, placement.floor)
            == (HANNA_PLACEMENT.x, HANNA_PLACEMENT.y, HANNA_PLACEMENT.floor))
    {
        return Err("step=select;observed=incorrect-hanna-placement".into());
    }
    let mut participants = clients.characters.to_vec();
    let captures = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?).join("g34");
    std::fs::create_dir(&captures)?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_G34_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    evidence(&format!(
        "FIXTURE row=G34.full source=node-bootstrap account={} character={:02x?}",
        accounts[1], characters[1]
    ));
    participants.push(characters[1]);
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let tracks_before = track_snapshot(&mut database, &participants).await?;
    let initial_capture = oteryn_dev_client::WireCaptureHandle::default();
    let mut client = connect_character_captured(clients, 0xe4, 1, Some(&initial_capture)).await?;
    let (initial_capacity, custody_before) =
        committed_baseline(&mut database, &clients.characters[1], &client).await?;
    let mut initial_inputs = Vec::new();
    let here = tile(client.world_spatial().actor_position)?;
    let path = route(world, here, |at| {
        npc.placements.iter().any(|p| {
            p.floor == at.floor
                && u32::from(at.x.abs_diff(p.x).max(at.y.abs_diff(p.y))) <= wire::TALK_RANGE_TILES
        })
    })
    .ok_or("step=select;needed=walkable-hanna-approach")?;
    if path.is_empty() {
        return Err("step=select;observed=already-at-approach".into());
    }
    for track in TRACKS {
        let value = track_value(clients, track).await?;
        if value.is_some() {
            logout(&mut client, clients.url).await?;
            return Err(format!("step=initial;track={track};observed=already:{value:?}").into());
        }
    }
    let unlocks_before = account_unlocks(clients).await?;
    if let Some((key, _)) = unlocks_before
        .iter()
        .find(|(key, _)| is_citizen_hat_grant(key))
    {
        return Err(
            format!("step=appearance;observed=preexisting-citizen-hat-grant;key={key}").into(),
        );
    }
    let mut wait_ms = 0;
    let mut planned_from = here;
    for direction in path {
        if wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(wait_ms)))
                .await?;
        }
        let from = tile(client.world_spatial().actor_position)?;
        require_planned_position(planned_from, from)?;
        let expected = destination(world, planned_from, direction)
            .ok_or("step=walk;observed=missing-planned-landing")?;
        initial_inputs.push(ReplayInput::Step {
            marker: client.session_mut().frame_marker(),
            direction: direction as u8,
        });
        let outcome = harness_support::route_step(&mut client, direction, from, expected).await?;
        planned_from = expected;
        wait_ms = outcome.step_wait_ms;
        verdict::Harness::global().progress("walk");
        expect_no_conversation(client.take_events())?;
    }
    let hanna = |client: &DevClientSession| -> TestResult<oteryn_dev_client::EntityRef> {
        let player = client.world_spatial().actor_position;
        let mut visible_hanna = client
            .world_entities()
            .ok_or("step=walk;observed=missing-entity-view")?
            .iter()
            .filter(|entity| {
                entity.kind == oteryn_dev_client::EntityKind::Npc
                    && entity
                        .display_name
                        .is_some_and(|name| name.as_str() == Ok("Hanna"))
                    && entity.position.floor == player.floor
                    && entity
                        .position
                        .x
                        .abs_diff(player.x)
                        .max(entity.position.y.abs_diff(player.y))
                        <= wire::TALK_RANGE_TILES
                    && tile(entity.position).ok() == Some(HANNA_PLACEMENT)
            });
        let actor = visible_hanna
            .next()
            .ok_or("step=walk;observed=npc-not-visible")?
            .entity;
        if visible_hanna.next().is_some() {
            return Err("step=walk;observed=ambiguous-hanna".into());
        }
        Ok(actor)
    };
    let actor = hanna(&client)?;
    let initial_session = *client.join_snapshot().game_session_id.as_bytes();
    let inventory_before = client
        .inventory()
        .cloned()
        .ok_or("missing initial inventory")?;
    let index = provisioning::item_index()?;
    for (id, expected) in [(3374, 0), (5890, 0), (5902, 0)] {
        let reference = provisioning::item_reference(&index, id)?;
        let observed: u32 = inventory_before
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == reference)
            .map(|entry| entry.count.get())
            .sum();
        if observed != expected {
            return Err(format!(
                "step=inventory;item={id};expected={expected};observed={observed}"
            )
            .into());
        }
    }
    require_receipt_count(clients, 0).await?;
    let expected_greeting = greeting(&client)?;
    talk(
        &mut client,
        &mut initial_inputs,
        actor,
        "hi",
        &expected_greeting,
    )
    .await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-by-greeting".into());
    }
    expect_inactive_yes(&mut client, &mut initial_inputs, actor).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    require_receipt_count(clients, 0).await?;
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    let prompt_command = talk(&mut client, &mut initial_inputs, actor, "addon", PROMPT).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    for track in TRACKS {
        if track_value(clients, track).await?.is_some() {
            return Err(
                format!("step=pre-confirmation;track={track};observed=premature-write").into(),
            );
        }
    }
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-before-confirmation".into());
    }
    require_receipt_count(clients, 0).await?;
    require_tracks(&mut database, &participants, &tracks_before).await?;
    let confirmation = talk(&mut client, &mut initial_inputs, actor, "yes", CONFIRMATION).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-by-confirmation".into());
    }
    require_receipt_count(clients, 1).await?;
    let mut committed_receipts = Vec::new();
    for track in TRACKS {
        let value = track_value(clients, track).await?;
        if value != Some(1) {
            return Err(format!("step=receipt;track={track};observed={value:?};expected=1").into());
        }
        committed_receipts.push(
            bound_receipt(clients, track, &initial_session, confirmation)
                .await?
                .ok_or("step=receipt;observed=missing-confirmation-receipt")?,
        );
    }
    if committed_receipts.windows(2).any(|pair| pair[0] != pair[1]) {
        return Err("step=receipt;observed=tracks-committed-by-different-commands".into());
    }
    // The prompt must never commit a quest transition, even under another key.
    let wrong_command = bound_receipt(clients, TRACKS[0], &initial_session, prompt_command).await?;
    if wrong_command.is_some() {
        return Err("step=receipt;prompt-committed-receipt".into());
    }
    let tracks_after = track_snapshot(&mut database, &participants).await?;
    require_start_tracks(&tracks_before, &tracks_after, &clients.characters[1])?;
    // Probe the active conversation before logout can reset a stale topic.
    talk(
        &mut client,
        &mut initial_inputs,
        actor,
        "hat",
        RETURN_PROMPT,
    )
    .await?;
    talk(
        &mut client,
        &mut initial_inputs,
        actor,
        "yes",
        HELMET_REFUSAL,
    )
    .await?;
    // This separate speech probe must not enter the hand-in callback again.
    expect_inactive_yes(&mut client, &mut initial_inputs, actor).await?;
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    require_tracks(&mut database, &participants, &tracks_after).await?;
    let initial_logout = client.session_mut().frame_marker();
    logout(&mut client, clients.url).await?;
    drop(client);
    let initial_wire = initial_capture.finish()?;
    require_tracks(&mut database, &participants, &tracks_after).await?;
    if committed_custody(&mut database, &clients.characters[1]).await? != custody_before {
        return Err("G34 committed custody changed before relog".into());
    }

    let fresh_capture = oteryn_dev_client::WireCaptureHandle::default();
    let mut fresh = connect_character_captured(clients, 0xe5, 1, Some(&fresh_capture)).await?;
    let (fresh_capacity, fresh_custody) =
        committed_baseline(&mut database, &clients.characters[1], &fresh).await?;
    if fresh_custody != custody_before {
        return Err("G34 committed custody changed on relog".into());
    }
    let mut fresh_inputs = Vec::new();
    let fresh_session = *fresh.join_snapshot().game_session_id.as_bytes();
    if fresh_session == initial_session
        || tile(fresh.world_spatial().actor_position)? != planned_from
    {
        return Err("step=fresh;expected=new-session-at-saved-approach".into());
    }
    if bound_receipt(
        clients,
        TRACKS[0],
        fresh.join_snapshot().game_session_id.as_bytes(),
        confirmation,
    )
    .await?
    .is_some()
    {
        return Err("step=receipt;wrong-session-negative-check-failed".into());
    }
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    if hanna(&fresh)? != actor {
        return Err("G34 Hanna incarnation changed on relog".into());
    }
    let expected_greeting = greeting(&fresh)?;
    talk(
        &mut fresh,
        &mut fresh_inputs,
        actor,
        "hi",
        &expected_greeting,
    )
    .await?;
    require_planned_position(planned_from, tile(fresh.world_spatial().actor_position)?)?;
    talk(&mut fresh, &mut fresh_inputs, actor, "hat", RETURN_PROMPT).await?;
    talk(&mut fresh, &mut fresh_inputs, actor, "yes", HELMET_REFUSAL).await?;
    expect_inactive_yes(&mut fresh, &mut fresh_inputs, actor).await?;
    require_planned_position(planned_from, tile(fresh.world_spatial().actor_position)?)?;
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    for (track, committed) in TRACKS.into_iter().zip(committed_receipts) {
        let value = track_value(clients, track).await?;
        let receipt = bound_receipt(clients, track, &initial_session, confirmation).await?;
        if value != Some(1) || receipt.as_ref() != Some(&committed) {
            return Err(format!(
                "step=fresh;track={track};observed={value:?};expected=1;same-commit={}",
                receipt.as_ref() == Some(&committed)
            )
            .into());
        }
    }
    if fresh
        .inventory()
        .is_none_or(|inventory| !same_inventory_contents(&inventory_before, inventory))
    {
        return Err("step=inventory;observed=changed-after-relog".into());
    }
    require_receipt_count(clients, 1).await?;
    let fresh_logout = fresh.session_mut().frame_marker();
    logout(&mut fresh, clients.url).await?;
    drop(fresh);
    let fresh_wire = fresh_capture.finish()?;
    require_receipt_count(clients, 1).await?;
    require_unchanged_unlocks(clients, &unlocks_before).await?;
    require_tracks(&mut database, &participants, &tracks_after).await?;
    if committed_custody(&mut database, &clients.characters[1]).await? != custody_before {
        return Err("G34 committed custody changed through fresh logout".into());
    }
    initial_capacity
        .verify_transcript(&initial_wire.server)
        .await?;
    fresh_capacity.verify_transcript(&fresh_wire.server).await?;
    let record = ReplayRecord {
        character: clients.characters[1],
        sessions: [
            ReplaySession::from_wire(
                initial_session,
                initial_wire,
                initial_inputs,
                initial_logout,
            ),
            ReplaySession::from_wire(fresh_session, fresh_wire, fresh_inputs, fresh_logout),
        ],
    };
    tokio::task::spawn_blocking(move || {
        run_named_replay(&captures, record).map_err(|e| e.to_string())
    })
    .await??;
    prove_sixteen_track_writer(clients.url).await?;
    Ok(format!(
        "npc={NPC};transition={TRANSITION};durable-tracks={};writer-tracks=16",
        TRACKS.len()
    ))
}

async fn prove_sixteen_track_writer(url: &str) -> TestResult {
    let admin = url
        .strip_suffix("/oteryn_node_boot")
        .ok_or("G34 requires the node boot PostgreSQL admin for the isolated writer proof")?;
    let fixture = crate::bestiary_postgres_harness::Harness::create(
        format!("{admin}/postgres"),
        "engnpc_g34",
        true,
    )
    .await?;
    evidence(
        "FIXTURE row=G34.full source=isolated-quest-writer account=40 character=41 level=50 xp=1000",
    );
    let result = engnpc_atomic_tracks::exercise(&fixture).await;
    fixture.cleanup().await?;
    result?;
    evidence("G34_TRACK_WRITER status=PASS command_id=9001 tracks=16 before=0 after=1");
    Ok(())
}

type Custody = Vec<(String, String, i64, String, String, bool)>;

async fn committed_custody(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Custody> {
    const MAX_CUSTODY: usize = 64;
    let custody: Custody = sqlx::query_as(
        "WITH RECURSIVE locations(id, path, carried, starter_pouch) AS (
           SELECT item_instance_id, 'backpack'::text, true, false
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, 'equipment/' || slot, true, false
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT p.item_instance_id, 'inbox/' || p.ordinal, false,
                  i.definition_production_key='oteryn:item.tibia.i23721'
             FROM game_item_character_inbox_locations p JOIN game_item_instances i USING (item_instance_id)
             WHERE p.character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT e.item_instance_id, l.path || '/' || e.placement_ordinal,
                  l.carried OR l.starter_pouch, false
             FROM locations l
             JOIN (SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                     FROM game_item_container_entries
                   UNION ALL
                   SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                     FROM game_item_nested_entries) e
               ON e.parent_item_instance_id=l.id
         )
         SELECT i.item_instance_id::text, i.definition_production_key, i.quantity,
                l.path, i.state_revision::text, l.carried
         FROM locations l JOIN game_item_instances i ON i.item_instance_id=l.id
         WHERE i.lifecycle=1 ORDER BY i.item_instance_id LIMIT $2",
    )
    .bind(character.as_slice())
    .bind(i64::try_from(MAX_CUSTODY + 1)?)
    .fetch_all(db)
    .await?;
    if custody.len() > MAX_CUSTODY {
        return Err("G34 custody exceeded the complete snapshot bound".into());
    }
    Ok(custody)
}

async fn committed_baseline(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
    client: &oteryn_dev_client::DevClientSession,
) -> TestResult<(harness_support::CapacityAssertions, Custody)> {
    let (vocation, level): (String, i64) = sqlx::query_as(
        "SELECT b.vocation, p.level FROM game_character_build_state b
         JOIN game_character_progression_state p USING (character_id)
         WHERE b.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *db)
    .await?;
    if vocation != "sorcerer" || level != 1 {
        return Err(format!(
            "G34 committed admission build {vocation} level={level}, expected level-one sorcerer"
        )
        .into());
    }
    let custody = committed_custody(db, character).await?;
    // Newhaven sorcerer kit: Crystal 201189f8 data-global/lib/others/newhaven.lua,
    // plus the starter backpack, rope and shovel. Weights in centi-oz from the
    // Tibia Fandom item infoboxes, including Gold_Coin (15.12, 0.01 oz).
    const KIT: [(u32, i64, u64); 15] = [
        (266, 2, 270),
        (268, 10, 270),
        (2854, 1, 1800),
        (3003, 1, 1800),
        (3031, 50, 1),
        (3355, 1, 2200),
        (3457, 1, 3500),
        (3552, 1, 900),
        (3559, 1, 1800),
        (3561, 1, 2400),
        (3578, 1, 520),
        (21348, 1, 1500),
        (21351, 1, 210),
        (21400, 1, 1400),
        (34017, 1, 500),
    ];
    let mut actual = custody
        .iter()
        .filter(|(_, _, _, _, _, carried)| *carried)
        .map(|(_, key, count, _, _, _)| (key.clone(), *count))
        .collect::<Vec<_>>();
    let mut expected = KIT
        .iter()
        .map(|(id, count, _)| (format!("oteryn:item.tibia.i{id}"), *count))
        .collect::<Vec<_>>();
    actual.sort_unstable();
    expected.sort_unstable();
    if actual != expected {
        return Err(format!("G34 unexpected committed admission kit: {actual:?}").into());
    }
    let carried = KIT
        .iter()
        .map(|(_, count, unit)| count.unsigned_abs() * unit)
        .sum();
    // Global Newhaven baseline as recorded in ITEM-LOOP-1 (D1199), and
    // https://tibia.fandom.com/wiki/Formulae (10 oz for each sorcerer level).
    let capacity = 59_000 + 1_000 * u64::try_from(level)?;
    let first_sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("G34 capacity sequence overflow")?;
    evidence(&format!(
        "G34_CAPACITY_BASELINE session={:?} level={level} coins=50 capacity={capacity} carried={carried} first_sequence={first_sequence}",
        client.join_snapshot().game_session_id
    ));
    Ok((
        harness_support::capacity_baseline(
            client.selected_capabilities(),
            capacity,
            carried,
            first_sequence,
        )?,
        custody,
    ))
}

type TrackRow = (Vec<u8>, String, String, i64, String, String);

async fn track_snapshot(
    db: &mut sqlx::PgConnection,
    participants: &[[u8; 16]],
) -> TestResult<Vec<TrackRow>> {
    let ids: Vec<_> = participants.iter().map(|id| uuid_text(id)).collect();
    Ok(sqlx::query_as(
        "SELECT uuid_send(character_id), track_key, quest_key, value,
                committed_character_revision::text, xmin::text
         FROM game_character_quest_tracks
         WHERE character_id::text = ANY($1)
         ORDER BY character_id, track_key",
    )
    .bind(ids)
    .fetch_all(db)
    .await?)
}

async fn require_tracks(
    db: &mut sqlx::PgConnection,
    participants: &[[u8; 16]],
    expected: &[TrackRow],
) -> TestResult {
    let observed = track_snapshot(db, participants).await?;
    if observed != expected {
        return Err(format!(
            "G34 unexpected participant track writes: {observed:?}; expected {expected:?}"
        )
        .into());
    }
    Ok(())
}

fn require_start_tracks(before: &[TrackRow], after: &[TrackRow], subject: &[u8; 16]) -> TestResult {
    let is_start = |row: &TrackRow| row.0.as_slice() == subject && TRACKS.contains(&row.1.as_str());
    let collateral = after.iter().filter(|row| !is_start(row));
    let start: Vec<_> = after.iter().filter(|row| is_start(row)).collect();
    if before.iter().any(is_start)
        || !collateral.eq(before)
        || start.len() != TRACKS.len()
        || start.iter().any(|row| row.2 != QUEST || row.3 != 1)
    {
        return Err(
            format!("G34 unexpected full track transition: {before:?} -> {after:?}").into(),
        );
    }
    Ok(())
}

fn check_collateral(event: &SessionEvent) -> TestResult {
    if matches!(
        event,
        SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::NpcTradeWindow(_)
            | SessionEvent::ItemEffects(_)
            | SessionEvent::AchievementEarned(_)
    ) {
        return Err(format!("G34 unexpected collateral frame: {event:?}").into());
    }
    Ok(())
}

type Marker = (u64, u64);

#[derive(serde::Serialize, serde::Deserialize)]
struct ReplayRecord {
    character: [u8; 16],
    sessions: [ReplaySession; 2],
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ReplaySession {
    session_id: [u8; 16],
    server: Vec<u8>,
    commands: Vec<u8>,
    inputs: Vec<ReplayInput>,
    logout: Marker,
}

impl ReplaySession {
    fn from_wire(
        session_id: [u8; 16],
        wire: oteryn_dev_client::WireCapture,
        inputs: Vec<ReplayInput>,
        logout: Marker,
    ) -> Self {
        Self {
            session_id,
            server: wire.server,
            commands: wire.client_commands,
            inputs,
            logout,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
enum ReplayInput {
    Step {
        marker: Marker,
        direction: u8,
    },
    Talk {
        marker: Marker,
        observed: Marker,
        actor: ([u8; 16], u64),
        text: String,
        expected: Option<String>,
    },
}

fn talk_input(
    marker: Marker,
    client: &mut DevClientSession,
    actor: oteryn_dev_client::EntityRef,
    text: &str,
    expected: Option<&str>,
) -> ReplayInput {
    ReplayInput::Talk {
        marker,
        observed: client.session_mut().frame_marker(),
        actor: (actor.identity, actor.generation),
        text: text.into(),
        expected: expected.map(str::to_owned),
    }
}

async fn replay_dialogue(record: ReplayRecord) -> TestResult {
    for captured in record.sessions {
        let admission = oteryn_dev_client::native_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&record.character)?,
            admission_material: b"g34-offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(20),
        };
        harness_support::replay_production_path(
            &captured.server,
            &captured.commands,
            admission,
            async |session| {
                if session.join_snapshot().game_session_id.as_bytes() != &captured.session_id {
                    return Err("G34 replay session differs from its live capture".into());
                }
                let mut panel = npc_dialogue::DialoguePanel {
                    selected: true,
                    ..Default::default()
                };
                for input in captured.inputs {
                    match input {
                        ReplayInput::Step { marker, direction } => {
                            session.service_through_marker(marker).await?;
                            let direction =
                                oteryn_protocol_oteryn::world_spatial::decode_step_intent_profile(
                                    &[8, direction],
                                    true,
                                )
                                .map_err(|error| {
                                    format!("G34 invalid replay direction: {error:?}")
                                })?;
                            let outcome = session.step(direction).await?;
                            if outcome.status != CommandStatus::Accepted
                                || outcome.disposition != StepDisposition::Moved
                            {
                                return Err(format!("G34 replay route refused: {outcome:?}").into());
                            }
                        }
                        ReplayInput::Talk {
                            marker,
                            observed,
                            actor,
                            text,
                            expected,
                        } => {
                            session.service_through_marker(marker).await?;
                            expect_no_conversation(session.take_events())?;
                            let actor = oteryn_dev_client::EntityRef {
                                identity: actor.0,
                                generation: actor.1,
                            };
                            let entity = session
                                .world_entities()
                                .and_then(|view| view.get(&actor))
                                .ok_or("G34 replay Hanna missing from live entity table")?;
                            if entity.kind != oteryn_dev_client::EntityKind::Npc
                                || !entity
                                    .display_name
                                    .is_some_and(|name| name.as_str() == Ok("Hanna"))
                            {
                                return Err("G34 replay actor is not Hanna".into());
                            }
                            let intent = npc_dialogue::request(&mut panel, actor, &text)
                                .ok_or("G34 native dialogue rejected the input")?;
                            let disposition = native_talk(session, &intent).await?;
                            if disposition != talk_disposition(expected.as_deref()) {
                                return Err(format!(
                                    "G34 replay dialogue refused: {disposition:?}"
                                )
                                .into());
                            }
                            panel.result(disposition);
                            let result_sequence = session.last_server_sequence();
                            session.service_through_marker(observed).await?;
                            let batch =
                                conversation_after_result(session.take_events(), result_sequence)?;
                            match (expected, batch.as_slice()) {
                                (Some(line), [reply])
                                    if conversation_batch_matches(&batch, actor, &line) =>
                                {
                                    panel.apply(reply.clone());
                                    if npc_dialogue::panel_text(&panel) != line
                                        || panel.target != Some(actor)
                                    {
                                        return Err(
                                            "G34 rendered dialogue differs from Global transcript"
                                                .into(),
                                        );
                                    }
                                }
                                (None, []) => {}
                                _ => {
                                    return Err(format!(
                                        "G34 replay unexpected dialogue: {batch:?}"
                                    )
                                    .into());
                                }
                            }
                        }
                    }
                }
                harness_support::replay_asserted_logout(session, captured.logout).await?;
                expect_no_conversation(session.take_events())
            },
        )
        .await?;
    }
    Ok(())
}

fn run_named_replay(dir: &std::path::Path, record: ReplayRecord) -> TestResult {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let test = module_path!()
        .split_once("::")
        .ok_or("G34 replay module path missing")?
        .1
        .to_owned()
        + "::g34_client_replays_original_wire";
    let bytes = serde_json::to_vec(&record)?;
    // Admission frames can carry recovery material. Retain only the digest and replay log.
    let capture = dir.join("capture.sha256");
    let digest = replay_digest(&bytes);
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&capture)?
        .write_all(digest.as_bytes())?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--exact", &test, "--ignored", "--nocapture"])
        .env("G34_LIVE_CAPTURE_DIGEST", &digest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let write_result = child
        .stdin
        .take()
        .ok_or("G34 replay stdin absent")?
        .write_all(&bytes);
    let result = child.wait_with_output()?;
    let mut log = result.stdout;
    log.extend(result.stderr);
    std::fs::write(dir.join("replay.log"), &log)?;
    write_result?;
    let output = std::str::from_utf8(&log)?;
    if !result.status.success()
        || output
            .lines()
            .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored"))
            .count()
            != 1
        || !output
            .lines()
            .any(|line| line == "G34_CLIENT_REPLAY original-wire dialogue-panel=verified")
    {
        return Err(format!(
            "G34 named replay failed; see {}",
            dir.join("replay.log").display()
        )
        .into());
    }
    evidence(&format!(
        "G34_CLIENT_REPLAY test={test} status=PASS capture={} replay={}",
        capture.display(),
        dir.join("replay.log").display()
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "requires original frames piped by the live G34 row"]
async fn g34_client_replays_original_wire() -> TestResult {
    use std::io::Read;

    let mut bytes = Vec::new();
    const MAX_DOCUMENT_BYTES: u64 = 4 * 2 * 32 * 1024 * 1024 + 64 * 1024;
    std::io::stdin()
        .take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err("G34 live replay input missing or oversized".into());
    }
    let digest = std::env::var("G34_LIVE_CAPTURE_DIGEST")?;
    if digest != replay_digest(&bytes) {
        return Err("G34 replay capture digest mismatch".into());
    }
    replay_dialogue(serde_json::from_slice(&bytes)?).await?;
    println!("\nG34_CLIENT_REPLAY original-wire dialogue-panel=verified");
    Ok(())
}

fn replay_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    digest.push('\n');
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogue_rejects_empty_extra_wrong_quantities_and_unrestored_progress() {
        for (lines, expected) in [
            (vec![], "greeting"),
            (vec!["wrong greeting"], "greeting"),
            (vec![PROMPT, "extra"], PROMPT),
            (
                vec![
                    "Bring me a legion helmet, 1100 chicken feathers, and 150 honeycombs so I can make your hat.",
                ],
                CONFIRMATION,
            ),
            (vec![CONFIRMATION, "extra"], CONFIRMATION),
            (vec![PROMPT], RETURN_PROMPT),
        ] {
            assert!(!dialogue_matches(
                &lines.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                expected
            ));
        }
        assert!(dialogue_matches(&[RETURN_PROMPT.into()], RETURN_PROMPT));
    }
    #[test]
    fn detects_both_sex_specific_hat_grants() {
        for suffix in ["2", "female/2", "male/2", "3", "female/3", "male/3"] {
            assert!(is_citizen_hat_grant(&format!(
                "oteryn:outfit.citizen/quest-grant/{suffix}"
            )));
        }
        for suffix in ["1", "female/1", "male/1"] {
            assert!(!is_citizen_hat_grant(&format!(
                "oteryn:outfit.citizen/quest-grant/{suffix}"
            )));
        }
    }

    #[test]
    fn rejects_new_backpack_grants_even_when_the_hat_remains_locked() {
        let baseline = vec![("oteryn:outfit.citizen/quest-grant/0".into(), "base".into())];
        assert!(check_account_unlocks(&baseline, &baseline).is_ok());
        for suffix in ["1", "female/1", "male/1"] {
            let mut observed = baseline.clone();
            observed.push((
                format!("oteryn:outfit.citizen/quest-grant/{suffix}"),
                "new".into(),
            ));
            assert!(check_account_unlocks(&baseline, &observed).is_err());
        }
    }

    #[test]
    fn prompt_without_topic_two_hand_in_response_is_not_enough() {
        let actor = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let prompt = wire::NpcConversation {
            open: Some((actor, wire::NpcConversationState::Open)),
            lines: vec![RETURN_PROMPT.into()],
        };
        assert!(!conversation_batch_matches(&[], actor, HELMET_REFUSAL));
        assert!(!conversation_batch_matches(
            &[prompt.clone()],
            actor,
            HELMET_REFUSAL
        ));
        assert!(conversation_batch_matches(
            &[wire::NpcConversation {
                lines: vec![HELMET_REFUSAL.into()],
                ..prompt
            }],
            actor,
            HELMET_REFUSAL,
        ));
    }

    #[test]
    fn rejects_committed_hand_in_effect_at_quest_start() {
        use oteryn_protocol_oteryn::presentation::{
            PresentationEvent, PresentationEventKind, PresentationSource,
        };
        let event = SessionEvent::ItemEffects(oteryn_dev_client::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: vec![PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::MagicEffect {
                    position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: i32::from(HANNA_PLACEMENT.x),
                        y: i32::from(HANNA_PLACEMENT.y),
                        floor: i16::from(HANNA_PLACEMENT.floor),
                    },
                    effect_id: 13, // CONST_ME_MAGIC_BLUE
                    source: PresentationSource::Own,
                },
            }],
        });
        assert!(conversation_after_result(vec![event.clone()], 1).is_err());
        assert!(expect_no_conversation(vec![event]).is_err());
    }

    #[test]
    fn receipt_rejects_extra_tracks_and_premature_completion() {
        let mut keys = TRACKS.map(str::to_owned).to_vec();
        assert!(receipt_effect_matches(&keys, &[0, 0], &[1, 1], false));
        assert!(!receipt_effect_matches(&keys, &[0, 0], &[1, 1], true));
        keys.push("unexpected-track".into());
        assert!(!receipt_effect_matches(
            &keys,
            &[0, 0, 0],
            &[1, 1, 1],
            false
        ));
    }

    #[test]
    fn conversation_batch_rejects_conflicting_followup() {
        let actor = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let correct = wire::NpcConversation {
            open: Some((actor, wire::NpcConversationState::Open)),
            lines: vec![RETURN_PROMPT.into()],
        };
        assert!(conversation_batch_matches(
            std::slice::from_ref(&correct),
            actor,
            RETURN_PROMPT
        ));
        let conflict = wire::NpcConversation {
            lines: vec![PROMPT.into()],
            ..correct.clone()
        };
        assert!(!conversation_batch_matches(
            &[correct, conflict],
            actor,
            RETURN_PROMPT
        ));
    }
    #[test]
    fn receipt_count_rejects_other_transition_and_stale_prompt() {
        let expected = (
            "identity".into(),
            TRANSITION.into(),
            TRACKS.map(str::to_owned).to_vec(),
            vec![0, 0],
            vec![1, 1],
            false,
            true,
        );
        assert!(matches!(
            validate_receipt(TRACKS[0], std::slice::from_ref(&expected)),
            Ok(Some(_))
        ));
        let mut extra = expected.clone();
        extra.1 = "other-transition".into();
        assert!(validate_receipt(TRACKS[0], &[expected.clone(), extra]).is_err());
        let mut stale = expected;
        stale.6 = false;
        assert!(validate_receipt(TRACKS[0], &[stale]).is_err());
        assert!(matches!(validate_receipt(TRACKS[0], &[]), Ok(None)));
    }
    #[test]
    fn late_conversation_is_rejected_at_command_boundaries() {
        let late = || {
            SessionEvent::NpcConversation(oteryn_dev_client::AppliedDelta {
                server_sequence: 12,
                base_revision: 1,
                new_revision: 2,
                value: wire::NpcConversation {
                    open: None,
                    lines: vec![PROMPT.into()],
                },
            })
        };
        assert!(expect_no_conversation(vec![]).is_ok());
        assert!(expect_no_conversation(vec![late()]).is_err());
        assert!(conversation_after_result(vec![late()], 13).is_err());
        assert!(
            matches!(conversation_after_result(vec![late()], 11), Ok(replies) if replies.len() == 1)
        );
    }
    #[test]
    fn rejects_unsolicited_displacement_before_the_next_step() {
        let planned = TilePos {
            x: 100,
            y: 100,
            floor: 7,
        };
        assert!(require_planned_position(planned, planned).is_ok());
        assert!(require_planned_position(planned, TilePos { x: 101, ..planned }).is_err());
    }

    #[test]
    fn inventory_conservation_rejects_a_removed_item() -> TestResult {
        use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry, ItemHandle};
        let one = std::num::NonZeroU32::new(1).ok_or("nonzero fixture value")?;
        let before = CharacterInventory {
            entries: vec![ItemEntry {
                appearance_id: 0,
                handle: ItemHandle::new(1).ok_or("invalid fixture item handle")?,
                item_definition_ref: one,
                count: one,
                sub_type: 0,
            }],
            ..Default::default()
        };
        assert!(same_inventory_contents(&before, &before));
        assert!(!same_inventory_contents(
            &before,
            &CharacterInventory::default()
        ));
        Ok(())
    }
}
