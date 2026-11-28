//! G34: ENGNPC NPC/quest receipts (#3050). A quest NPC offer commits its track write and the
//! quest receipt atomically (`crates/gameplay/dispatch/src/gameplay_transport/npc_command/
//! reward_callbacks.rs`).
//! Start Hanna's citizen-hat mission through the authored prompt and confirmation.
//! Require the NPC conversation reply, then verify each track and its bound receipt
//! before logout and after fresh admission.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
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
const CONFIRMATION: &str =
    "Bring me a legion helmet, 100 chicken feathers, and 50 honeycombs so I can make your hat.";
const RETURN_PROMPT: &str = "Oh, you're back already? Did you bring a legion helmet, 100 chicken feathers and 50 honeycombs?";
const HAT_GRANT: &str = "oteryn:outfit.citizen/quest-grant/2";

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

async fn require_hat_ungranted(clients: &SeamClients<'_>) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks u \
         JOIN game_character_roots r ON r.account_id = u.account_id \
         WHERE r.character_id = encode($1, 'hex')::uuid AND u.unlock_key = $2)",
    )
    .bind(clients.characters[1].as_slice())
    .bind(HAT_GRANT)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    if granted {
        return Err("step=appearance;observed=citizen-hat-granted-before-material-hand-in".into());
    }
    Ok(())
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
    before: i64,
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
    .bind(before)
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

async fn logout(client: &mut DevClientSession) -> TestResult {
    expect_no_conversation(client.take_events())?;
    if client.session_mut().logout_and_expect_eof().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout;observed=refused".into());
    }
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
        if let SessionEvent::NpcConversation(delta) = event {
            if delta.server_sequence <= result_sequence {
                return Err(format!(
                    "step=reply;observed=conversation-before-result;sequence={}",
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
    if reply.status != CommandStatus::Accepted
        || wire::decode_npc_intent_result(&reply.payload).ok()
            != Some(wire::NpcIntentDisposition::Ok)
    {
        return Err(format!("step=talk;text={text};observed={reply:?}").into());
    }
    Ok((reply.command_id, reply.server_sequence))
}

async fn talk(
    client: &mut DevClientSession,
    actor: oteryn_dev_client::EntityRef,
    text: &str,
    expected_line: &str,
) -> TestResult<u64> {
    let (command_id, result_sequence) = send_talk(client, actor, text).await?;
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
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_G34_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "G34.full",
        "legion helmet, chicken feathers, honeycombs",
        "Quest start must leave all hand-in materials intact",
    );
    let mut setup = connect_world(clients, 0xe3).await?;
    for (id, counts) in [
        (3374, &[1][..]),
        (5890, &[20, 19, 18, 17, 16, 10][..]),
        (5902, &[20, 19, 11][..]),
    ] {
        for &count in counts {
            character_prep::grant_item(&setup, id, count).await?;
        }
    }
    logout(&mut setup).await?;
    drop(setup);
    let mut client = connect_world(clients, 0xe4).await?;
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
    let mut before = Vec::new();
    for track in TRACKS {
        let value = track_value(clients, track).await?;
        if value.unwrap_or(0) != 0 {
            let _ = logout(&mut client).await;
            return Err(format!("step=initial;track={track};observed=already:{value:?}").into());
        }
        before.push(value);
    }
    require_hat_ungranted(clients).await?;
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
        let outcome = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.as_ref().is_none_or(|delta| {
                delta.server_sequence <= outcome.result_server_sequence
                    || tile(delta.value.actor_position).ok() != Some(expected)
            })
            || actual != expected
            || actual == from
        {
            let occupants: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter(|entity| tile(entity.position).ok() == Some(expected))
                .map(|entity| (entity.entity, entity.kind))
                .collect();
            return Err(format!(
                "step=walk;from={from:?};direction={direction:?};expected={expected:?};actual={actual:?};disposition={:?};gate={:?};occupants={occupants:?}",
                outcome.disposition, outcome.gate_message_id
            )
            .into());
        }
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
    for (id, expected) in [(3374, 1), (5890, 100), (5902, 50)] {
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
    talk(&mut client, actor, "hi", &expected_greeting).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-by-greeting".into());
    }
    // An unrecognized yes is acknowledged as speech but must have no conversation effect.
    send_talk(&mut client, actor, "yes").await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    expect_no_conversation(client.take_events())?;
    require_receipt_count(clients, 0).await?;
    require_hat_ungranted(clients).await?;
    let prompt_command = talk(&mut client, actor, "addon", PROMPT).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    for (track, prior) in TRACKS.into_iter().zip(&before) {
        if track_value(clients, track).await? != *prior {
            return Err(
                format!("step=pre-confirmation;track={track};observed=premature-write").into(),
            );
        }
    }
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-before-confirmation".into());
    }
    require_receipt_count(clients, 0).await?;
    let confirmation = talk(&mut client, actor, "yes", CONFIRMATION).await?;
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    require_hat_ungranted(clients).await?;
    if client.inventory() != Some(&inventory_before) {
        return Err("step=inventory;observed=changed-by-confirmation".into());
    }
    require_receipt_count(clients, 1).await?;
    let mut committed_receipts = Vec::new();
    for (track, prior) in TRACKS.into_iter().zip(&before) {
        let value = track_value(clients, track).await?;
        if value != Some(1) {
            return Err(format!("step=receipt;track={track};observed={value:?};expected=1").into());
        }
        committed_receipts.push(
            bound_receipt(
                clients,
                track,
                prior.unwrap_or(0),
                &initial_session,
                confirmation,
            )
            .await?
            .ok_or("step=receipt;observed=missing-confirmation-receipt")?,
        );
    }
    if committed_receipts.windows(2).any(|pair| pair[0] != pair[1]) {
        return Err("step=receipt;observed=tracks-committed-by-different-commands".into());
    }
    // The prompt must never commit a quest transition, even under another key.
    let wrong_command = bound_receipt(
        clients,
        TRACKS[0],
        before[0].unwrap_or(0),
        &initial_session,
        prompt_command,
    )
    .await?;
    if wrong_command.is_some() {
        return Err("step=receipt;prompt-committed-receipt".into());
    }
    require_planned_position(planned_from, tile(client.world_spatial().actor_position)?)?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xe5).await?;
    if fresh.join_snapshot().game_session_id.as_bytes() == &initial_session
        || tile(fresh.world_spatial().actor_position)? != planned_from
    {
        return Err("step=fresh;expected=new-session-at-saved-approach".into());
    }
    if bound_receipt(
        clients,
        TRACKS[0],
        before[0].unwrap_or(0),
        fresh.join_snapshot().game_session_id.as_bytes(),
        confirmation,
    )
    .await?
    .is_some()
    {
        return Err("step=receipt;wrong-session-negative-check-failed".into());
    }
    require_hat_ungranted(clients).await?;
    let actor = hanna(&fresh)?;
    let expected_greeting = greeting(&fresh)?;
    talk(&mut fresh, actor, "hi", &expected_greeting).await?;
    require_planned_position(planned_from, tile(fresh.world_spatial().actor_position)?)?;
    talk(&mut fresh, actor, "hat", RETURN_PROMPT).await?;
    require_planned_position(planned_from, tile(fresh.world_spatial().actor_position)?)?;
    require_hat_ungranted(clients).await?;
    for ((track, prior), committed) in TRACKS.into_iter().zip(before).zip(committed_receipts) {
        let value = track_value(clients, track).await?;
        let receipt = bound_receipt(
            clients,
            track,
            prior.unwrap_or(0),
            &initial_session,
            confirmation,
        )
        .await?;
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
    logout(&mut fresh).await?;
    require_receipt_count(clients, 1).await?;
    Ok(format!(
        "npc={NPC};transition={TRANSITION};durable-tracks={}",
        TRACKS.len()
    ))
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
