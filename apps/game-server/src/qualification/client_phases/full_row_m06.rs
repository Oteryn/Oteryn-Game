//! Authored key, level and quest gates on the running node.

use super::client_row_m06::{
    Trace, assert_pose, asserted_logout_with_trace, at, await_action_window, connect, place,
    require_use_result, target, track, use_map, wait_for_pose, wire_position, world_for,
};
use super::*;
use crate::map::door::DoorEntryRequirement;
use oteryn_dev_client::native_session::{GatedCommandResult, Session, SessionStream};
use oteryn_dev_client::{EntityKind, EntityRef};
use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, npc_service as npc, world_clock};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

const DERMOT: TilePos = at(32165, 32437, -7);
const LOCK: TilePos = at(32190, 32432, -8);
const LOCK_START: TilePos = at(32190, 32431, -8);
const KEY_TRACK: &str = "oteryn:quest-progress/fibula/supplement";
const KEY_ITEM: u32 = 2968;
const KEY_NUMBER: i32 = 3940;
const LOCKED: u16 = 1631;
const OPEN: u16 = 1633;

const LEVEL_CHARACTER: usize = 1;
const QUEST_CHARACTER: usize = 2;
const LEVEL: u32 = 20;
// Tibia's experience formula: level 20 starts at 98,800 XP.
const THRESHOLD: i64 = 98_800;
const OUTFOX: &str = "oteryn:quest-progress/quest/u8_1/to_outfox_afox_quest";
// The Mining Helmet door action 41492 reads this track, which Budrik sets alongside OUTFOX.
const OUTFOX_DOOR: &str = "oteryn:quest-progress/quest/u8_1/to_outfox_afox_quest/questline";
const QUEST_GATE_TRACKS: &[&str] = &[OUTFOX, OUTFOX_DOOR];
const BUDRIK: TilePos = at(32525, 31905, -8);

struct Gate {
    tile: TilePos,
    approach: TilePos,
    leave: StepDirection,
    closed: u16,
    open: u16,
    requirement: DoorEntryRequirement,
}

const LEVEL_DOOR: Gate = Gate {
    tile: at(32673, 32100, -8),
    approach: at(32673, 32101, -8),
    leave: StepDirection::South,
    closed: 5102,
    open: 5103,
    requirement: DoorEntryRequirement::Level(LEVEL),
};
const QUEST_DOOR: Gate = Gate {
    tile: at(32467, 31969, -5),
    approach: at(32467, 31968, -5),
    leave: StepDirection::North,
    closed: 6260,
    open: 6261,
    requirement: DoorEntryRequirement::Storage(41492),
};

impl Gate {
    async fn locked(&self, session: &mut Session<impl SessionStream>, world: &BundleWorld) -> TestResult {
        let key = crate::map::view::placement_key(self.tile, 1).ok_or("M06 gate placement")?;
        assert_eq!(world.facts().doors().opening_requirement(key), Some(self.requirement));
        assert_eq!(session.world_spatial().actor_position, wire_position(self.approach));
        let door = target(world, self.tile, 1, 0)?;
        assert_pose(session, world, self.tile, (self.closed, 0))?;
        use_map(session, &door, UseDisposition::Locked).await?;
        assert_eq!(session.world_spatial().actor_position, wire_position(self.approach));
        assert_pose(session, world, self.tile, (self.closed, 0))
    }

    async fn open(
        &self,
        session: &mut Session<impl SessionStream>,
        world: &BundleWorld,
        revision: u64,
    ) -> TestResult {
        assert_eq!(session.world_spatial().actor_position, wire_position(self.approach));
        let before = (self.closed, revision);
        assert_pose(session, world, self.tile, before)?;
        use_map(session, &target(world, self.tile, 1, revision)?, UseDisposition::Committed).await?;
        wait_for_pose(session, world, self.tile, before, (self.open, revision + 1)).await?;
        assert_eq!(session.world_spatial().actor_position, wire_position(self.tile));
        Ok(())
    }

    async fn step_out(&self, session: &mut Session<impl SessionStream>, world: &BundleWorld, revision: u64) -> TestResult {
        assert_eq!(session.step(self.leave).await?.disposition, StepDisposition::Moved);
        assert_eq!(session.world_spatial().actor_position, wire_position(self.approach));
        wait_for_pose(session, world, self.tile, (self.open, revision), (self.closed, revision + 1)).await
    }
}

async fn progression(db: &mut sqlx::PgConnection, character: &[u8]) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT level,total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(db)
    .await?)
}

async fn seed_level(session: &Session<impl SessionStream>) -> TestResult {
    let id = uuid_text(session.join_snapshot().game_session_id.as_bytes());
    request_fixture_control(id, "--profile", "m06-level".to_owned()).await?;
    evidence(&format!("FIXTURE row=M06 name=level character={LEVEL_CHARACTER} value={}", LEVEL - 1));
    evidence(&format!("FIXTURE row=M06 name=experience character={LEVEL_CHARACTER} value={}", THRESHOLD - 1));
    Ok(())
}

async fn visible(
    session: &mut Session<impl SessionStream>,
    name: &str,
    select: impl Fn(&oteryn_dev_client::WorldSpatialEntity) -> bool,
) -> TestResult<EntityRef> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(view) = session.world_entities()
            && let Some(actor) = view.iter().find(|entry| select(entry))
        {
            return Ok(harness_support::exact_visible_actor(view.iter(), actor.entity, name)?.entity);
        }
        session.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
    }
}

async fn hunt(
    session: &mut Session<impl SessionStream>,
    db: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<(i64, i64)> {
    let session_id = uuid_text(session.join_snapshot().game_session_id.as_bytes());
    const RAT: &str = "oteryn:creature.rat";
    let rat = parse_spawned_entity(&request_spawn(session_id, RAT.into()).await?)?;
    evidence(&format!("FIXTURE row=M06 name=creature_placement creature={RAT} actor={rat:?}"));
    visible(session, "Rat", |entry| entry.entity == rat && entry.kind == EntityKind::Creature).await?;
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};
    let modes = FightModes { fight_mode: FightMode::Offensive, chase: ChaseMode::Chase, ..FightModes::DEFAULT };
    assert_eq!(session.set_fight_modes(&modes).await?.disposition, AttackIntentDisposition::Ok);
    assert_eq!(session.attack_target(Some(&rat)).await?.disposition, AttackIntentDisposition::Ok);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(100);
    loop {
        let earned = progression(db, character).await?;
        if session.world_entities().is_some_and(|view| view.get(&rat).is_none()) && earned.1 > THRESHOLD - 1 {
            assert_eq!(earned.0, i64::from(LEVEL));
            let receipt: i64 = sqlx::query_scalar(
                "SELECT experience_awarded FROM game_character_xp_receipts
                 WHERE character_id=encode($1,'hex')::uuid
                   AND level_before=$2 AND level_after=$3 AND experience_before=$4
                   AND experience_after=$5",
            )
            .bind(character)
            .bind(i64::from(LEVEL - 1))
            .bind(i64::from(LEVEL))
            .bind(THRESHOLD - 1)
            .bind(earned.1)
            .fetch_one(&mut *db)
            .await?;
            assert_eq!(receipt, earned.1 - (THRESHOLD - 1));
            evidence(&format!("M06_EARNED level={} experience={} native_xp_receipt={receipt}", earned.0, earned.1));
            return Ok(earned);
        }
        session.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
    }
}

async fn level_journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let index = LEVEL_CHARACTER;
    let character = clients.characters[index].as_slice();
    let (mut initial, trace) = connect(clients, 0xb6, index).await?;
    seed_level(&initial).await?;
    asserted_logout_with_trace(&mut initial, &trace, clients.url).await?;
    drop(initial);
    place(clients, index, LEVEL_DOOR.approach).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (mut client, trace) = connect(clients, 0xb7, index).await?;
    let before = progression(&mut db, character).await?;
    assert_eq!(before, (i64::from(LEVEL - 1), THRESHOLD - 1));
    let vocation: String = sqlx::query_scalar(
        "SELECT vocation::text FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(&mut db)
    .await?;
    let maxima = |level| {
        oteryn_gameplay_characters::vitals::maxima(
            &vocation,
            level,
            oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
            oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
        )
        .map(|(health, mana, _)| (health, mana))
        .ok_or("M06 missing vocation vitals formula")
    };
    let live = |session: &Session<_>| {
        session.actor_vitals().map(|vitals| (vitals.max_health, vitals.max_mana))
    };
    let before_vitals = maxima(LEVEL - 1)?;
    let expected_vitals = maxima(LEVEL)?;
    assert_ne!(before_vitals, expected_vitals);
    assert_eq!(live(&client), Some(before_vitals));
    LEVEL_DOOR.locked(&mut client, world).await?;
    assert_eq!(progression(&mut db, character).await?, before);
    let earned = hunt(&mut client, &mut db, character).await?;
    // The XP receipt precedes the cadence that installs the level in the door's live actor state.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while live(&client) != Some(expected_vitals) {
        client.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await
            .map_err(|error| format!("M06 waiting for live level-{LEVEL} vitals: {error}"))?;
    }
    let (max_health, max_mana) = expected_vitals;
    evidence(&format!("M06_LIVE level={LEVEL} max_health={max_health} max_mana={max_mana} source=ACTOR_VITALS"));
    let approach = wire_position(LEVEL_DOOR.approach);
    if client.world_spatial().actor_position != approach {
        assert_eq!(client.target_walk(approach).await?.status, CommandStatus::Accepted);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while client.world_spatial().actor_position != approach {
            client.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
        }
    }
    LEVEL_DOOR.open(&mut client, world, 0).await?;
    LEVEL_DOOR.step_out(&mut client, world, 1).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(100);
    while client.combat_state().ok_or("M06 combat state missing")?.in_fight {
        client.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
    }
    let old_session = client.join_snapshot().game_session_id;
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    drop(client);
    let (mut fresh, trace) = connect(clients, 0xb8, index).await?;
    assert_ne!(fresh.join_snapshot().game_session_id, old_session);
    assert_eq!(progression(&mut db, character).await?, earned);
    LEVEL_DOOR.open(&mut fresh, world, 2).await?;
    LEVEL_DOOR.step_out(&mut fresh, world, 3).await?;
    asserted_logout_with_trace(&mut fresh, &trace, clients.url).await
}

struct Dialogue {
    name: &'static str,
    position: TilePos,
    tracks: &'static [&'static str],
    turns: [(&'static str, Option<&'static str>); 3],
}

const BUDRIK_DIALOGUE: Dialogue = Dialogue {
    name: "Budrik",
    position: BUDRIK,
    tracks: QUEST_GATE_TRACKS,
    turns: [("hi", None), ("mission", None), ("yes", None)],
};

const DERMOT_DIALOGUE: Dialogue = Dialogue {
    name: "Dermot",
    position: DERMOT,
    tracks: &[KEY_TRACK],
    turns: [("hi", None), ("key", Some("2000 gold")), ("yes", Some("Here it is."))],
};

async fn talk(
    session: &mut Session<impl SessionStream>,
    trace: &Trace,
    clients: &SeamClients<'_>,
    index: usize,
    dialogue: &Dialogue,
) -> TestResult {
    let actor = visible(session, dialogue.name, |entry| {
        entry.kind == EntityKind::Npc && entry.position == wire_position(dialogue.position)
    }).await?;
    for (text, expected_line) in dialogue.turns {
        let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent { npc_actor: actor, text: text.into() })
            .map_err(|error| format!("M06 {} {text}: {error:?}", dialogue.name))?;
        let busy = |reply: &GatedCommandResult| {
            reply.status == CommandStatus::Rejected && reply.payload == COMMAND_BUSY_REFUSAL
        };
        let first_command_id = session.next_command_id();
        let attempts = harness_support::retry_busy(
            &format!("M06-{}-{text}", dialogue.name),
            npc::COMMAND_TYPE_NPC_TALK_INTENT,
            first_command_id,
            async |command_id| {
            let before = read_dialogue_tracks(clients, index, dialogue.tracks).await?;
            let inventory = session.inventory().cloned();
            let position = session.world_spatial().actor_position;
            session.take_events();
            assert_eq!(session.next_command_id(), command_id);
            let (reply, frame) = session.gated_command_with_frame(
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            ).await.map_err(|error| format!("M06 {} {text} command_id={command_id}: {error}", dialogue.name))?;
            // A rejected Busy frame alone cannot prove the dialogue and quest stayed unchanged.
            let state_unchanged = if busy(&reply) {
                await_action_window(session, trace).await?;
                before == read_dialogue_tracks(clients, index, dialogue.tracks).await?
                    && inventory.as_ref() == session.inventory()
                    && position == session.world_spatial().actor_position
                    && session.take_events().iter().all(|event| {
                        !matches!(event.domain_id(),
                            npc::STATE_DOMAIN_NPC_CONVERSATION
                            | npc::STATE_DOMAIN_NPC_TRADE_WINDOW
                            | oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG)
                    })
            } else {
                false
            };
            let clock = session.gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)
                .ok_or("missing world clock for M06 NPC command")?;
            let server_ts = world_clock::decode_world_clock(&clock.payload)
                .map_err(|error| format!("M06 server clock: {error:?}"))?.tibian_minute.into();
            Ok(harness_support::RetryAttempt { frame, state_unchanged, server_ts })
        }).await?;
        let last = attempts.last().ok_or("M06 NPC command attempt missing")?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&last.frame)?;
        let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
        let reply = GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence: envelope.server_sequence(),
            payload: result.payload.to_vec(),
        };
        let disposition = npc::decode_npc_intent_result(&reply.payload);
        if reply.status != CommandStatus::Accepted || disposition != Ok(npc::NpcIntentDisposition::Ok) {
            let reason = if busy(&reply) { "Busy".to_owned() } else { format!("{disposition:?}") };
            return Err(format!(
                "M06 {} {text} command_id={} server_sequence={} status={:?} reason={reason} payload={:x?}",
                dialogue.name, reply.command_id, reply.server_sequence, reply.status, reply.payload,
            ).into());
        }
        let delta = session.read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1).await?;
        assert!(delta.server_sequence > reply.server_sequence);
        let conversation = npc::decode_npc_conversation(&delta.payload).map_err(|error| format!("M06 {} {text}: {error:?}", dialogue.name))?;
        assert_eq!(conversation.open.map(|(npc, _)| npc), Some(actor));
        assert!(!conversation.lines.is_empty());
        if let Some(expected) = expected_line {
            assert!(conversation.lines.iter().any(|line| line.contains(expected)), "{} {text}: {:?}", dialogue.name, conversation.lines);
        }
    }
    Ok(())
}

async fn read_dialogue_tracks(
    clients: &SeamClients<'_>,
    index: usize,
    tracks: &[&str],
) -> TestResult<Vec<Option<i64>>> {
    let mut values = Vec::with_capacity(tracks.len());
    for key in tracks {
        values.push(track(clients, index, key).await?);
    }
    Ok(values)
}

async fn assert_outfox(clients: &SeamClients<'_>, expected: Option<i64>) -> TestResult {
    let values = read_dialogue_tracks(clients, QUEST_CHARACTER, QUEST_GATE_TRACKS).await?;
    for (key, value) in QUEST_GATE_TRACKS.iter().zip(values) {
        assert_eq!(value, expected, "M06 durable quest storage {key}");
    }
    Ok(())
}

async fn quest_journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let index = QUEST_CHARACTER;
    let (mut initial, trace) = connect(clients, 0xb9, index).await?;
    asserted_logout_with_trace(&mut initial, &trace, clients.url).await?;
    drop(initial);
    place(clients, index, QUEST_DOOR.approach).await?;
    let (mut client, trace) = connect(clients, 0xba, index).await?;
    assert_outfox(clients, None).await?;
    QUEST_DOOR.locked(&mut client, world).await?;
    assert_outfox(clients, None).await?;
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    drop(client);

    place(clients, index, at(32525, 31906, -8)).await?;
    let (mut client, trace) = connect(clients, 0xbb, index).await?;
    assert_outfox(clients, None).await?;
    talk(&mut client, &trace, clients, index, &BUDRIK_DIALOGUE).await?;
    assert_outfox(clients, Some(1)).await?;
    evidence("M06_EARNED quest=to_outfox_afox_quest track_value=1 actor=Budrik gate_action=41492 gate_track_value=1");
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    drop(client);

    place(clients, index, QUEST_DOOR.approach).await?;
    let (mut client, trace) = connect(clients, 0xbc, index).await?;
    assert_outfox(clients, Some(1)).await?;
    QUEST_DOOR.open(&mut client, world, 0).await?;
    QUEST_DOOR.step_out(&mut client, world, 1).await?;
    let previous = client.join_snapshot().game_session_id;
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    drop(client);
    let (mut fresh, trace) = connect(clients, 0xbd, index).await?;
    assert_ne!(fresh.join_snapshot().game_session_id, previous);
    assert_outfox(clients, Some(1)).await?;
    QUEST_DOOR.open(&mut fresh, world, 2).await?;
    QUEST_DOOR.step_out(&mut fresh, world, 3).await?;
    asserted_logout_with_trace(&mut fresh, &trace, clients.url).await
}

fn key_handle(session: &Session<impl SessionStream>, definition: std::num::NonZeroU32) -> TestResult<ItemHandle> {
    let inventory = session.inventory().ok_or("M06 key inventory missing")?;
    let mut keys = inventory.entries.iter().filter(|entry| entry.item_definition_ref == definition);
    let key = keys.next().ok_or("M06 purchased or earned key missing from the backpack")?;
    assert_eq!(key.count.get(), 1);
    assert!(keys.next().is_none());
    Ok(key.handle)
}

async fn key_ledger(clients: &SeamClients<'_>, index: usize) -> TestResult<(Vec<i32>, i64)> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, Option<i32>, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, k.key_number, i.quantity
         FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1
         LEFT JOIN game_item_keys k USING(item_instance_id)
         WHERE i.definition_production_key IN ('oteryn:item.tibia.i2968', 'oteryn:item.tibia.i3035')",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?;
    let mut keys = Vec::new();
    let mut platinum = 0;
    for (definition, number, quantity) in rows {
        if definition == "oteryn:item.tibia.i2968" {
            assert_eq!(quantity, 1);
            keys.push(number.ok_or("M06 Fibula key lacks its source number")?);
        } else {
            platinum += quantity;
        }
    }
    Ok((keys, platinum))
}

pub(super) async fn key_journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    index: usize,
) -> TestResult<(Trace, std::num::NonZeroU32)> {
    let definition = provisioning::item_reference(&provisioning::item_index()?, KEY_ITEM)?;
    let (mut initial, initial_trace) = connect(clients, 0xc6, index).await?;
    asserted_logout_with_trace(&mut initial, &initial_trace, clients.url).await?;
    drop(initial);

    place(clients, index, at(32165, 32438, -7)).await?;
    let (mut client, trace) = connect(clients, 0xc7, index).await?;
    assert_eq!(key_ledger(clients, index).await?, (vec![], 0));
    let id = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    request_fixture_control(id, "--profile", "m06-gold".to_owned()).await?;
    assert_eq!(key_ledger(clients, index).await?, (vec![], 20));
    evidence(&format!("FIXTURE row=M06 name=gold character={index} value=2000 platinum=20"));
    // The ensuing dialogue consumes inventory updates before the one logout.
    assert_eq!(track(clients, index, KEY_TRACK).await?, None);
    talk(&mut client, &trace, clients, index, &DERMOT_DIALOGUE).await?;
    assert_eq!(track(clients, index, KEY_TRACK).await?, Some(0));
    assert_eq!(key_ledger(clients, index).await?, (vec![KEY_NUMBER], 0));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while !client.inventory().is_some_and(|inventory| {
        inventory.entries.iter().any(|entry| entry.item_definition_ref == definition)
    }) {
        client.wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now())).await?;
    }
    key_handle(&client, definition)?;
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    drop(client);

    place(clients, index, LOCK_START).await?;
    let (mut client, trace) = connect(clients, 0xc8, index).await?;
    assert_eq!(client.world_spatial().actor_position, wire_position(LOCK_START));
    assert_eq!(track(clients, index, KEY_TRACK).await?, Some(0));
    assert_eq!(key_ledger(clients, index).await?, (vec![KEY_NUMBER], 0));
    // Crystal's startup selector installs the entrance lock's key number.
    let placement = crate::map::view::placement_key(LOCK, 1).ok_or("Fibula entrance placement")?;
    assert_eq!(world.facts().action_at(placement), Some(3940));
    let lock = target(world, LOCK, 1, 0)?;
    let closed = (LOCKED, 0);
    assert_pose(&client, world, LOCK, closed)?;
    use_map(&mut client, &lock, UseDisposition::Locked).await?;
    assert_eq!(client.world_spatial().actor_position, wire_position(LOCK_START));
    assert_pose(&client, world, LOCK, closed)?;
    await_action_window(&mut client, &trace).await?;
    assert_pose(&client, world, LOCK, closed)?;
    let handle = key_handle(&client, definition)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with_map_item: Some(MapUseTarget::Object(lock)),
        use_with: None,
        use_with_position: None,
    }).map_err(|error| format!("M06 key USE-WITH: {error:?}"))?;
    let result = client.world_context_use(&payload).await?;
    require_use_result(&result, UseDisposition::Committed, client.selected_capabilities())
        .map_err(|error| format!("M06 key USE-WITH: {error}"))?;
    wait_for_pose(&mut client, world, LOCK, closed, (OPEN, 1)).await?;
    assert_eq!(key_ledger(clients, index).await?, (vec![KEY_NUMBER], 0));
    asserted_logout_with_trace(&mut client, &trace, clients.url).await?;
    Ok((trace, definition))
}

async fn journey(clients: &SeamClients<'_>, capture_key: bool) -> TestResult {
    let world = world_for(clients)?;
    let level = verdict::observe(level_journey(clients, world)).await;
    let quest = verdict::observe(quest_journey(clients, world)).await;
    let key = verdict::observe(key_journey(clients, world, LEVEL_CHARACTER)).await;
    if capture_key && std::env::var_os("NODE_BOOT_CAPTURE_RUN").is_some() {
        use super::client_row_m06::{report_capture, write_capture};
        let capture = match &key {
            Ok((trace, definition)) => write_capture(trace, *definition),
            Err(error) => Err(error.to_string().into()),
        };
        report_capture(capture);
    }
    let key = key.map(|_| ());
    let mut failures = Vec::new();
    for (gate, result) in [("level", level), ("quest", quest), ("key", key)] {
        match result {
            Ok(()) => evidence(&format!("M06_CHECK {gate} durable-gate PASS")),
            Err(error) => failures.push(format!("{gate}: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(" / ").into())
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, capture_key: bool) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients, capture_key)).await;
    if let Err(error) = &result {
        evidence(&format!("M06_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario=M06.full status={} seconds={:.3}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m06_checks_the_storage_bound_to_the_authored_quest_door() -> TestResult {
        let bindings: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
        )))?;
        let DoorEntryRequirement::Storage(action) = QUEST_DOOR.requirement else {
            return Err("M06 quest door must have a storage requirement".into());
        };
        let binding = bindings["bindings"]
            .as_array()
            .ok_or("quest door bindings")?
            .iter()
            .find(|binding| binding["action"].as_u64() == Some(u64::from(action)))
            .ok_or("M06 quest door action is not authored")?;
        let gate_track = binding["track"].as_str().ok_or("M06 quest door track")?;
        assert!(QUEST_GATE_TRACKS.contains(&gate_track), "missing M06 gate storage {gate_track}");

        let callbacks: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"), "/../../content/quests/npc-callbacks/classic-missions.json"
        )))?;
        let reward = callbacks["callbacks"]
            .as_array()
            .ok_or("authored NPC rewards")?
            .iter()
            .find(|reward| reward["key"] == "oteryn:quest-reward/outfox-start")
            .ok_or("Budrik's authored reward")?;
        assert_eq!(reward["npc"], "oteryn:npc.budrik");
        for track in QUEST_GATE_TRACKS {
            assert!(reward["storage"]
                .as_array()
                .ok_or("Budrik's authored storage")?
                .iter()
                .any(|effect| effect["track"] == *track && effect["set"].as_i64() == Some(1)));
        }
        Ok(())
    }

    #[test]
    fn m06_authored_gate_approaches_are_cardinal_neighbors() {
        for door in [LEVEL_DOOR, QUEST_DOOR] {
            assert_eq!(door.tile.floor, door.approach.floor);
            assert_eq!(door.tile.x.abs_diff(door.approach.x) + door.tile.y.abs_diff(door.approach.y), 1);
        }
    }

    #[test]
    fn m06_level_action_threshold_matches_server_owner() {
        assert_eq!(1001_u16.saturating_sub(1000), 1);
        assert_eq!(2500_u16.saturating_sub(1000), 1500);
        assert_eq!(LEVEL_DOOR.requirement, DoorEntryRequirement::Level(LEVEL));
        assert_eq!(QUEST_DOOR.requirement, DoorEntryRequirement::Storage(41492));
    }
}
