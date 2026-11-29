//! W15d — per-quest executable population, exercised through the production callback owner.
//!
//! Concrete player scenario (The Way of the Monk, Shrine of Guidance):
//! 1. Log in with the node-boot character, walk from its saved position to an adjacent reachable
//!    tile at (32454, 32292, 7), and identify the authored shrine from the served bundle.
//! 2. Send native USE for that shrine. Expect an accepted/committed reply plus quest-log state
//!    advancement; the callback requires level 6, questline 3, and guidance 0 and sets guidance 1.
//! 3. Send USE again with the server's current object revision. Expect a rejected reply and no
//!    quest-log advancement because this one-way per-quest callback is no longer executable.
//! 4. Log out, obtain a fresh Platform admission, query the quest log, and require the committed
//!    quest entry and its completion flag to equal the post-USE durable state.
use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::client_runtime::quest_log as journal;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) const SHRINE: TilePos = TilePos {
    x: 32454,
    y: 32292,
    floor: -7,
};
pub(super) const APPEARANCE: u16 = 50242;

struct Row {
    started: std::time::Instant,
    step: &'static str,
}

impl Row {
    fn fail(self, observed: impl std::fmt::Display) {
        let observed = observed.to_string();
        evidence(&format!("W15D_GAP step={} observed={observed}", self.step));
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W15d.full status=FAIL seconds={:.3} evidence=step-{}:{}",
            self.started.elapsed().as_secs_f64(),
            self.step,
            observed.replace(char::is_whitespace, "_")
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row {
        started: std::time::Instant::now(),
        step: "admission",
    };
    let result = verdict::indexed_timeout(
        Duration::from_secs(900),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W15d.full status=PASS seconds={:.3}",
            row.started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => row.fail(error),
        Err(_) => row.fail("timeout waiting for server reply/delta"),
    }
}

pub(super) fn pilgrimage_index() -> TestResult<u32> {
    use oteryn_gameplay_quests::quest::{loader, log, monk_shrines};
    let lowered = loader::load_embedded_quest_state("s3b-content-1")
        .map_err(|error| format!("pilgrimage quest catalogue: {error:?}"))?;
    let journal = log::loader::load_embedded_quest_log(&lowered)?;
    let index = journal
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == monk_shrines::QUEST)
        .ok_or("pilgrimage absent from the quest catalogue")?;
    Ok(u32::try_from(index)?)
}

pub(super) struct JournalCapture {
    pub(super) base: u64,
    pub(super) new: u64,
    pub(super) sequence: u64,
    pub(super) payload: Vec<u8>,
    pub(super) line: journal::QuestLine,
}

pub(super) async fn pilgrimage(
    client: &mut oteryn_dev_client::DevClientSession,
    index: u32,
    honoured: bool,
) -> TestResult<JournalCapture> {
    client.service_liveness(Duration::from_millis(1050)).await?;
    let command =
        journal::encode_quest_log_query(&journal::QuestLogQuery::Quest { quest_index: index })
            .map_err(|error| format!("pilgrimage query: {error:?}"))?;
    let reply = journal::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("pilgrimage query reply={reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    let log = journal::decode_quest_log(&delta.payload)
        .map_err(|error| format!("pilgrimage delta: {error:?}"))?;
    let Some(journal::QuestLogView::Line(line)) = log.view else {
        return Err("missing pilgrimage quest line".into());
    };
    let count = u8::from(honoured);
    let expected = format!(
        "Honour the ten mainland shrines in order. Completed shrines: {count}/10. Return to Enpa-Deia Pema after Eternity."
    );
    let guidance = line
        .missions
        .iter()
        .filter(|mission| mission.name == "Shrine of Guidance")
        .collect::<Vec<_>>();
    let guidance_ok = match guidance.as_slice() {
        [] => !honoured,
        [mission] => honoured && mission.done,
        _ => false,
    };
    if delta.server_sequence <= reply.server_sequence
        || line.quest_index != index
        || line.completed
        || !guidance_ok
        || !line
            .missions
            .iter()
            .any(|mission| mission.name == "The Three-Fold Path" && mission.text == expected)
    {
        return Err(format!("pilgrimage expected_guidance={honoured} observed={line:?}").into());
    }
    Ok(JournalCapture {
        base: delta.base_revision,
        new: delta.new_revision,
        sequence: delta.server_sequence,
        payload: delta.payload,
        line,
    })
}

pub(super) fn object_target(
    world: &BundleWorld,
    at: TilePos,
    appearance: u16,
) -> TestResult<WorldObjectTarget> {
    let tile = world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("authored object tile absent")?;
    let ordinal = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            world
                .facts()
                .base_entry(at, ordinal, *id)
                .filter(|facts| facts.appearance_id == appearance)
                .map(|_| ordinal)
        })
        .ok_or("authored object appearance absent")?;
    let key = crate::map::view::placement_key(at, ordinal).ok_or("object placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: world.facts().object_revision(key),
    })
}

pub(super) struct DedicatedCharacter {
    accounts: [String; 1],
    characters: [[u8; 16]; 1],
}

impl DedicatedCharacter {
    pub(super) fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*scope
        }
    }
}

pub(super) async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
) -> TestResult<DedicatedCharacter> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid preparation account")?;
    if scope
        .accounts
        .iter()
        .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id))
    {
        return Err("preparation account overlaps a shared fixture".into());
    }
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [row] = rows.as_slice() else {
        return Err("preparation account must have exactly one character in this world".into());
    };
    Ok(DedicatedCharacter {
        accounts: [account],
        characters: [row.as_slice().try_into()?],
    })
}

const GUILD_START: TilePos = TilePos {
    x: 32201,
    y: 32303,
    floor: -6,
};

async fn place_at_guild(scope: &SeamClients<'_>, from: TilePos) -> TestResult {
    wait_character_released(scope, 0).await?;
    let mut connection = sqlx::PgConnection::connect(scope.url).await?;
    let placed = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$4, tile_y=$5, tile_floor=$6, write_sequence=p.write_sequence+1
         FROM game_character_roots AS c
         WHERE p.character_id=c.character_id
           AND c.character_id=encode($1,'hex')::uuid
           AND c.account_id=$2::text::uuid
           AND p.world_id=encode($3,'hex')::uuid
           AND (p.tile_x,p.tile_y,p.tile_floor)=($7,$8,$9)
           AND p.house_key IS NULL
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id
                 AND s.session_state<>3
           )",
    )
    .bind(scope.characters[0].as_slice())
    .bind(&scope.accounts[0])
    .bind(scope.world.as_slice())
    .bind(i32::from(GUILD_START.x))
    .bind(i32::from(GUILD_START.y))
    .bind(-i16::from(GUILD_START.floor))
    .bind(i32::from(from.x))
    .bind(i32::from(from.y))
    .bind(-i16::from(from.floor))
    .execute(&mut connection)
    .await?;
    connection.close().await?;
    if placed.rows_affected() != 1 {
        return Err(
            "W15d placement requires one released dedicated character at its last observed tile"
                .into(),
        );
    }
    evidence(&format!(
        "FIXTURE row=W15d input=guild-placement from={from:?} to={GUILD_START:?}"
    ));
    Ok(())
}

pub(super) async fn prepare(
    row: &str,
    scope: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_protocol_oteryn::cyclopedia_character as stats;
    evidence(&format!(
        "FIXTURE row={row} input=monk-level-6 purpose=guidance-level-gate"
    ));
    let mut client = connect_character(scope, tag, 0).await?;
    let session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "q_w15d".to_owned(),
    )
    .await?;
    let from = tile(client.world_spatial().actor_position)?;
    logout_once(&mut client, scope.url).await?;
    drop(client);
    place_at_guild(scope, from).await?;
    let mut client = connect_character(scope, tag, 0).await?;
    let placed = tile(client.world_spatial().actor_position)?;
    if placed != GUILD_START {
        return Err(
            format!("W15d fixture admission at {placed:?}, expected {GUILD_START:?}").into(),
        );
    }
    if client.join_snapshot().game_session_id == session {
        return Err("seeded stats require a fresh admission".into());
    }
    let reply = client
        .session_mut()
        .gated_command(
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[stats::CharacterTab::GeneralStats as u8, 0, 0, 1],
        )
        .await?;
    let vocation = general_stats::validate(&reply.payload, general_stats::selected(&client))?;
    let experience = u64::from_le_bytes(reply.payload[1..9].try_into()?);
    let level = u32::from_le_bytes(reply.payload[9..13].try_into()?);
    if reply.status != CommandStatus::Accepted
        || reply.payload[0] != stats::CharacterTab::GeneralStats as u8
        || vocation != stats::vocation_id("monk")
        || (experience, level) != (1500, 6)
    {
        return Err(format!(
            "seeded stats status={:?} vocation={vocation:?} xp={experience} level={level}",
            reply.status
        )
        .into());
    }
    let vitals = client.actor_vitals().ok_or("seeded actor vitals absent")?;
    if (vitals.max_health, vitals.max_mana) != (175, 80) {
        return Err(format!("seeded level-6 Monk vitals observed={vitals:?}").into());
    }
    evidence(&format!(
        "W15D_SEEDED_STATS row={row} vocation=monk xp={experience} level={level} max_health={} max_mana={}",
        vitals.max_health, vitals.max_mana
    ));
    Ok(client)
}

pub(super) async fn logout_once(
    client: &mut oteryn_dev_client::DevClientSession,
    url: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let state = client
            .session_mut()
            .combat_state()
            .ok_or("combat state absent before logout")?;
        if !state.in_fight {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("combat lock still active before first logout: {state:?}").into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
    }
    harness_support::asserted_logout(client, url).await?;
    Ok(())
}

async fn walk_to(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    goal: TilePos,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        at.floor == goal.floor && at.x.abs_diff(goal.x).max(at.y.abs_diff(goal.y)) == 1
    })
    .ok_or_else(|| format!("no playable route from {from:?} to {goal:?}"))?;
    evidence(&format!(
        "W15D_ROUTE from={from:?} goal={goal:?} steps={}",
        path.len()
    ));
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("planned step landing absent")?;
        let moved = client.step(direction).await?;
        if moved.disposition == StepDisposition::Blocked {
            let occupants = client.world_entities().into_iter().flat_map(|entities| {
                entities.iter().filter_map(|entry| {
                    (entry.kind == oteryn_dev_client::EntityKind::Creature
                        && tile(entry.position).ok() == Some(expected))
                    .then_some(entry.entity)
                })
            });
            let occupant = harness_support::route_occupant(
                tile(client.world_spatial().actor_position)? == from,
                occupants,
            );
            return Err(format!("planned STEP blocked: from={from:?} to={expected:?} occupant={occupant:?} reply={moved:?}").into());
        }
        let observed = tile(client.world_spatial().actor_position)?;
        if moved.disposition != StepDisposition::Moved
            || moved.world_spatial_delta.is_none()
            || observed != expected
        {
            return Err(format!("first STEP from={from:?} direction={direction:?} expected={expected:?} observed={observed:?} result={moved:?}").into());
        }
        verdict::Harness::global().progress("walk");
        let duration = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .find(|entry| &entry.entity.identity == entities.own_identity())
            })
            .and_then(|entry| entry.motion)
            .ok_or("moved actor motion duration missing")?
            .step_duration_ms;
        client
            .service_liveness(Duration::from_millis(u64::from(duration)))
            .await?;
        client.take_events();
    }
    Ok(())
}

async fn use_portal(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    at: TilePos,
    landing: TilePos,
    appearance: u16,
) -> TestResult {
    walk_to(client, world, at).await?;
    let source = tile(client.world_spatial().actor_position)?;
    let target = object_target(world, at, appearance)?;
    let result = client
        .session_mut()
        .use_object(&target.placement, target.expected_revision)
        .await?;
    if result.status != CommandStatus::Accepted || result.disposition != UseDisposition::Committed {
        return Err(format!("Blue Valley portal USE at={at:?} result={result:?}").into());
    }
    // USE returns at its command result. The normal visibility stream carries
    // the committed relocation separately on the same connection.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let observed = tile(client.world_spatial().actor_position)?;
        if observed == landing {
            evidence(&format!("W15D_PORTAL at={at:?} landing={landing:?}"));
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if observed != source || remaining.is_zero() {
            return Err(format!(
                "Blue Valley portal at={at:?} expected={landing:?} observed={observed:?}"
            )
            .into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
        client.take_events();
    }
}

async fn start_pilgrimage(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service as npc;
    let pema = TilePos {
        x: 33603,
        y: 31468,
        floor: -7,
    };
    walk_to(client, world, pema).await?;
    let actor = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Npc
                    && entry
                        .display_name
                        .is_some_and(|name| name.as_str() == Ok("Enpa-Deia Pema"))
                    && tile(entry.position).ok() == Some(pema)
            })
        })
        .ok_or("authored Enpa-Deia Pema NPC unavailable")?
        .entity;
    for text in ["hi", "pilgrimage"] {
        let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
            npc_actor: actor,
            text: text.into(),
        })
        .map_err(|error| format!("Pema intent: {error:?}"))?;
        let reply = client
            .session_mut()
            .gated_command(
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let disposition = npc::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("Pema result: {error:?}"))?;
        if reply.status != CommandStatus::Accepted || disposition != npc::NpcIntentDisposition::Ok {
            return Err(format!(
                "Pema text={text} status={:?} disposition={disposition:?}",
                reply.status
            )
            .into());
        }
        let delta = client
            .session_mut()
            .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        let conversation = npc::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("Pema conversation: {error:?}"))?;
        if conversation.open.map(|(npc, _)| npc) != Some(actor)
            || (text == "pilgrimage"
                && !conversation
                    .lines
                    .iter()
                    .any(|line| line == "Your pilgrimage begins. Honour the ten mainland shrines in order, beginning with Guidance in Targuna, and return to me after Eternity."))
        {
            return Err(format!("Pema text={text} observed={conversation:?}").into());
        }
        client.service_liveness(Duration::from_millis(1050)).await?;
    }
    Ok(())
}

pub(super) async fn approach(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    // Global's pilgrimage starts at the Enchanted Guarded Crystal Sphere in the Guild.
    use_portal(
        client,
        world,
        TilePos {
            x: 32203,
            y: 32303,
            floor: -6,
        },
        TilePos {
            x: 33614,
            y: 31494,
            floor: -7,
        },
        50310,
    )
    .await?;
    start_pilgrimage(client, world).await?;
    use_portal(
        client,
        world,
        TilePos {
            x: 33605,
            y: 31468,
            floor: -7,
        },
        TilePos {
            x: 32456,
            y: 32291,
            floor: -7,
        },
        49948,
    )
    .await?;
    walk_to(client, world, SHRINE).await
}

pub(super) fn assert_guidance_reward(
    client: &oteryn_dev_client::DevClientSession,
    expected: u64,
) -> TestResult {
    let items = provisioning::item_index()?;
    let boots = provisioning::item_reference(&items, 50267)?;
    let inventory = client.inventory().ok_or("Guidance inventory view absent")?;
    let quantity = inventory
        .entries
        .iter()
        .chain(inventory.equipment.iter().map(|entry| &entry.item))
        .filter(|entry| entry.item_definition_ref == boots)
        .map(|entry| u64::from(entry.count.get()))
        .sum::<u64>();
    if quantity != expected {
        return Err(
            format!("Boots of Enlightenment expected={expected} observed={quantity}").into(),
        );
    }
    Ok(())
}

pub(super) async fn first_guidance_inventory(
    client: &mut oteryn_dev_client::DevClientSession,
    before: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    use_sequence: u64,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    use oteryn_dev_client::SessionEvent;
    let items = provisioning::item_index()?;
    let boots = provisioning::item_reference(&items, 50267)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let events = client.take_events();
        let mut inventory = events.into_iter().filter_map(|event| match event {
            SessionEvent::Inventory(delta) => Some(delta),
            _ => None,
        });
        if let Some(delta) = inventory.next() {
            let mut without_reward = delta.value.clone();
            let mut reward = without_reward
                .entries
                .extract_if(.., |item| item.item_definition_ref == boots);
            let exact_reward =
                reward.next().is_some_and(|item| item.count.get() == 1) && reward.next().is_none();
            drop(reward);
            if !exact_reward
                || &without_reward != before
                || delta.server_sequence <= use_sequence
                || inventory.next().is_some()
            {
                return Err(format!("first Guidance inventory publication differs from one new pair of boots: {delta:?}").into());
            }
            evidence(&format!(
                "W15D_REWARD_PUBLICATION use_sequence={use_sequence} inventory_sequence={}",
                delta.server_sequence
            ));
            return Ok(delta.value);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("Guidance USE did not publish inventory before the next command".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(50)))
            .await?;
    }
}

pub(super) fn assert_no_late_inventory(
    client: &mut oteryn_dev_client::DevClientSession,
    expected: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in client.take_events() {
        if let SessionEvent::Inventory(delta) = event
            && delta.value != *expected
        {
            return Err(
                format!("unexpected inventory publication through logout: {delta:?}").into(),
            );
        }
    }
    if client.inventory() != Some(expected) {
        return Err("inventory changed after the Guidance reward publication".into());
    }
    Ok(())
}

pub(super) async fn assert_durable_guidance(scope: &SeamClients<'_>) -> TestResult {
    let mut connection = sqlx::PgConnection::connect(scope.url).await?;
    let guidance: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid
           AND track_key='oteryn:quest-progress/quest/u15_00/the_way_of_the_monk/main_shrines/guidance'",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_one(&mut connection)
    .await?;
    let boots: Vec<i64> = sqlx::query_scalar(
        "SELECT i.quantity FROM game_item_container_entries e
         JOIN game_item_container_slots bag USING (character_id, world_id)
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id AND i.world_id=e.world_id
         WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
           AND e.parent_item_instance_id=bag.item_instance_id
           AND i.definition_family='Item' AND i.definition_production_key='oteryn:item.tibia.i50267'",
    )
    .bind(scope.characters[0].as_slice())
    .bind(scope.world.as_slice())
    .fetch_all(&mut connection)
    .await?;
    if guidance != 1 || boots != [1] {
        return Err(format!(
            "durable Guidance flag={guidance}, boots={boots:?}; expected one of each"
        )
        .into());
    }
    Ok(())
}

pub(super) fn published_shrine_revision(
    client: &mut oteryn_dev_client::DevClientSession,
    target: &WorldObjectTarget,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    let key = u64::from_be_bytes(
        target
            .placement
            .get(32..40)
            .ok_or("missing shrine placement key")?
            .try_into()?,
    );
    let (at, ordinal) =
        crate::map::view::placement_of(key).ok_or("invalid shrine placement key")?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("live shrine map view absent")?;
    if target.placement[..32] != map.header.bundle_digest || at != SHRINE {
        return Err("live shrine map binding mismatch".into());
    }
    let revision = map
        .tiles
        .iter()
        .find(|entry| tile(entry.position).ok() == Some(at))
        .and_then(|entry| {
            entry.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal: observed,
                    object_revision,
                } if observed == ordinal && item.appearance_id == APPEARANCE => {
                    Some(object_revision)
                }
                _ => None,
            })
        });
    shrine_revision(target.expected_revision, revision)
}

fn shrine_revision(base: u64, published: Option<u64>) -> TestResult<u64> {
    published.filter(|revision| *revision > base).ok_or_else(|| format!("repeat-use needs a newer published shrine revision, base={base} observed={published:?}").into())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let character = dedicated_character(clients, "NODE_BOOT_Q_W15D_ACCOUNT").await?;
    let scope = character.clients(clients);
    let mut client = prepare("W15d.full", &scope, 0xd4).await?;
    row.step = "walk-to-guidance-shrine";
    approach(&mut client, world).await?;

    row.step = "first-use-commit";
    let target = object_target(world, SHRINE, APPEARANCE)?;
    let index = pilgrimage_index()?;
    pilgrimage(&mut client, index, false).await?;
    assert_guidance_reward(&client, 0)?;
    let prior_inventory = client
        .inventory()
        .ok_or("Guidance inventory view absent")?
        .clone();
    client.take_events();
    let first = client
        .session_mut()
        .use_object(&target.placement, target.expected_revision)
        .await?;
    if first.status != CommandStatus::Accepted || first.disposition != UseDisposition::Committed {
        return Err(format!("first USE expected committed Guidance, outcome={first:?}").into());
    }
    let inventory =
        first_guidance_inventory(&mut client, &prior_inventory, first.result_server_sequence)
            .await?;
    let after = pilgrimage(&mut client, index, true).await?.line;
    assert_guidance_reward(&client, 1)?;

    row.step = "repeat-use-refusal";
    let revision = published_shrine_revision(&mut client, &target)?;
    let second = client
        .session_mut()
        .use_object(&target.placement, revision)
        .await?;
    evidence(&format!("W15D_REPEAT_USE outcome={second:?}"));
    if second.status != CommandStatus::Rejected || second.disposition != UseDisposition::Rejected {
        return Err(format!(
            "repeat USE status={:?} disposition={:?}",
            second.status, second.disposition
        )
        .into());
    }
    if pilgrimage(&mut client, index, true).await?.line != after {
        return Err("refused repeat USE changed quest-log state".into());
    }

    assert_guidance_reward(&client, 1)?;
    row.step = "logout-fresh-admission";
    let session = client.join_snapshot().game_session_id;
    logout_once(&mut client, scope.url).await?;
    assert_no_late_inventory(&mut client, &inventory)?;
    drop(client);
    let mut fresh = connect_character(&scope, 0xd5, 0).await?;
    if fresh.join_snapshot().game_session_id == session
        || pilgrimage(&mut fresh, index, true).await?.line != after
    {
        return Err("fresh admission lost committed quest-log state".into());
    }
    assert_durable_guidance(&scope).await?;
    assert_guidance_reward(&fresh, 1)?;
    logout_once(&mut fresh, scope.url).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journey_regression_replays_with_the_published_shrine_revision() {
        assert!(shrine_revision(2, None).is_err());
        assert!(shrine_revision(2, Some(2)).is_err());
        assert_eq!(shrine_revision(2, Some(3)).ok(), Some(3));
    }
}
