//! C20a client replay capture: query GeneralStats before and after a real lethal PvE encounter.

use super::*;
use harness_support::{
    CapacityAssertions, CapacityChange, DamageKey, DamageValue, ServerDamageEvidence,
    server_damage_oracle,
};
use oteryn_dev_client::client_ui::cyclopedia_character::{
    self as panel, CyclopediaCharacterPanel, Intent, TabExtensions,
};
use oteryn_dev_client::native_session::{Admission, Session, SessionStream, read_frame};
use oteryn_dev_client::{DevClientSession, SessionEvent, WireCapture};
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use sha2::{Digest, Sha256};
use sqlx::Connection;

const CREATURE: &str = "oteryn:creature.dragon";
// Level 6 is within the Global low-level item-loss exemption (D120).
const BEFORE: (u64, u32) = (1500, 6);
// Global: https://tibia.fandom.com/wiki/Death and https://tibia.fandom.com/wiki/Experience_Table
const AFTER: (u64, u32) = (1350, 5);
// Global Formulae: sorcerers gain 10 oz per level. Newhaven starts at 600 oz.
const CAPACITY_BEFORE: u32 = 65_000;
const CAPACITY_AFTER: u32 = 64_000;
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_character as wire};

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(240),
        capture_journey(clients, world, spawns),
    )
    .await
    .map_err(|_| "C20a client capture timed out".into())
    .and_then(|result| result);
    match result {
        Ok(()) => evidence(
            "SEAM_EVIDENCE e2e_all scenario=C20a.client status=CAPTURED evidence=exact-death-loss-and-relog",
        ),
        Err(error) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C20a.client status=FAIL evidence={error}"
        )),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Transcript {
    encounter_session: String,
    relog_session: String,
    character: [u8; 16],
    encounter: (Vec<u8>, Vec<u8>),
    relog: (Vec<u8>, Vec<u8>),
    route: Vec<u8>,
    idle_before_after: (usize, usize),
    idle_before_logout: (usize, usize),
}

async fn stats<S: SessionStream>(session: &mut Session<S>, expected: (u64, u32)) -> TestResult {
    let vocation = session
        .selected_capabilities()
        .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1);
    let mut view = CyclopediaCharacterPanel {
        selected: true,
        limit: 1,
        extensions: TabExtensions {
            vocation,
            death_details: false,
        },
        ..Default::default()
    };
    let request = panel::request(
        &mut view,
        Intent::SelectTab(wire::CharacterTab::GeneralStats),
    )
    .ok_or("C20a stats request unavailable")?;
    let reply = session
        .gated_command(request.capability, request.kind, &request.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err(format!("C20a invalid GeneralStats reply: {reply:?}").into());
    }
    let observed = view.general.ok_or("C20a GeneralStats payload missing")?;
    if (observed.experience, observed.level) != expected {
        return Err(format!("C20a expected {expected:?}, GeneralStats reply={reply:?}").into());
    }
    let cards = panel::overview_cards(&view);
    for (label, value) in [
        ("Experience", expected.0.to_string()),
        ("Level", expected.1.to_string()),
    ] {
        let mut matching = cards.iter().filter(|(name, _)| *name == label);
        if matching.next().map(|(_, value)| value) != Some(&value) || matching.next().is_some() {
            return Err(format!("C20a incorrect rendered {label}: {cards:?}").into());
        }
    }
    Ok(())
}

async fn capture_journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20a capture directory missing")?;
    let directory = Path::new(&directory);
    character_prep::declare_seeded(
        "C20a.client",
        "sorcerer-level-6",
        "earnable XP exceeds the row budget",
    );
    let mut client = connect_world(clients, 0xca).await?;
    let setup_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=C20a.client session={setup_session:?} profile=c20a level=6 xp=1500 vocation=sorcerer"
    ));
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(setup_session.as_bytes()),
        "--profile",
        "c20a".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let encounter_wire = WireCapture::default();
    let mut client =
        connect_character_with_capture(clients, 0xcb, 1, Some(encounter_wire.clone())).await?;
    let session = client.join_snapshot().game_session_id;
    if setup_session == session {
        return Err("C20a preparation reused the original session".into());
    }
    let character = clients.characters[1];
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let custody = durable_collateral(&mut db, &character).await?;
    let carried = global_carried_weight(&custody)?;
    let track_domain = oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG;
    let track = client
        .session_mut()
        .gated_snapshot(track_domain)
        .ok_or("C20a admission quest track snapshot missing")?
        .payload
        .clone();
    let mut capacity = capacity_baseline(&client, CAPACITY_BEFORE, carried)?;
    let mut capacity_change = None;
    stats(client.session_mut(), BEFORE).await?;
    let home = world
        .base()
        .subareas
        .default_town
        .and_then(|id| world.base().subareas.town(id))
        .and_then(|town| town.temple)
        .ok_or("C20a compiled temple missing")?;
    let basis = spatial_basis::current(&mut client)?;
    let temple = ActorPosition {
        x: i32::from(home.x),
        y: i32::from(home.y),
        floor: basis.floor(home.floor),
    };
    let baseline = *client
        .actor_vitals()
        .ok_or("C20a pre-encounter vitals missing")?;
    if baseline.health == 0 || baseline.health != baseline.max_health {
        return Err(format!("C20a fixture did not enter at full health: {baseline:?}").into());
    }
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("C20a admission inventory missing")?;
    audit_events(
        client.take_events(),
        &inventory,
        &mut capacity,
        &mut capacity_change,
    )?;
    capacity.require_publication()?;
    let session_label = uuid_text(session.as_bytes());
    if !spawns.creatures.iter().any(|entry| entry.key == CREATURE) {
        return Err("C20a native Dragon definition missing from the world bundle".into());
    }
    let open = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    };
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        at.floor == from.floor
            && open(at)
            && destination(world, at, StepDirection::North).is_some_and(open)
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .filter(|direction| destination(world, at, *direction).is_some_and(open))
            .count()
                >= 3
    })
    .ok_or("C20a no reachable open encounter staging ground")?;
    let expected = path
        .iter()
        .try_fold(from, |at, direction| destination(world, at, *direction))
        .ok_or("C20a route does not reach its encounter site")?;
    let mut at = from;
    let plan = path.iter().map(|direction| *direction as u8).collect();
    for direction in path {
        let landing = destination(world, at, direction).ok_or("C20a route step has no landing")?;
        harness_support::route_step(&mut client, direction, landing).await?;
        at = landing;
    }
    let encounter_idle_start = encounter_wire.inbound_len()?;
    let encounter = client.world_spatial().actor_position;
    if tile(encounter)? != expected || encounter == temple {
        return Err(format!(
            "C20a wrong encounter position: {encounter:?}, expected={expected:?}, temple={temple:?}"
        )
        .into());
    }
    if !client
        .actor_vitals()
        .is_some_and(|vitals| vitals.health == baseline.health)
    {
        return Err("C20a incoming damage before the controlled encounter".into());
    }
    audit_events(
        client.take_events(),
        &inventory,
        &mut capacity,
        &mut capacity_change,
    )?;
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("C20a live attacker attribution capability missing".into());
    }
    let placement = ActorPosition {
        y: encounter
            .y
            .checked_sub(1)
            .ok_or("C20a north placement overflow")?,
        ..encounter
    };
    if client
        .world_entities()
        .is_some_and(|entries| entries.iter().any(|entry| entry.position == placement))
    {
        return Err(format!("C20a planned placement occupied: {placement:?}").into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=C20a.client session={session_label} creature={CREATURE} planned={placement:?}"
    ));
    let answer = request_spawn(session_label.clone(), format!("north:{CREATURE}")).await?;
    let actor = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "C20A_ENCOUNTER session={session_label} input=fixture-native-dragon spawn={answer:?} player={encounter:?} temple={temple:?} baseline_health={}",
        baseline.health
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut spawn_visible = false;
    let mut attacker_sequence = None;
    let mut damage_sequence = None;
    let mut hits = Vec::new();
    let mut lethal_receipt = None;
    let mut level_changed = false;
    loop {
        let events = client.take_events();
        for event in events {
            if let SessionEvent::ActorVitals(delta) = &event
                && delta.value.max_health != baseline.max_health
                && !level_changed
            {
                if baseline.max_health.checked_sub(5) != Some(delta.value.max_health)
                    || baseline.max_mana.checked_sub(30) != Some(delta.value.max_mana)
                {
                    return Err(
                        format!("C20a incorrect sorcerer level-loss vitals: {delta:?}").into(),
                    );
                }
                level_changed = true;
            }
            if matches!(&event, SessionEvent::InventoryCapacity(_)) && lethal_receipt.is_none() {
                let &(last_hit_sequence, _) =
                    hits.last().ok_or("C20a capacity changed before damage")?;
                // The match checks the native lethal transition and each preceding wire hit.
                // Passive recovery can increase health between two otherwise exact hits.
                lethal_receipt = Some(verify_native_hits(session, actor, &hits)?);
                capacity_change = Some(CapacityChange::from_level_change(
                    last_hit_sequence,
                    i64::from(CAPACITY_AFTER) - i64::from(CAPACITY_BEFORE),
                ));
            }
            audit_events([&event], &inventory, &mut capacity, &mut capacity_change)?;
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                for entry in delta
                    .value
                    .enter
                    .iter()
                    .filter(|entry| entry.entity == actor)
                {
                    if spawn_visible
                        || entry.kind != oteryn_dev_client::EntityKind::Creature
                        || entry.position != placement
                        || !entry
                            .display_name
                            .is_some_and(|name| name.as_str().is_ok_and(|name| name == "Dragon"))
                    {
                        return Err(format!("C20a wrong native spawn: expected={placement:?} actual={entry:?} sequence={}", delta.server_sequence).into());
                    }
                    spawn_visible = true;
                    evidence(&format!(
                        "C20A_SPAWN_VISIBLE session={session_label} actor={actor:?} server_sequence={}",
                        delta.server_sequence
                    ));
                }
            }
            if let SessionEvent::AnalyserAttributedFacts(ref delta) = event {
                for fact in &delta.value {
                    if let AnalyserFact::DamageInput { value, .. } = fact.fact {
                        if fact.attacker != Some(actor) {
                            return Err(format!("C20a invalid damage attribution: expected={actor:?} fact={fact:?} sequence={}", delta.server_sequence).into());
                        }
                        hits.push((delta.server_sequence, u64::from(value.get())));
                        attacker_sequence = Some(delta.server_sequence);
                        evidence(&format!(
                            "C20A_DAMAGE session={session_label} actor={actor:?} server_sequence={} hit={value}",
                            delta.server_sequence
                        ));
                    }
                    if matches!(fact.fact, AnalyserFact::Dropped(_)) {
                        return Err(format!(
                            "C20a analyser lost damage evidence at {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                }
            }
            if let SessionEvent::ActorVitals(delta) = event
                && delta.value.health < baseline.health
            {
                damage_sequence.get_or_insert(delta.server_sequence);
            }
        }
        let position = client.world_spatial().actor_position;
        if spawn_visible
            && lethal_receipt.is_some()
            && damage_sequence.is_some()
            && level_changed
            && capacity_change.is_none()
            && position == temple
            && client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health > 0 && vitals.health == vitals.max_health)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C20a missing temple respawn: session={session_label} spawn_visible={spawn_visible} attacker_sequence={attacker_sequence:?} first_damage_sequence={damage_sequence:?} hits={hits:?} position={position:?} expected={temple:?}"
            ).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let encounter_idle_end = encounter_wire.inbound_len()?;
    stats(client.session_mut(), AFTER).await?;
    let logout_idle_start = encounter_wire.inbound_len()?;
    let combat_deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(combat_deadline, "c20a-combat-lock");
    while client
        .session_mut()
        .combat_state()
        .ok_or("C20a combat state missing before logout")?
        .in_fight
    {
        if tokio::time::Instant::now() >= combat_deadline {
            return Err("C20a combat lock did not clear at the respawn tile".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        require_no_late_damage(&events)?;
        audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
    }
    let logout_idle_end = encounter_wire.inbound_len()?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let events = client.take_events();
    require_no_late_damage(&events)?;
    audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
    let death_id = verify_native_hits(session, actor, &hits)?;
    if lethal_receipt.as_deref() != Some(death_id.as_str()) {
        return Err("C20a lethal receipt changed through logout".into());
    }
    if !level_changed || capacity_change.is_some() {
        return Err("C20a death capacity transition was not published through logout".into());
    }
    if durable_collateral(&mut db, &character).await? != custody {
        return Err("C20a committed logout changed inventory custody or quest tracking".into());
    }
    drop(client);
    let relog_wire = WireCapture::default();
    let mut fresh =
        connect_character_with_capture(clients, 0xcc, 1, Some(relog_wire.clone())).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session || fresh_session == setup_session {
        return Err("C20a relog did not admit the same character in a fresh session".into());
    }
    if fresh
        .session_mut()
        .gated_snapshot(track_domain)
        .map(|snapshot| &snapshot.payload)
        != Some(&track)
    {
        return Err("C20a fresh-session quest track snapshot differs".into());
    }
    let mut relog_capacity = capacity_baseline(&fresh, CAPACITY_AFTER, carried)?;
    stats(fresh.session_mut(), AFTER).await?;
    let durable: (i64, i64) = sqlx::query_as(
        "SELECT total_experience::bigint, level::bigint FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid
           AND EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
                       WHERE game_session_id=encode($2,'hex')::uuid AND character_id=encode($1,'hex')::uuid)",
    )
    .bind(character.as_slice())
    .bind(fresh_session.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    let receipt: Vec<(
        i64,
        i64,
        i64,
        i64,
        i64,
        Option<String>,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT d.experience_before::bigint,d.level_before::bigint,
                d.experience_after::bigint,d.level_after::bigint,d.experience_lost::bigint,
                k.creature_key,k.name,replace(d.death_occurrence_id::text,'-','')
         FROM game_character_death_receipts d
         LEFT JOIN game_public_death_killers k USING (death_occurrence_id)
         WHERE d.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?;
    if durable != (1350, 5)
        || receipt
            != [(
                1500,
                6,
                1350,
                5,
                150,
                Some(CREATURE.to_owned()),
                Some("Dragon".to_owned()),
                death_id,
            )]
    {
        return Err(format!(
            "C20a wrong committed death result: progression={durable:?} receipt={receipt:?}"
        )
        .into());
    }
    let relog_inventory = fresh
        .inventory()
        .cloned()
        .ok_or("C20a relog inventory missing")?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    audit_events(
        fresh.take_events(),
        &relog_inventory,
        &mut relog_capacity,
        &mut None,
    )?;
    relog_capacity.require_publication()?;
    if relog_inventory != inventory || durable_collateral(&mut db, &character).await? != custody {
        return Err("C20a relog changed inventory custody or quest tracking".into());
    }
    drop(fresh);
    let transcript = Transcript {
        encounter_session: session_label.clone(),
        relog_session: uuid_text(fresh_session.as_bytes()),
        character,
        encounter: encounter_wire.finish().await?,
        relog: relog_wire.finish().await?,
        route: plan,
        idle_before_after: (encounter_idle_start, encounter_idle_end),
        idle_before_logout: (logout_idle_start, logout_idle_end),
    };
    let path = directory.join("c20a-general-stats.json");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    use std::io::Write;
    let bytes = serde_json::to_vec(&transcript)?;
    file.write_all(&bytes)?;
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!(
        "C20A_CAPTURE path={} session={session_label} sha256={digest}",
        path.display()
    ));
    Ok(())
}

fn audit_events<E: std::borrow::Borrow<SessionEvent>>(
    events: impl IntoIterator<Item = E>,
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    capacity: &mut CapacityAssertions,
    capacity_change: &mut Option<CapacityChange>,
) -> TestResult {
    for event in events {
        let event = event.borrow();
        let unexpected = match event {
            SessionEvent::Inventory(delta) => &delta.value != inventory,
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, capacity_change)?;
                false
            }
            SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::QuestLog(_)
            | SessionEvent::CastRoster(_)
            | SessionEvent::ItemEffects(_)
            | SessionEvent::PlayerTrade(_)
            | SessionEvent::NpcTradeWindow(_) => true,
            SessionEvent::GatedSnapshotReplaced(delta) => matches!(
                delta.value.domain_id,
                oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG
                    | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_OPEN_CONTAINER
                    | oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
            ),
            _ => false,
        };
        if unexpected {
            return Err(format!("C20a unexpected collateral event: {event:?}").into());
        }
    }
    Ok(())
}

fn capacity_baseline(
    client: &DevClientSession,
    capacity: u32,
    carried: u64,
) -> TestResult<CapacityAssertions> {
    CapacityAssertions::new(
        client.selected_capabilities(),
        InventoryCapacity::from_carried(u64::from(capacity), carried)
            .ok_or("capacity out of range")?,
        carried,
        client
            .last_server_sequence()
            .checked_add(1)
            .ok_or("capacity sequence overflow")?,
    )
}

fn global_carried_weight(custody: &[(String, String)]) -> TestResult<u64> {
    // Values in centi-ounces from the native Tibia Global Cyclopedia capture and wiki cross-check.
    // docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl
    let mut total = 0_u64;
    for (kind, row) in custody {
        if kind == "track" {
            continue;
        }
        let row: serde_json::Value = serde_json::from_str(row)?;
        let instance = row.get(1).ok_or("C20a missing durable item instance")?;
        let key = instance["definition_production_key"]
            .as_str()
            .ok_or("C20a item definition missing")?;
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,
            Some("2854" | "3003" | "3559") => 1800,
            Some("3031") => 1,
            Some("3355") => 2200,
            Some("3457") => 3500,
            Some("3552") => 900,
            Some("3561") => 2400,
            Some("3578") => 520,
            Some("21348") => 1500,
            Some("21351") => 210,
            Some("21400") => 1400,
            Some("34017") => 500,
            _ => return Err(format!("C20a missing Global unit weight for {key}").into()),
        };
        let quantity = instance["quantity"]
            .as_u64()
            .ok_or("C20a item quantity missing")?;
        total = total
            .checked_add(
                quantity
                    .checked_mul(weight)
                    .ok_or("C20a item weight overflow")?,
            )
            .ok_or("C20a carried weight overflow")?;
    }
    Ok(total)
}

async fn durable_collateral(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE owner AS (SELECT encode($1,'hex')::uuid AS character_id),
          placements(item, kind, placement) AS (
            SELECT item_instance_id, 'backpack', to_jsonb(s) FROM game_item_container_slots s JOIN owner USING (character_id)
            UNION ALL
            SELECT item_instance_id, 'equipment', to_jsonb(s) FROM game_character_equipment_slots s JOIN owner USING (character_id)
            UNION ALL
            SELECT item_instance_id, 'entry', to_jsonb(s) FROM game_item_container_entries s JOIN owner USING (character_id)
            UNION
            SELECT n.item_instance_id, 'nested', to_jsonb(n)
              FROM game_item_nested_entries n JOIN placements p ON n.parent_item_instance_id=p.item
          )
          SELECT kind, jsonb_build_array(placement,to_jsonb(i))::text FROM placements JOIN game_item_instances i ON i.item_instance_id=item
          UNION ALL
          SELECT 'track', to_jsonb(t)::text FROM game_character_quest_tracks t JOIN owner USING (character_id)
          ORDER BY 1,2",
    )
    .bind(character.as_slice())
    .fetch_all(db)
    .await?)
}

fn require_no_late_damage(events: &[SessionEvent]) -> TestResult {
    for event in events {
        if let SessionEvent::AnalyserAttributedFacts(delta) = event
            && delta.value.iter().any(|fact| {
                matches!(
                    fact.fact,
                    AnalyserFact::DamageInput { .. } | AnalyserFact::Dropped(_)
                )
            })
        {
            return Err(
                format!("C20a unexpected damage publication after respawn: {delta:?}").into(),
            );
        }
    }
    Ok(())
}

fn verify_native_hits(
    session: oteryn_protocol_oteryn::GameSessionId,
    attacker: oteryn_dev_client::EntityRef,
    hits: &[(u64, u64)],
) -> TestResult<String> {
    let log = std::fs::read_to_string(
        std::env::var_os("NODE_BOOT_CAST_EVIDENCE_LOG").ok_or("missing native damage log")?,
    )?;
    let session = uuid_text(session.as_bytes()).replace('-', "");
    let expected_identity: String = attacker
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut evidence = Vec::new();
    let mut prior_revision = 0;
    let mut prior_timestamp = 0;
    let mut death_id = None;
    for line in log
        .lines()
        .filter_map(|line| line.strip_prefix("QUAL_NATIVE_DAMAGE "))
    {
        let parts: Vec<_> = line.split_whitespace().collect();
        if parts.first() != Some(&session.as_str()) {
            continue;
        }
        let [
            _,
            identity,
            generation,
            before,
            after,
            revision,
            timestamp,
            death,
        ] = parts.as_slice()
        else {
            return Err(format!("malformed C20a native damage receipt: {line}").into());
        };
        let before: u64 = before.parse()?;
        let after: u64 = after.parse()?;
        let revision: u64 = revision.parse()?;
        let timestamp: u128 = timestamp.parse()?;
        if *identity != expected_identity
            || generation.parse::<u64>()? != attacker.generation
            || revision <= prior_revision
            || timestamp < prior_timestamp
            || death_id.is_some()
            || (*death == "-") != (after != 0)
        {
            return Err(format!("unexpected C20a native damage receipt: {line}").into());
        }
        prior_revision = revision;
        prior_timestamp = timestamp;
        if *death != "-" {
            death_id = Some((*death).to_owned());
        }
        let amount = before
            .checked_sub(after)
            .filter(|amount| *amount > 0)
            .ok_or("invalid native HP transition")?;
        let ordinal = evidence.len() + 1;
        evidence.push(ServerDamageEvidence {
            key: DamageKey::Native { attacker, ordinal },
            value: DamageValue::Hit(amount),
        });
        super::evidence(&format!(
            "C20A_NATIVE_RECEIPT session={session} ordinal={ordinal} {line}"
        ));
    }
    if hits.len() != evidence.len() {
        return Err(format!(
            "C20a wire hits={}, native receipts={}",
            hits.len(),
            evidence.len()
        )
        .into());
    }
    for (offset, &(_, amount)) in hits.iter().enumerate() {
        server_damage_oracle(
            DamageKey::Native {
                attacker,
                ordinal: offset + 1,
            },
            DamageValue::Hit(amount),
            &evidence,
        )?;
    }
    death_id.ok_or_else(|| "C20a exact attacker has no lethal receipt".into())
}

#[test]
fn e2e_c20a_replays_death_experience_payloads() -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20a capture required")?;
    let file = std::fs::File::open(Path::new(&directory).join("c20a-general-stats.json"))?;
    let transcript: Transcript = serde_json::from_reader(file)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(replay(transcript))
}

async fn replay(transcript: Transcript) -> TestResult {
    if transcript.encounter_session == transcript.relog_session {
        return Err("C20a replay requires separate encounter and relog admissions".into());
    }
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: oteryn_protocol_oteryn::CharacterId::decode(&transcript.character)?,
        admission_material: b"offline-replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(20),
    };
    harness_support::replay_production_path(
        &transcript.encounter.0,
        &transcript.encounter.1,
        admission,
        async |session| {
            if uuid_text(session.join_snapshot().game_session_id.as_bytes())
                != transcript.encounter_session
            {
                return Err("C20a encounter capture session mismatch".into());
            }
            stats(session, BEFORE).await?;
            for direction in transcript.route {
                let direction = [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                    StepDirection::NorthEast,
                    StepDirection::SouthEast,
                    StepDirection::SouthWest,
                    StepDirection::NorthWest,
                ]
                .get(usize::from(
                    direction.checked_sub(1).ok_or("invalid captured step")?,
                ))
                .copied()
                .ok_or("invalid captured step")?;
                let reply = session.step(direction).await?;
                if reply.status != CommandStatus::Accepted
                    || reply.disposition != StepDisposition::Moved
                {
                    return Err(format!("C20a replay step failed: {reply:?}").into());
                }
                session.take_events();
            }
            replay_idle(
                session,
                &transcript.encounter.0,
                transcript.idle_before_after,
            )
            .await?;
            stats(session, AFTER).await?;
            replay_idle(
                session,
                &transcript.encounter.0,
                transcript.idle_before_logout,
            )
            .await?;
            replay_logout(session).await
        },
    )
    .await?;
    harness_support::replay_production_path(
        &transcript.relog.0,
        &transcript.relog.1,
        admission,
        async |session| {
            if uuid_text(session.join_snapshot().game_session_id.as_bytes())
                != transcript.relog_session
            {
                return Err("C20a relog capture session mismatch".into());
            }
            stats(session, AFTER).await?;
            replay_logout(session).await
        },
    )
    .await
}

async fn replay_idle<S: SessionStream>(
    session: &mut Session<S>,
    incoming: &[u8],
    (start, end): (usize, usize),
) -> TestResult {
    let mut idle = incoming
        .get(start..end)
        .ok_or("invalid C20a idle capture span")?;
    while !idle.is_empty() {
        read_frame(&mut idle).await?;
        session.service_idle_frame().await?;
        session.take_events();
    }
    Ok(())
}

async fn replay_logout<S: SessionStream>(session: &mut Session<S>) -> TestResult {
    let reply = session.logout().await?;
    session.drain_through_logout(reply).await?;
    Ok(())
}
