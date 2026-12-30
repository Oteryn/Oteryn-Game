//! G34: ENGNPC NPC/quest receipts (#3050). A quest NPC offer commits its track write and the
//! quest receipt atomically (`crates/gameplay/dispatch/src/gameplay_transport/npc_command/
//! reward_callbacks.rs`).
//! Start Hanna's citizen-hat mission through the authored prompt and confirmation.
//! Require the NPC conversation reply, then verify each track and its bound receipt
//! before logout and after fresh admission.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use sqlx::Connection;

const NPC: &str = "oteryn:npc.hanna";
const TRANSITION: &str = "oteryn:quest-reward/qb-citizen-hat-start";

struct Offer {
    keyword: String,
    reply: Vec<String>,
    tracks: Vec<(String, i64)>,
    return_reply: Vec<String>,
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

fn load_offer() -> TestResult<Offer> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/quests");
    let file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("shared-reward-callbacks.json"))?)?;
    let callback = file["callbacks"]
        .as_array()
        .and_then(|callbacks| {
            callbacks
                .iter()
                .find(|entry| entry["key"] == TRANSITION && entry["npc"] == NPC)
        })
        .ok_or("step=select;needed=authored-citizen-hat-start-callback")?;
    let keyword = callback["keywords"][0]
        .as_str()
        .ok_or("callback has no keyword")?;
    let reply = serde_json::from_value::<Vec<String>>(callback["reply"].clone())?;
    if reply.first().is_none_or(String::is_empty) {
        return Err("callback has no reply".into());
    }
    let tracks = callback["storage"]
        .as_array()
        .ok_or("callback has no storage")?
        .iter()
        .map(|entry| {
            let key = entry["track"]
                .as_str()
                .ok_or("callback track key missing")?;
            let set = entry["set"].as_i64().ok_or("callback track set missing")?;
            Ok((key.to_owned(), set))
        })
        .collect::<TestResult<Vec<_>>>()?;
    if tracks.is_empty() {
        return Err("callback does not write a track".into());
    }
    let offers: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("shared-reward-offers.json"))?)?;
    let returning = offers["offers"]
        .as_array()
        .and_then(|entries| {
            entries.iter().find(|entry| {
                entry["npc"] == NPC && entry["topic"] == 0 && entry["next_topic"] == 2
            })
        })
        .ok_or("Hanna's return offer is absent")?;
    let return_reply = serde_json::from_value::<Vec<String>>(returning["reply"].clone())?;
    if return_reply.first().is_none_or(String::is_empty) {
        return Err("Hanna's return offer has no reply".into());
    }
    Ok(Offer {
        keyword: keyword.into(),
        reply,
        tracks,
        return_reply,
    })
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

/// Receipts of the character that wrote `track` from another value to `set` at the same
/// character revision the track row records as its last write (read-only SQL).
async fn bound_receipts(clients: &SeamClients<'_>, track: &str, set: i64) -> TestResult<i64> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts r \
         JOIN game_character_quest_tracks t ON t.character_id = r.character_id AND t.track_key = $2 \
         WHERE r.character_id = encode($1, 'hex')::uuid \
           AND r.committed_character_revision = t.committed_character_revision \
           AND t.quest_key = r.quest_key AND t.value = $3 \
           AND r.values_after[array_position(r.track_keys, $2)] = $3 \
           AND r.values_before[array_position(r.track_keys, $2)] IS DISTINCT FROM $3",
    )
    .bind(clients.characters[1].as_slice())
    .bind(track)
    .bind(set)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(count)
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout;observed=refused".into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as wire;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let offer = load_offer()?;
    let npc = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == NPC)
        .ok_or("step=select;needed=hanna-placement")?;
    let mut client = connect_world(clients, 0xe4).await?;
    let here = tile(client.world_spatial().actor_position)?;
    // Closed doors stand on the way into the shop. A tile outside its wall is in talk range too,
    // but Hanna wanders out of it.
    let near = |at: TilePos| {
        npc.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) == 1)
    };
    let path = town_actions::town_action_route(world, here, near, true)
        .ok_or("step=select;needed=walkable-hanna-approach")?;
    let mut before = Vec::new();
    for (track, set) in &offer.tracks {
        let value = track_value(clients, track).await?;
        if value == Some(*set) {
            let _ = logout(&mut client).await;
            return Err(format!("step=initial;track={track};observed=already:{value:?}").into());
        }
        before.push(value);
    }
    town_actions::walk_town_actions(&mut client, world, &path).await?;
    let actor = npc_lookup::live_npc(&mut client, world, npc).await?;
    for text in ["hi", "addon"] {
        let reply = runtime::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("step=talk;text={text};observed={reply:?}").into());
        }
    }
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: actor,
        text: offer.keyword.clone(),
    })
    .map_err(|error| format!("step=talk;encode={error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    if !matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) || wire::decode_npc_intent_result(&reply.payload).ok()
        != Some(wire::NpcIntentDisposition::Ok)
    {
        return Err(format!("step=talk;keyword={};observed={reply:?}", offer.keyword).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if client.take_events().into_iter().any(|event| {
            matches!(event, SessionEvent::NpcConversation(delta)
                if delta.server_sequence > reply.server_sequence
                    && delta.value.open.map(|(npc, _)| npc) == Some(actor)
                    && delta.value.lines == offer.reply)
        }) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = logout(&mut client).await;
            return Err(format!(
                "step=reply;npc={};keyword={};observed=no-npc-reply-line",
                NPC, offer.keyword
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    for ((track, set), before) in offer.tracks.iter().zip(before) {
        let value = track_value(clients, track).await?;
        let bound = bound_receipts(clients, track, *set).await?;
        if value != Some(*set) || bound == 0 {
            let _ = logout(&mut client).await;
            return Err(format!(
                "step=receipt;track={track};observed=value:{before:?}->{value:?},bound-receipts:{bound};needed=change-to-set:{set}-with-receipt-of-that-revision"
            ).into());
        }
    }
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xe5).await?;
    for (track, set) in &offer.tracks {
        let value = track_value(clients, track).await?;
        let bound = bound_receipts(clients, track, *set).await?;
        if value != Some(*set) || bound == 0 {
            let _ = logout(&mut fresh).await;
            return Err(format!(
                "step=fresh;track={track};observed=value:{value:?},bound-receipts:{bound}"
            )
            .into());
        }
    }
    // A fresh player session must see the started mission through Hanna's return offer.
    let returned: TestResult = async {
        // The saved position is already within talking range unless Hanna wandered off.
        let from = tile(fresh.world_spatial().actor_position)?;
        let path = town_actions::town_action_route(world, from, near, true)
            .ok_or("step=fresh-talk;needed=walkable-hanna-approach")?;
        town_actions::walk_town_actions(&mut fresh, world, &path).await?;
        let actor = npc_lookup::live_npc(&mut fresh, world, npc).await?;
        for (text, expected) in [("hi", None), ("addon", Some(offer.return_reply.as_slice()))] {
            let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            })
            .map_err(|error| format!("fresh talk encode: {error:?}"))?;
            let reply = character_prep::command_unless_busy(
                &mut fresh,
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
            if wire::decode_npc_intent_result(&reply.payload) != Ok(wire::NpcIntentDisposition::Ok)
            {
                return Err(format!("step=fresh-talk;text={text};observed={reply:?}").into());
            }
            let conversation =
                character_prep::await_state(&mut fresh, "Hanna's fresh reply", |_, events| {
                    events.into_iter().find_map(|event| match event {
                        SessionEvent::NpcConversation(delta)
                            if delta.server_sequence > reply.server_sequence =>
                        {
                            Some(delta.value)
                        }
                        _ => None,
                    })
                })
                .await?;
            if conversation.open.map(|(npc, _)| npc) != Some(actor)
                || expected.is_some_and(|lines| lines != conversation.lines.as_slice())
            {
                return Err(
                    format!("step=fresh-talk;text={text};observed={conversation:?}").into(),
                );
            }
        }
        Ok(())
    }
    .await;
    let logged_out = logout(&mut fresh).await;
    returned.and(logged_out)?;
    Ok(format!(
        "npc={NPC};transition={TRANSITION};durable-tracks={}",
        offer.tracks.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_confirmation_writes_tracks() -> TestResult {
        let offer = load_offer()?;
        assert_eq!(offer.keyword, "yes");
        assert!(!offer.reply.is_empty());
        assert_eq!(offer.tracks.len(), 2);
        assert!(offer.tracks.iter().all(|(_, set)| *set == 1));
        assert_eq!(token("a  b"), "a-b");
        Ok(())
    }
}
