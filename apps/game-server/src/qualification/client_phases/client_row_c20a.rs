//! C20a client replay capture: query GeneralStats before and after a real lethal PvE encounter.

use super::*;
use harness_support::{
    CapacityAssertions, CapacityChange, DamageKey, DamageValue, ServerDamageEvidence,
    server_damage_oracle,
};
use oteryn_dev_client::client_ui::cyclopedia_character::{
    self as panel, CyclopediaCharacterPanel, Intent, TabExtensions,
};
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_dev_client::{DevClientSession, SessionEvent, WireCapture};
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use sha2::{Digest, Sha256};
use sqlx::Connection;

const CREATURE: &str = "oteryn:creature.dragon";
// Level 8 retains the Global item-loss exemption (D120). Both XP values are
// above the Newhaven mainland floor.
const BEFORE: (u64, u32) = (4200, 8);
// Global: https://tibia.fandom.com/wiki/Death and https://tibia.fandom.com/wiki/Experience_Table
const AFTER: (u64, u32) = (3780, 7);
// Global Formulae: sorcerers gain 10 oz per level. Newhaven starts at 600 oz.
const CAPACITY_BEFORE: u32 = 67_000;
const CAPACITY_AFTER: u32 = 66_000;
const BEFORE_MAXIMA: (u32, u32) = (185, 90);
const AFTER_MAXIMA: (u32, u32) = (180, 85);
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
    lethal_vitals_revision: u64,
    idle_before_after: (usize, usize),
    idle_before_logout: (usize, usize),
}

fn stats_panel<S: SessionStream>(session: &Session<S>) -> CyclopediaCharacterPanel {
    let capabilities = session.selected_capabilities();
    CyclopediaCharacterPanel {
        selected: capabilities.contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1),
        extensions: TabExtensions {
            vocation: capabilities.contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1),
            death_details: capabilities.contains(&wire::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1),
        },
        ..Default::default()
    }
}

async fn stats<S: SessionStream>(
    session: &mut Session<S>,
    view: &mut CyclopediaCharacterPanel,
    expected: (u64, u32),
) -> TestResult {
    let request = panel::request(view, Intent::SelectTab(wire::CharacterTab::GeneralStats))
        .ok_or("C20a stats request unavailable")?;
    let reply = session
        .gated_command(request.capability, request.kind, &request.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(view, &reply) {
        return Err(format!(
            "C20a invalid GeneralStats reply at server sequence {}: {reply:?}",
            reply.server_sequence
        )
        .into());
    }
    let observed = view
        .general
        .as_ref()
        .ok_or("C20a GeneralStats payload missing")?;
    if (observed.experience, observed.level) != expected {
        return Err(format!("C20a expected {expected:?}, GeneralStats reply={reply:?}").into());
    }
    let cards = panel::overview_cards(view);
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
        "sorcerer-level-8",
        "earnable XP exceeds the row budget",
    );
    let mut client = connect_world(clients, 0xca).await?;
    let setup_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=C20a.client session={setup_session:?} profile=c20a level=8 xp=4200 vocation=sorcerer"
    ));
    request_fixture_control(
        uuid_text(setup_session.as_bytes()),
        "--profile",
        "c20a".to_owned(),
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
    let mut stats_view = stats_panel(client.session_mut());
    stats(client.session_mut(), &mut stats_view, BEFORE).await?;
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
    // Global Formulae, Rookie row: 5 × (level + 29) HP and 5 × (level + 10) mana.
    require_full_vitals(&baseline, BEFORE_MAXIMA)?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("C20a admission inventory missing")?;
    let events = client.take_events();
    require_quiet_actor(&events, BEFORE_MAXIMA)?;
    audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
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
    let events = client.take_events();
    require_quiet_actor(&events, BEFORE_MAXIMA)?;
    audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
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
    let mut vitals = DeathVitals::default();
    let mut hits = Vec::new();
    let mut lethal_receipt = None;
    loop {
        let events = client.take_events();
        for event in events {
            vitals.observe(&event)?;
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
        }
        let position = client.world_spatial().actor_position;
        if spawn_visible
            && lethal_receipt.is_some()
            && vitals.respawn_revision.is_some()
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
                "C20a missing temple respawn: session={session_label} spawn_visible={spawn_visible} attacker_sequence={attacker_sequence:?} first_damage_sequence={:?} hits={hits:?} position={position:?} expected={temple:?}", vitals.injury_sequence
            ).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let lethal_vitals_revision = lethal_receipt
        .as_ref()
        .ok_or("C20a lethal receipt missing")?
        .vitals_revision;
    vitals.require_committed(lethal_vitals_revision)?;
    let encounter_idle_end = encounter_wire.inbound_len()?;
    stats(client.session_mut(), &mut stats_view, AFTER).await?;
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
        require_quiet_actor(&events, AFTER_MAXIMA)?;
        audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
    }
    let logout_idle_end = encounter_wire.inbound_len()?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let events = client.take_events();
    require_quiet_actor(&events, AFTER_MAXIMA)?;
    audit_events(events, &inventory, &mut capacity, &mut capacity_change)?;
    let committed_death = verify_native_hits(session, actor, &hits)?;
    if lethal_receipt.as_ref() != Some(&committed_death) {
        return Err("C20a lethal receipt changed through logout".into());
    }
    if capacity_change.is_some() {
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
    require_full_vitals(
        fresh.actor_vitals().ok_or("C20a relog vitals missing")?,
        AFTER_MAXIMA,
    )?;
    if fresh.world_spatial().actor_position != temple {
        return Err("C20a fresh admission was not at the respawn temple".into());
    }
    let mut relog_capacity = capacity_baseline(&fresh, CAPACITY_AFTER, carried)?;
    let mut relog_view = stats_panel(fresh.session_mut());
    stats(fresh.session_mut(), &mut relog_view, AFTER).await?;
    // CHAR-VITALS-1 stores full pools on a classed actor as two NULLs.
    // The fresh admission above separately proves the exact reconstructed pools.
    let durable: (i64, i64, i32, i32, i16, Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT total_experience::bigint, level::bigint, tile_x, tile_y, tile_floor, health, mana
         FROM game_character_progression_state
         JOIN game_character_last_positions USING (character_id)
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
    if durable != (3780, 7, temple.x, temple.y, temple.floor, None, None)
        || receipt
            != [(
                4200,
                8,
                3780,
                7,
                420,
                Some(CREATURE.to_owned()),
                Some("Dragon".to_owned()),
                committed_death.occurrence,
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
    let events = fresh.take_events();
    require_quiet_actor(&events, AFTER_MAXIMA)?;
    audit_events(events, &relog_inventory, &mut relog_capacity, &mut None)?;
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
        lethal_vitals_revision,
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
    let digest = capture_digest(&bytes);
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    evidence(&format!(
        "C20A_CAPTURE path={} session={session_label} file_id={}:{} ctime={}:{} sha256={digest}",
        path.display(),
        metadata.dev(),
        metadata.ino(),
        metadata.ctime(),
        metadata.ctime_nsec(),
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

#[derive(Default)]
struct DeathVitals {
    live_revision: u64,
    injury_sequence: Option<u64>,
    respawn_revision: Option<u64>,
}

impl DeathVitals {
    fn observe(&mut self, event: &SessionEvent) -> TestResult {
        if let SessionEvent::ActorVitals(delta) = event {
            let vitals = &delta.value;
            if self.respawn_revision.is_none()
                && (vitals.max_health, vitals.max_mana) == BEFORE_MAXIMA
            {
                if vitals.health > 0 {
                    self.live_revision = delta.new_revision;
                }
                if (1..BEFORE_MAXIMA.0).contains(&vitals.health) {
                    self.injury_sequence.get_or_insert(delta.server_sequence);
                }
            } else {
                require_full_vitals(vitals, AFTER_MAXIMA)?;
                if self.injury_sequence.is_none() {
                    return Err("C20a respawn arrived before a witnessed injury".into());
                }
                self.respawn_revision.get_or_insert(delta.new_revision);
            }
        }
        Ok(())
    }
    fn require_committed(&self, lethal_revision: u64) -> TestResult {
        if self.live_revision > lethal_revision
            || self
                .respawn_revision
                .is_none_or(|revision| revision <= lethal_revision)
        {
            return Err(format!(
                "C20a publication crossed lethal revision {lethal_revision}: old={} respawn={:?}",
                self.live_revision, self.respawn_revision
            )
            .into());
        }
        Ok(())
    }
}

fn require_full_vitals(vitals: &ActorVitals, maxima: (u32, u32)) -> TestResult {
    if (vitals.max_health, vitals.max_mana) != maxima || (vitals.health, vitals.mana) != maxima {
        return Err(format!("C20a incorrect full-health vitals for {maxima:?}: {vitals:?}").into());
    }
    Ok(())
}

#[test]
fn c20a_vitals_reject_missing_injury_and_stale_maxima() -> TestResult {
    use oteryn_dev_client::native_session::AppliedDelta;

    let frame = |sequence, health, (max_health, max_mana)| {
        SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: ActorVitals {
                health,
                max_health,
                mana: max_mana,
                max_mana,
                ..Default::default()
            },
        })
    };
    let respawn = frame(2, AFTER_MAXIMA.0, AFTER_MAXIMA);
    assert!(DeathVitals::default().observe(&respawn).is_err());

    let mut vitals = DeathVitals::default();
    vitals.observe(&frame(1, 71, BEFORE_MAXIMA))?;
    vitals.observe(&respawn)?;
    vitals.require_committed(1)?;
    assert!(
        vitals
            .observe(&frame(3, AFTER_MAXIMA.0, (AFTER_MAXIMA.0, BEFORE_MAXIMA.1)))
            .is_err()
    );
    let stale = frame(3, BEFORE_MAXIMA.0, BEFORE_MAXIMA);
    assert!(require_quiet_actor(std::slice::from_ref(&stale), AFTER_MAXIMA).is_err());
    let mut delayed = DeathVitals::default();
    delayed.observe(&frame(1, 71, BEFORE_MAXIMA))?;
    delayed.observe(&stale)?;
    delayed.observe(&frame(4, AFTER_MAXIMA.0, AFTER_MAXIMA))?;
    assert!(delayed.require_committed(2).is_err());
    Ok(())
}

fn require_quiet_actor(events: &[SessionEvent], maxima: (u32, u32)) -> TestResult {
    for event in events {
        if let Some(delta) = event.actor_vitals() {
            require_full_vitals(&delta.value, maxima)?;
        }
        if let SessionEvent::AnalyserAttributedFacts(delta) = event
            && delta.value.iter().any(|fact| {
                matches!(
                    fact.fact,
                    AnalyserFact::DamageInput { .. } | AnalyserFact::Dropped(_)
                )
            })
        {
            return Err(format!("C20a damage outside the controlled encounter: {delta:?}").into());
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct NativeDeath {
    occurrence: String,
    vitals_revision: u64,
}

fn verify_native_hits(
    session: oteryn_protocol_oteryn::GameSessionId,
    attacker: oteryn_dev_client::EntityRef,
    hits: &[(u64, u64)],
) -> TestResult<NativeDeath> {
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
            death_id = Some(NativeDeath {
                occurrence: (*death).to_owned(),
                vitals_revision: revision,
            });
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

fn capture_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn e2e_c20a_replays_death_experience_payloads() -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20a capture required")?;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let started = std::env::var("C20A_CAPTURE_STARTED_NS")?.parse::<u128>()?;
    let expected_digest = std::env::var("C20A_CAPTURE_SHA256")?;
    let expected_file_id = std::env::var("C20A_CAPTURE_FILE_ID")?;
    let expected_ctime = std::env::var("C20A_CAPTURE_CTIME")?;
    let path = Path::new(&directory).join("c20a-general-stats.json");
    let entry = path.symlink_metadata()?;
    if !entry.is_file() {
        return Err("C20a capture-stale".into());
    }
    let mut file = std::fs::File::open(&path)?;
    let metadata = file.metadata()?;
    let modified = metadata.modified()?.duration_since(std::time::UNIX_EPOCH)?;
    if (entry.dev(), entry.ino()) != (metadata.dev(), metadata.ino())
        || metadata.nlink() != 1
        || modified.as_nanos() <= started
        || metadata.modified()? > std::time::SystemTime::now()
        || format!("{}:{}", metadata.dev(), metadata.ino()) != expected_file_id
        || format!("{}:{}", metadata.ctime(), metadata.ctime_nsec()) != expected_ctime
    {
        return Err("C20a capture-stale".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let after_read = file.metadata()?;
    if (after_read.ctime(), after_read.ctime_nsec()) != (metadata.ctime(), metadata.ctime_nsec())
        || capture_digest(&bytes) != expected_digest
    {
        return Err("C20a capture-altered".into());
    }
    let transcript: Transcript = serde_json::from_slice(&bytes)?;
    if transcript.encounter_session != std::env::var("C20A_CAPTURE_SESSION")? {
        return Err("C20a capture session differs from the live marker".into());
    }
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
        async |session, consumed| {
            if uuid_text(session.join_snapshot().game_session_id.as_bytes())
                != transcript.encounter_session
            {
                return Err("C20a encounter capture session mismatch".into());
            }
            require_full_vitals(
                session
                    .actor_vitals()
                    .ok_or("C20a replay admission vitals missing")?,
                BEFORE_MAXIMA,
            )?;
            let mut view = stats_panel(session);
            stats(session, &mut view, BEFORE).await?;
            require_quiet_actor(&session.take_events(), BEFORE_MAXIMA)?;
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
                require_quiet_actor(&session.take_events(), BEFORE_MAXIMA)?;
            }
            let mut vitals = DeathVitals::default();
            replay_idle(session, consumed, transcript.idle_before_after, &mut vitals).await?;
            vitals.require_committed(transcript.lethal_vitals_revision)?;
            stats(session, &mut view, AFTER).await?;
            require_quiet_actor(&session.take_events(), AFTER_MAXIMA)?;
            replay_idle(
                session,
                consumed,
                transcript.idle_before_logout,
                &mut vitals,
            )
            .await?;
            replay_logout(session).await?;
            require_quiet_actor(&session.take_events(), AFTER_MAXIMA)
        },
    )
    .await?;
    harness_support::replay_production_path(
        &transcript.relog.0,
        &transcript.relog.1,
        admission,
        async |session, _| {
            if uuid_text(session.join_snapshot().game_session_id.as_bytes())
                != transcript.relog_session
            {
                return Err("C20a relog capture session mismatch".into());
            }
            require_full_vitals(
                session
                    .actor_vitals()
                    .ok_or("C20a replay relog vitals missing")?,
                AFTER_MAXIMA,
            )?;
            let mut view = stats_panel(session);
            stats(session, &mut view, AFTER).await?;
            replay_logout(session).await?;
            require_quiet_actor(&session.take_events(), AFTER_MAXIMA)
        },
    )
    .await
}

async fn replay_idle<S: SessionStream>(
    session: &mut Session<S>,
    consumed: &std::cell::Cell<usize>,
    (start, end): (usize, usize),
    vitals: &mut DeathVitals,
) -> TestResult {
    if consumed.get() != start || end < start {
        return Err("C20a idle replay starts at a different capture position".into());
    }
    while consumed.get() < end {
        session.service_idle_frame().await?;
        let events = session.take_events();
        if vitals.respawn_revision.is_some() {
            require_quiet_actor(&events, AFTER_MAXIMA)?;
        }
        for event in &events {
            vitals.observe(event)?;
        }
    }
    if consumed.get() != end {
        return Err("C20a idle replay crossed its capture boundary".into());
    }
    Ok(())
}

async fn replay_logout<S: SessionStream>(session: &mut Session<S>) -> TestResult {
    let reply = session.logout().await?;
    session.drain_through_logout(reply).await?;
    Ok(())
}
