//! P22a: track and untrack the Rat across committed logouts.
use super::*;
use oteryn_dev_client::{DevClientSession, WireCapture};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, cyclopedia_tracker as tr, decode_server_accepted,
    decode_state_delta, decode_wire_envelope, inventory_capacity::InventoryCapacity,
};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use std::io::Write;

const RAT_KILLS: u32 = 1;
const RAT: &str = "oteryn:creature.rat";
const UNKNOWN: &str = "oteryn:creature.no-such-race-p22a";
const BEST: u32 = tr::COMMAND_TYPE_BESTIARY_TRACKER;
const BOSS: u32 = tr::COMMAND_TYPE_BOSSTIARY_TRACKER;

fn tracker(boss: bool, rat: bool) -> tr::TrackerSnapshot {
    // Rat is Trivial and Common. Global's ordinary Trivial stages are 10, 100 and 250.
    // https://tibia.fandom.com/wiki/Rat
    // https://tibia.fandom.com/wiki/Template:Bestiary_Table
    tr::TrackerSnapshot {
        boss,
        entries: rat
            .then(|| tr::TrackerEntry {
                creature_key: RAT.into(),
                kill_count: RAT_KILLS,
                thresholds: [10, 100, 250],
                completed: false,
            })
            .into_iter()
            .collect(),
    }
}

async fn enter(
    clients: &SeamClients<'_>,
    tag: u8,
    rat: bool,
    capture: &WireCapture,
) -> TestResult<DevClientSession> {
    let mut client = connect_character_recording(clients, tag, 1, Some(capture.clone())).await?;
    let session = client.session_mut();
    let joined = session
        .gated_snapshot(tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER)
        .and_then(|snapshot| tr::decode_domain_snapshot(&snapshot.payload));
    expect(
        joined == Some((tracker(false, rat), tracker(true, false))),
        "join-tracker",
        joined,
    )?;
    Ok(client)
}

async fn committed(db: &mut PgConnection, character: &str, rat: bool) -> TestResult {
    let entries: Vec<(i16, String)> = sqlx::query_as(
        "SELECT tracker_kind, creature_key FROM game_character_cyclopedia_tracker
         WHERE character_id=$1::uuid ORDER BY tracker_kind, creature_key",
    )
    .bind(character)
    .fetch_all(&mut *db)
    .await?;
    let expected: Vec<_> = rat.then(|| (1, RAT.to_owned())).into_iter().collect();
    expect(entries == expected, "postgres-trackers", entries)?;
    let kills: Option<i64> = sqlx::query_scalar(
        "SELECT kill_count FROM game_character_bestiary_progress
         WHERE character_id=$1::uuid AND race_key=$2",
    )
    .bind(character)
    .bind(RAT)
    .fetch_optional(db)
    .await?;
    expect(
        kills == Some(i64::from(RAT_KILLS)),
        "postgres-rat-kills",
        kills,
    )
}

type Custody = Vec<(String, i64, String, String)>;

async fn custody(
    db: &mut PgConnection,
    character: &str,
    include_all_inbox: bool,
) -> TestResult<Custody> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE edges AS (
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS location
             FROM game_item_container_entries e
           UNION ALL
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
             FROM game_item_nested_entries e
         ), carried AS (
           SELECT item_instance_id, to_jsonb(s) AS location FROM game_item_container_slots s
            WHERE character_id=$1::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
            WHERE character_id=$1::uuid
           UNION ALL
           SELECT s.item_instance_id, to_jsonb(s) FROM game_item_character_inbox_locations s
            JOIN game_item_instances i USING (item_instance_id)
            WHERE s.character_id=$1::uuid AND ($2 OR i.definition_production_key='oteryn:item.tibia.i23721')
           UNION ALL
           SELECT e.item_instance_id, e.location FROM carried c
            JOIN edges e ON e.parent_item_instance_id=c.item_instance_id
         )
         SELECT i.definition_production_key, i.quantity, to_jsonb(i)::text, c.location::text
           FROM carried c JOIN game_item_instances i USING (item_instance_id)
          ORDER BY item_instance_id",
    )
    .bind(character)
    .bind(include_all_inbox)
    .fetch_all(db)
    .await?)
}

async fn capacity_baseline(
    db: &mut PgConnection,
    character: &str,
    items: &Custody,
) -> TestResult<(InventoryCapacity, u64)> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level::bigint, COALESCE(b.vocation, 'none')
           FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id)
          WHERE p.character_id=$1::uuid",
    ).bind(character).fetch_one(db).await?;
    // The default Node Boot Sorcerer profile starts at 600 oz and gains Global's 10 oz per level.
    // https://tibia.fandom.com/wiki/Capacity and https://tibia.fandom.com/wiki/Sorcerer
    expect(
        vocation == "sorcerer" && level >= 1,
        "capacity-profile",
        (&vocation, level),
    )?;
    let capacity = 60_000 + (u64::try_from(level)? - 1) * 1_000;
    let mut carried = 0;
    for (key, quantity, _, _) in items {
        // Tibia Fandom item weights in centi-ounces. Scorcher uses the Crystal
        // Newhaven starter item weight where the Global archive has no entry.
        let unit = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("21348") => 1_500,     // Scorcher
            Some("21400") => 1_400,     // Spellbook of the Novice
            Some("34017") => 500,       // Lit Torch
            Some("3355") => 2_200,      // Leather Helmet
            Some("3561") => 2_400,      // Jacket
            Some("3559") => 1_800,      // Leather Legs
            Some("3552") => 900,        // Leather Boots
            Some("2854") => 1_800,      // Backpack
            Some("3003") => 1_800,      // Rope
            Some("3457") => 3_500,      // Shovel
            Some("268" | "266") => 270, // Mana Potion and Health Potion
            Some("3031") => 1,          // Gold Coin
            Some("3578") => 520,        // Fish
            Some("21351") => 210,       // Light Stone Shower Rune
            _ => return Err(format!("P22a has no independent weight for {key}").into()),
        };
        carried += unit * u64::try_from(*quantity)?;
    }
    Ok((
        InventoryCapacity::from_carried(capacity, carried).ok_or("invalid capacity baseline")?,
        carried,
    ))
}

fn capacity_assertions(
    client: &mut DevClientSession,
    (capacity, carried): (InventoryCapacity, u64),
) -> TestResult<harness_support::CapacityAssertions> {
    let session = client.session_mut();
    expect(
        session.selected_capabilities().contains(
            &oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
        ),
        "capacity-capability",
        session.selected_capabilities(),
    )?;
    harness_support::CapacityAssertions::new(
        session.selected_capabilities(),
        capacity,
        carried,
        session.last_server_sequence() + 1,
    )
}

fn client_custody(client: &DevClientSession) -> TestResult<oteryn_dev_client::CharacterInventory> {
    let mut inventory = client
        .inventory()
        .ok_or("missing admission inventory")?
        .clone();
    // Wire handles are scoped to one admission; PostgreSQL checks persistent identities.
    let handle = std::num::NonZeroU64::MIN;
    if let Some(bag) = inventory.main_backpack.as_mut() {
        bag.handle = handle;
    }
    for entry in &mut inventory.entries {
        entry.handle = handle;
    }
    for slot in &mut inventory.equipment {
        slot.item.handle = handle;
    }
    Ok(inventory)
}

fn change(action: tr::TrackerAction, key: &str) -> tr::TrackerRequest {
    tr::TrackerRequest::Change {
        action,
        creature_key: key.to_owned(),
    }
}

struct Exchange<'a> {
    step: &'a str,
    command: u32,
    request: tr::TrackerRequest,
    rat: bool,
    refusal: Option<tr::TrackerRefusal>,
}

async fn call(client: &mut DevClientSession, exchange: Exchange<'_>) -> TestResult {
    let Exchange {
        step,
        command,
        request,
        rat,
        refusal,
    } = exchange;
    let payload = tr::encode_request(&request).ok_or("invalid tracker request")?;
    let session = client.session_mut();
    let reply = session
        .gated_command(tr::CAPABILITY_CYCLOPEDIA_TRACKER_V1, command, &payload)
        .await?;
    let reason = tr::decode_refusal(&reply.payload);
    evidence(&format!(
        "P22a step={step} command_id={} server_sequence={} status={:?} refusal={reason:?}",
        reply.command_id, reply.server_sequence, reply.status,
    ));
    match refusal {
        Some(expected) => expect(
            reply.status == CommandStatus::Rejected && reason == Some(expected),
            step,
            &reply,
        )?,
        None => {
            let observed = tr::decode_snapshot(&reply.payload);
            expect(
                reply.status == CommandStatus::Accepted
                    && observed == Some(tracker(command == BOSS, rat)),
                step,
                (&reply, observed),
            )?;
        }
    }
    check_events(client)
}

fn check_events(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    let session = client.session_mut();
    let duplicates = session.take_duplicate_outcomes();
    expect(duplicates.is_empty(), "duplicate-reply", duplicates)?;
    for event in session.take_events() {
        let collateral = match &event {
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::ItemEffects(_) => true,
            _ if event.domain_id() == tr::STATE_DOMAIN_CYCLOPEDIA_TRACKER => true,
            _ => false,
        };
        expect(!collateral, "unexpected-tracker-side-effect", event)?;
    }
    Ok(())
}

async fn read(client: &mut DevClientSession, step: &str, command: u32, rat: bool) -> TestResult {
    call(
        client,
        Exchange {
            step,
            command,
            request: tr::TrackerRequest::Read,
            rat,
            refusal: None,
        },
    )
    .await
}

async fn leave(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    check_events(client)
}

fn write_capture(
    directory: &Path,
    manifest: &mut std::fs::File,
    name: &str,
    bytes: &[u8],
) -> TestResult {
    let mut file = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(directory.join(name))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    writeln!(manifest, "{digest}  {name}")?;
    Ok(())
}

async fn save_session(
    directory: &Path,
    phase: usize,
    manifest: &mut std::fs::File,
    capture: WireCapture,
    mut capacity: harness_support::CapacityAssertions,
) -> TestResult<Vec<String>> {
    let (server, commands) = capture.finish().await?;
    expect(
        !server.is_empty() && !commands.is_empty(),
        "capture-empty",
        phase,
    )?;
    let mut unread = server.as_slice();
    let mut trace = None;
    let mut failures = Vec::new();
    while !unread.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut unread).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::ServerAccepted => {
                trace = decode_server_accepted(envelope.payload())?.connection_trace;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if let Err(error) =
                    capacity.observe_delta(delta, envelope.server_sequence(), &mut None)
                {
                    failures.push(error.to_string());
                }
            }
            _ => {}
        }
    }
    if failures.is_empty()
        && let Err(error) = capacity.require_admission_publication()
    {
        failures.push(error.to_string());
    }
    let trace = trace
        .map(|id| uuid_text(&id))
        .unwrap_or_else(|| "missing".to_owned());
    for failure in &mut failures {
        *failure = format!("phase={phase} trace={trace} {failure}");
        evidence(&format!("P22a capacity FAIL {failure}"));
    }
    write_capture(
        directory,
        manifest,
        &format!("p22a-{phase}-server.bin"),
        &server,
    )?;
    write_capture(
        directory,
        manifest,
        &format!("p22a-{phase}-commands.bin"),
        &commands,
    )?;
    Ok(failures)
}

fn rat_race_ref() -> TestResult<std::num::NonZeroU32> {
    let index = full_row_p05::canonical_races()?
        .iter()
        .position(|(race, _)| race.key() == RAT)
        .ok_or("Rat missing from the canonical Bestiary catalogue")?;
    std::num::NonZeroU32::new(u32::try_from(index)? + 1).ok_or_else(|| "invalid Rat race ID".into())
}

async fn discover_rat(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::{analyser::AnalyserFact, attack::AttackIntentDisposition};
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_character(clients, 0xd2, 1).await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|site| !site.protection_zone())
    })
    .ok_or("P22a has no route outside protection")?;
    walk(&mut client, world, &path).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, RAT.to_owned())
        .await
        .map_err(|reason| format!("P22a Rat placement refused: {reason}"))?;
    let expected = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=P22a creature={RAT} actor={expected:?}"
    ));
    let rat = verdict::indexed_timeout(Duration::from_secs(10), async {
        loop {
            if let Some(rat) = client.world_entities().and_then(|view| view.get(&expected))
                && rat.kind == oteryn_dev_client::EntityKind::Creature
            {
                return Ok::<_, Box<dyn std::error::Error>>(*rat);
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    })
    .await
    .map_err(|_| "P22a fixture Rat was absent from the live spatial stream")??;
    full_e2ef5::approach_melee(&mut client, world, rat.position).await?;
    expect(
        rat.display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            == Some("Rat"),
        "discover-rat-identity",
        rat,
    )?;
    check_events(&mut client)?;
    let attack = client
        .session_mut()
        .attack_target(Some(&rat.entity))
        .await?;
    expect(
        attack.disposition == AttackIntentDisposition::Ok,
        "discover-rat-attack",
        attack,
    )?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let race_ref = rat_race_ref()?;
    let mut credited = false;
    loop {
        for event in client.take_events() {
            let facts = match event {
                SessionEvent::AnalyserFacts(delta) => delta.value,
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    delta.value.into_iter().map(|fact| fact.fact).collect()
                }
                _ => continue,
            };
            for fact in facts {
                if let AnalyserFact::Kill { race } = fact {
                    expect(
                        race == Some(race_ref) && !credited,
                        "discover-rat-exact-credit",
                        race,
                    )?;
                    credited = true;
                }
            }
        }
        let target_is_gone = client
            .world_entities()
            .is_some_and(|entities| entities.get(&rat.entity).is_none());
        if credited
            && target_is_gone
            && client
                .session_mut()
                .combat_state()
                .is_some_and(|combat| !combat.in_fight)
        {
            break;
        }
        expect(
            tokio::time::Instant::now() < deadline,
            "discover-rat-credit-and-combat-expiry",
            credited,
        )?;
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok(())
}

async fn open_rat_detail(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::charm_progression as wire;
    use wire::catalogue::{self, Request};
    let call = async |client: &mut DevClientSession, payload: Vec<u8>| -> TestResult<Vec<u8>> {
        let reply = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
                wire::COMMAND_TYPE_CHARM_PROGRESSION,
                &payload,
            )
            .await?;
        evidence(&format!(
            "P22a Bestiary command_id={} server_sequence={} status={:?}",
            reply.command_id, reply.server_sequence, reply.status
        ));
        expect(
            reply.status == CommandStatus::Accepted,
            "bestiary-reply",
            &reply,
        )?;
        check_events(client)?;
        Ok(reply.payload)
    };
    let result = call(
        client,
        wire::encode_charm_progression_request(&wire::CharmProgressionAction::Query)
            .map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    let progress =
        wire::decode_charm_progression_reply(&result).map_err(|error| format!("{error:?}"))?;
    let race = rat_race_ref()?;
    let expected = [oteryn_protocol_oteryn::bestiary::BestiaryRaceProgress {
        race,
        kill_count: RAT_KILLS,
        kill_thresholds: [10, 100, 250],
    }];
    expect(
        progress.bestiary == expected,
        "unfinished-rat-progress",
        progress.bestiary,
    )?;
    let page = async |client: &mut DevClientSession, payload| -> TestResult<catalogue::Page> {
        let reply = call(client, payload).await?;
        catalogue::decode_page(&reply).map_err(|error| format!("{error:?}").into())
    };
    let mut request = Request {
        after: 0,
        race: 0,
        category: 0,
    };
    let mut creatures = page(
        client,
        catalogue::encode_echo_request(request).map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    let mut cursor = 0;
    loop {
        let charms = page(
            client,
            catalogue::encode_charm_request(cursor).map_err(|error| format!("{error:?}"))?,
        )
        .await?;
        let Some(next) = charms.next else { break };
        expect(next > cursor, "charm-catalogue-cursor", next)?;
        cursor = next;
    }
    let race = u16::try_from(race.get())?;
    while !creatures
        .cards
        .iter()
        .any(|card| card.race == race && card.name == "Rat")
    {
        let next = creatures.next.ok_or("Rat absent from Bestiary catalogue")?;
        expect(next > request.after, "bestiary-catalogue-cursor", next)?;
        request.after = next;
        creatures = page(
            client,
            catalogue::encode_echo_request(request).map_err(|error| format!("{error:?}"))?,
        )
        .await?;
    }
    let request = Request {
        race,
        after: 0,
        category: 0,
    };
    let detail = page(
        client,
        catalogue::encode_tracker_detail_request(request).map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    expect(
        matches!(detail.cards.as_slice(), [card]
            if card.race == race && card.name == "Rat" && card.tracker_key.as_deref() == Some(RAT)),
        "rat-detail-identity",
        detail,
    )
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<Verdict> {
    let directory = std::env::var_os("OTERYN_P22A_CAPTURE_DIR")
        .ok_or("P22a requires a fresh capture directory")?;
    let directory = Path::new(&directory);
    let capture = WireCapture::default();
    let mut capacity_failures = Vec::new();
    let mut manifest = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(directory.join("p22a.sha256"))?;
    write_capture(
        directory,
        &mut manifest,
        "p22a-character.bin",
        &clients.characters[1],
    )?;
    let mut db = PgConnection::connect(clients.url).await?;
    let character = uuid_text(&clients.characters[1]);
    discover_rat(clients).await?;
    committed(&mut db, &character, false).await?;

    let mut client = enter(clients, 0xd1, false, &capture).await?;
    let inventory = client_custody(&client)?;
    let items = custody(&mut db, &character, true).await?;
    expect(!items.is_empty(), "starter-custody", &items)?;
    let capacity_items = custody(&mut db, &character, false).await?;
    let initial_capacity = capacity_baseline(&mut db, &character, &capacity_items).await?;
    let capacity = capacity_assertions(&mut client, initial_capacity)?;
    read(&mut client, "baseline-bestiary", BEST, false).await?;
    read(&mut client, "baseline-bosstiary", BOSS, false).await?;
    open_rat_detail(&mut client).await?;
    call(
        &mut client,
        Exchange {
            step: "add",
            command: BEST,
            request: change(tr::TrackerAction::Add, RAT),
            rat: true,
            refusal: None,
        },
    )
    .await?;
    read(&mut client, "read-after-add", BEST, true).await?;
    read(&mut client, "bosstiary-after-add", BOSS, false).await?;
    call(
        &mut client,
        Exchange {
            step: "unknown-race",
            command: BEST,
            request: change(tr::TrackerAction::Add, UNKNOWN),
            rat: true,
            refusal: Some(tr::TrackerRefusal::UnknownCreature),
        },
    )
    .await?;
    read(&mut client, "bestiary-after-unknown", BEST, true).await?;
    read(&mut client, "bosstiary-after-unknown", BOSS, false).await?;

    leave(&mut client, clients).await?;
    drop(client);
    capacity_failures.extend(save_session(directory, 1, &mut manifest, capture, capacity).await?);
    let capture = WireCapture::default();
    let mut client = enter(clients, 0xd3, true, &capture).await?;
    expect(
        client_custody(&client)? == inventory,
        "relog-inventory",
        &inventory,
    )?;
    expect(
        custody(&mut db, &character, true).await? == items,
        "relog-custody",
        &items,
    )?;
    let capacity = capacity_assertions(&mut client, initial_capacity)?;
    committed(&mut db, &character, true).await?;
    read(&mut client, "relog-with-entry", BEST, true).await?;
    read(&mut client, "relog-bosstiary", BOSS, false).await?;
    call(
        &mut client,
        Exchange {
            step: "remove",
            command: BEST,
            request: change(tr::TrackerAction::Remove, RAT),
            rat: false,
            refusal: None,
        },
    )
    .await?;
    read(&mut client, "bestiary-after-remove", BEST, false).await?;
    read(&mut client, "bosstiary-after-remove", BOSS, false).await?;

    leave(&mut client, clients).await?;
    drop(client);
    capacity_failures.extend(save_session(directory, 2, &mut manifest, capture, capacity).await?);
    let capture = WireCapture::default();
    let mut client = enter(clients, 0xd4, false, &capture).await?;
    expect(
        client_custody(&client)? == inventory,
        "relog-inventory",
        &inventory,
    )?;
    expect(
        custody(&mut db, &character, true).await? == items,
        "relog-custody",
        &items,
    )?;
    let capacity = capacity_assertions(&mut client, initial_capacity)?;
    committed(&mut db, &character, false).await?;
    read(&mut client, "relog-after-remove", BEST, false).await?;
    read(&mut client, "relog-bosstiary-after-remove", BOSS, false).await?;
    leave(&mut client, clients).await?;
    drop(client);
    capacity_failures.extend(save_session(directory, 3, &mut manifest, capture, capacity).await?);
    manifest.sync_all()?;
    evidence(
        "e2e_capture scenario=P22a.client status=CAPTURED evidence=p22a-server-and-command-streams",
    );
    expect(
        capacity_failures.is_empty(),
        "admission-capacity",
        capacity_failures,
    )?;
    let manifest_digest: String = Sha256::digest(std::fs::read(directory.join("p22a.sha256"))?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((
        "CAPTURED",
        format!("exact-trackers-and-committed-relogs;manifest-sha256={manifest_digest}"),
    ))
}

type Verdict = (&'static str, String);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok((status, detail))) => (status, token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=P22a.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

/// One evidence token: no whitespace, bounded length.
fn token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=<>,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .take(240)
        .collect()
}

fn expect(ok: bool, step: &str, observed: impl std::fmt::Debug) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}
