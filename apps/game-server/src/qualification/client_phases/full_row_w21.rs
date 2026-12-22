//! W21: reach a published boss room, select a difficulty, and verify the won attempt after relog.
use super::*;
use oteryn_dev_client::client_runtime::{boss_difficulty::Reply, raw_feature};
use oteryn_dev_client::client_ui::boss_difficulty::{
    BossDifficultyPanel, Intent, apply_result, request,
};
use oteryn_dev_client::{DevClientSession, EntityKind};
use oteryn_protocol_oteryn::activity_scope::ActivityScope;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::boss_difficulty as difficulty;
use oteryn_protocol_oteryn::boss_encounter as encounter;
use sqlx::types::Json;

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) -> TestResult {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W21_ACCOUNT",
        async |clients, fixture| report(clients, fixture).await,
    )
    .await
}

async fn report(clients: &SeamClients<'_>, fixture: &mut character_prep::PositionFixture) {
    character_prep::declare_seeded(
        "W21.full",
        "level-1000-knight,royal-axe,boss-lever-placement",
        "Enter and win a level-gated difficulty room within the row budget",
    );
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients, fixture)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "difficulty-start-native-victory-fresh-progress".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=W21.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(300)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

/// Send one panel intent through the native client path and return the decoded server reply.
async fn act(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    intent: Intent,
    step: &str,
) -> TestResult<Reply> {
    let command = request(panel, intent)
        .ok_or_else(|| format!("step={step} observed=client-panel-built-no-command"))?;
    let result = raw_feature::send(client.session_mut(), &command).await?;
    if !apply_result(panel, &result) {
        return Err(format!(
            "step={step} observed=status:{:?},payload-bytes:{}",
            result.status,
            result.payload.len()
        )
        .into());
    }
    panel
        .reply
        .clone()
        .ok_or_else(|| format!("step={step} observed=no-reply").into())
}

#[derive(serde::Deserialize)]
struct LeverCell {
    x: i32,
    y: i32,
    floor: i16,
}

struct Room {
    boss: String,
    creature: String,
    maximum: u16,
    start: TilePos,
    levers: Vec<TilePos>,
}

async fn published_room(
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
    world: &BundleWorld,
) -> TestResult<Room> {
    let rows = sqlx::query_as::<_, (String, String, i16, Json<Vec<LeverCell>>)>(
        "SELECT boss_key, boss_creature_key, minimum_players, lever_positions \
         FROM game_boss_room_publications \
         WHERE world_id = encode($1, 'hex')::uuid AND content_revision = $2 AND enabled \
         ORDER BY boss_key, origin_frame_digest, origin_map_digest, server_artifact_digest LIMIT 256",
    )
    .bind(clients.world.as_slice())
    .bind(SERVED_CONTENT_REVISION)
    .fetch_all(database)
    .await?;
    let mut has_profile = false;
    for (boss, creature, minimum_players, Json(positions)) in rows {
        let Some(maximum) =
            difficulty::boss_maximum(&boss).or_else(|| difficulty::boss_maximum(&creature))
        else {
            continue;
        };
        has_profile = true;
        if minimum_players != 1 {
            continue;
        }
        let levers = positions
            .into_iter()
            .map(|cell| {
                tile(ActorPosition {
                    x: cell.x,
                    y: cell.y,
                    floor: cell.floor,
                })
            })
            .collect::<TestResult<Vec<_>>>()?;
        let start = levers.iter().find_map(|&lever| {
            character_prep::placement_start(world, lever, |at| levers.contains(&at))
        });
        if let Some(start) = start {
            return Ok(Room {
                boss,
                creature,
                maximum,
                start,
                levers,
            });
        }
    }
    if has_profile {
        Err("step=lever-route observed=no-approach-to-a-solo-lever-for-published-profile".into())
    } else {
        Err("step=room-publication observed=no-accepted-difficulty-profile-in-world".into())
    }
}

async fn require_context(
    database: &mut sqlx::PgConnection,
    context: [u8; 16],
    chosen: u16,
    closed: bool,
) -> TestResult {
    let row: Option<(i16, bool)> = sqlx::query_as(
        "SELECT selected_difficulty, closed FROM game_boss_difficulty_contexts \
         WHERE context_id = encode($1, 'hex')::uuid",
    )
    .bind(context.as_slice())
    .fetch_optional(database)
    .await?;
    if row != Some((i16::try_from(chosen)?, closed)) {
        return Err(format!(
            "step=context observed={row:?} expected=difficulty-{chosen}-closed-{closed}"
        )
        .into());
    }
    Ok(())
}

async fn fight(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
    room: &Room,
    instance: [u8; 16],
    chosen: u16,
) -> TestResult {
    let boss_name = room
        .creature
        .strip_prefix("oteryn:creature.")
        .ok_or("invalid-boss-creature-key")?
        .replace('_', " ");
    let final_name = format!("{boss_name} (Final)");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    verdict::Harness::global().bounded_wait(deadline, "w21-boss-fight");
    let expected = Some(i16::try_from(chosen)?);
    let mut attacked = None;
    loop {
        let activity: (Option<i16>, bool, i16) = sqlx::query_as(
            "SELECT difficulty, defeat_id IS NOT NULL, state FROM game_boss_room_activities \
             WHERE instance_id = encode($1, 'hex')::uuid AND boss_key = $2",
        )
        .bind(instance.as_slice())
        .bind(&room.boss)
        .fetch_one(&mut *database)
        .await?;
        if activity.0 != expected {
            return Err(format!(
                "step=instance-difficulty observed={:?} expected={chosen}",
                activity.0
            )
            .into());
        }
        if activity.1 && attacked.is_some() {
            return Ok(());
        }
        if activity.2 != 1 || tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=boss-fight observed={activity:?} attacked={}",
                attacked.is_some()
            )
            .into());
        }
        let target = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entity| {
                    entity.kind == EntityKind::Creature
                        && entity.display_name.is_some_and(|label| {
                            label.as_str().is_ok_and(|name| {
                                name.eq_ignore_ascii_case(&boss_name)
                                    || name.eq_ignore_ascii_case(&final_name)
                            })
                        })
                })
                .map(|entity| entity.entity)
        });
        if let Some(target) = target
            && attacked != Some(target)
        {
            let attack = client.session_mut().attack_target(Some(&target)).await?;
            if attack.disposition != AttackIntentDisposition::Ok {
                return Err(format!("step=attack observed={attack:?}").into());
            }
            attacked = Some(target);
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
}

async fn journey(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let room = published_room(clients, &mut database, world).await?;
    let mut knight = client_row_w10::provision_boss_knight(clients, 1).await?;
    fixture
        .relocate(clients, &mut knight, room.start, "difficulty-boss-lever")
        .await?;
    full_e2ef5::player_logout(&mut knight).await?;
    drop(knight);
    wait_character_released(clients, 1).await?;
    let mut client =
        connect_world_with_capability(clients, 0xd1, difficulty::CAPABILITY_BOSS_DIFFICULTY_V1)
            .await?;
    if !client
        .selected_capabilities()
        .contains(&difficulty::CAPABILITY_BOSS_DIFFICULTY_V1)
    {
        return Err("step=admission observed=boss-difficulty-capability-not-selected".into());
    }
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        room.levers.contains(&at)
    })
    .ok_or("step=lever-route observed=no-route-from-fixture-start")?;
    walk(&mut client, world, &path).await?;
    let origin = client.join_snapshot().game_session_id;

    let mut panel = BossDifficultyPanel {
        selected: true,
        pity_selected: client
            .selected_capabilities()
            .contains(&difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1),
        ..Default::default()
    };
    let command = raw_feature::FeatureCommand {
        capability: encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        kind: encounter::COMMAND_TYPE_BOSS_LEVER,
        payload: encounter::encode_boss_key(&room.boss)
            .map_err(|error| format!("step=lever-encode observed={error:?}"))?,
    };
    let lever = raw_feature::send(client.session_mut(), &command).await?;
    if !apply_result(&mut panel, &lever) {
        return Err(format!(
            "step=lever observed={:?}",
            encounter::decode_boss_activity_reply(&lever.payload)
        )
        .into());
    }
    let Some(Reply::Window {
        context,
        boss_key,
        boss_creature_key,
        personal_highest,
        unlocked_max: chosen,
        maximum_difficulty,
        ..
    }) = panel.reply.as_ref()
    else {
        return Err(format!("step=lever-window observed={:?}", panel.reply).into());
    };
    if boss_key != &room.boss
        || boss_creature_key != &room.creature
        || *maximum_difficulty != room.maximum
        || *chosen == 0
        || *chosen != personal_highest.saturating_add(1).min(room.maximum)
        || client.join_snapshot().game_session_id != origin
    {
        return Err(format!("step=lever-window observed={:?}", panel.reply).into());
    }
    let (context, chosen) = (*context, *chosen);
    panel.difficulty = chosen;
    let preview = act(&mut client, &mut panel, Intent::Preview, "preview").await?;
    if !matches!(preview, Reply::Window { context: id, selected_difficulty, .. } if id == context && selected_difficulty == chosen)
    {
        return Err(format!("step=preview observed={preview:?}").into());
    }
    require_context(&mut database, context, chosen, false).await?;
    let start = act(&mut client, &mut panel, Intent::Start, "start").await?;
    if start != (Reply::Closed { context }) {
        return Err(format!("step=start observed={start:?}").into());
    }
    require_context(&mut database, context, chosen, true).await?;

    let entry_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let instance = loop {
        if let Some(scope) = client.session_mut().activity_scope() {
            match scope.scope {
                ActivityScope::Instance { world, instance }
                    if world == clients.world && scope.source_session == *origin.as_bytes() =>
                {
                    break instance;
                }
                _ => return Err(format!("step=instance-barrier observed={scope:?}").into()),
            }
        }
        if tokio::time::Instant::now() >= entry_deadline {
            return Err("step=instance-barrier observed=timeout".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let instance_session = client.join_snapshot().game_session_id;
    fight(&mut client, &mut database, &room, instance, chosen).await?;
    let return_deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(return_deadline, "w21-boss-return");
    while client.join_snapshot().game_session_id == instance_session {
        if tokio::time::Instant::now() >= return_deadline {
            return Err("step=return observed=no-channel-barrier-after-victory".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    if client
        .session_mut()
        .activity_scope()
        .map(|scope| scope.scope)
        != Some(ActivityScope::Channel {
            world: clients.world,
            channel: clients.channel,
        })
    {
        return Err("step=return observed=wrong-channel".into());
    }
    let returned = client.join_snapshot().game_session_id;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    drop(client);

    let mut fresh = connect_world(clients, 0xd2).await?;
    if fresh.join_snapshot().game_session_id == returned {
        return Err("step=fresh-admission observed=reused-session".into());
    }
    panel.boss_key.clone_from(&room.boss);
    panel.pity_selected = fresh
        .selected_capabilities()
        .contains(&difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1);
    let reopened = act(&mut fresh, &mut panel, Intent::Open, "fresh-progress").await?;
    let Reply::Window {
        context: fresh_context,
        boss_key,
        selected_difficulty,
        personal_highest,
        unlocked_max,
        ..
    } = reopened
    else {
        return Err(format!("step=fresh-progress observed={reopened:?}").into());
    };
    if fresh_context == context
        || boss_key != room.boss
        || personal_highest != chosen
        || unlocked_max != chosen.saturating_add(1).min(room.maximum)
    {
        return Err(format!("step=fresh-progress observed=highest-{personal_highest}-unlocked-{unlocked_max} expected-highest-{chosen}").into());
    }
    let cancelled = act(&mut fresh, &mut panel, Intent::Cancel, "cancel").await?;
    if cancelled
        != (Reply::Closed {
            context: fresh_context,
        })
    {
        return Err(format!("step=cancel observed={cancelled:?}").into());
    }
    require_context(&mut database, fresh_context, selected_difficulty, true).await?;
    database.close().await?;
    if fresh.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=fresh-logout observed=refused".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_token() {
        assert!(!compact("a b\nc").contains(char::is_whitespace));
    }
}
