//! W08 full-row journey: Animus Mastery completion and species XP multiplier.
//!
//! Concrete player scenario derived from the W08 audit/matrix row and the named
//! `kill_reward`/Animus owners:
//! The dedicated character starts with a Minotaur Soul Core, a seeded Knight build,
//! and an empty mastery page. The intended gameplay leg earns Minotaur mastery in Soulpit,
//! then checks the exact species after relog and measures its XP bonus.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::animus_mastery as wire;
use std::collections::BTreeSet;

const MINOTAUR: &str = "oteryn:creature.minotaur";

const ACTIONS: &[&str] = &[
    "seeded-prerequisites",
    "initial-query",
    "soulpit-entry",
    "completion-observed",
    "fresh-admission-persistence",
    "advertised-xp-multiplier",
    "species-xp-multiplier",
];

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
    failure: Option<String>,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
            failure: None,
        }
    }

    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!("W08_CHECK {action} PASS observed={observed:?}"));
        } else {
            verdict::record_assertion(action);
            self.failure = Some(format!("duplicate-or-unknown-action:{action}"));
        }
    }

    fn fail(&mut self, step: &'static str, observed: impl std::fmt::Display) {
        verdict::record_assertion(step);
        let message = format!("step={step};observed={observed}");
        evidence(&format!("W08_CHECK {step} FAIL {message}"));
        self.failure.get_or_insert(message);
    }

    fn finish(self) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("W08_GAP {action} assertion-not-completed"));
            }
        }
        let passed = self.failure.is_none() && ACTIONS.iter().all(|a| self.passed.contains(a));
        let suffix = self
            .failure
            .as_deref()
            .map(|failure| format!(" evidence={}", evidence_token(failure)))
            .unwrap_or_default();
        evidence(&format!(
            "e2e_all scenario=W08.full status={} seconds={:.3}{suffix}",
            if passed { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
        ));
    }
}

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:=,".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(660),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => row.fail("journey", error),
        Err(_) => row.fail("journey", "timeout-after-660s"),
    }
    row.finish();
}

async fn command(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ANIMUS_MASTERY_V1,
            wire::COMMAND_TYPE_ANIMUS_MASTERY_QUERY,
            payload,
        )
        .await?)
}

async fn page(client: &mut DevClientSession) -> TestResult<wire::AnimusMasteries> {
    let payload = wire::AnimusPage {
        offset: 0,
        limit: wire::MAX_ANIMUS_PAGE_KEYS,
    }
    .encode()
    .ok_or("W08 valid page did not encode")?;
    let reply = command(client, &payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("valid command-232 reply={reply:?}").into());
    }
    wire::decode_page(&reply.payload)
        .ok_or_else(|| format!("accepted command-232 malformed-page={:?}", reply.payload).into())
}

const ENTRY: TilePos = TilePos {
    x: 32375,
    y: 31158,
    floor: -8,
};

async fn stage(clients: &SeamClients<'_>) -> TestResult {
    wait_character_released(clients, 0).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(ENTRY.x))
    .bind(i32::from(ENTRY.y))
    .bind(-i32::from(ENTRY.floor))
    .execute(&mut db)
    .await?;
    if result.rows_affected() != 1 {
        return Err("W08 staging requires one saved offline world position".into());
    }
    db.close().await?;
    evidence(
        "FIXTURE_PLACEMENT row=W08 placement=(32375,31158,-8) source=authored-soulpit-slot-zero",
    );
    Ok(())
}

fn core_count(client: &DevClientSession, core: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("W08 admitted without inventory")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == core)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

// Item handles are scoped to an admission. Preserve all other inventory
// fields and the ordering of entries when comparing across a handoff.
fn inventory_contents(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    let mut inventory = client.inventory().ok_or("W08 inventory missing")?.clone();
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(inventory.entries.iter_mut())
        .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
    {
        item.handle = std::num::NonZeroU64::MIN;
    }
    Ok(inventory)
}

fn obelisk_result(
    payload: &[u8],
) -> TestResult<(
    oteryn_protocol_oteryn::world_object::UseDisposition,
    Option<oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
)> {
    use oteryn_protocol_oteryn::{refusal_detail, world_object};
    let (body, detail) = refusal_detail::split_refusal_detail(payload)
        .map_err(|error| format!("W08 obelisk refusal detail: {error:?}"))?;
    let disposition = world_object::decode_use_result(body)
        .map_err(|error| format!("W08 obelisk USE result: {error:?}"))?;
    Ok((disposition, detail))
}

async fn instance_assignments(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let snapshot = sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(snapshot ORDER BY instance), '[]'::jsonb)::text
         FROM (
           SELECT a.activity_instance_id AS instance, jsonb_build_object(
             'instance_id', a.activity_instance_id,
             'holder_node', a.holder_node_id,
             'registration_revision', a.holder_registration_revision,
             'assignment_state', a.state,
             'assignment_generation', a.ownership_generation,
             'readiness_generation', g.ownership_generation,
             'ready', g.ready,
             'handoffs', ARRAY(
               SELECT h.handoff_id FROM game_activity_handoff_groups h
               WHERE h.world_id=a.world_id AND h.instance_id=a.activity_instance_id
               ORDER BY h.handoff_id LIMIT 16),
             'sessions', ARRAY(
               SELECT s.game_session_id FROM game_durability_reconnect_sessions s
               WHERE s.runtime_scope_world_id=a.world_id
                 AND s.runtime_scope_instance_id=a.activity_instance_id
               ORDER BY s.game_session_id LIMIT 16)
           ) AS snapshot
           FROM game_runtime_scope_assignments a
           LEFT JOIN game_durability_admission_runtime_guards g
             ON g.scope_key=decode('02','hex') || uuid_send(a.world_id) || uuid_send(a.activity_instance_id)
           WHERE a.world_id=encode($1,'hex')::uuid AND a.scope_kind=3
           ORDER BY a.activity_instance_id LIMIT 16
         ) AS instances",
    )
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?;
    db.close().await?;
    Ok(snapshot)
}

async fn enter_soulpit(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    core: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_gameplay_domain::domain::soulpit;
    use oteryn_protocol_oteryn::world_object::{
        self, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    };

    let obelisk = soulpit::OBELISK_POSITION;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let mut ordinals = Vec::new();
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        if sector.floor == obelisk.floor {
            for tile in sector.tiles {
                if (tile.x, tile.y) == (obelisk.x, obelisk.y) {
                    for (ordinal, item) in
                        tile.items.iter().filter(|item| item.depth == 0).enumerate()
                    {
                        if manifest.palette[item.palette as usize].key == "oteryn:item.tibia.i47367"
                        {
                            ordinals.push(ordinal);
                        }
                    }
                }
            }
        }
        Ok(())
    })?;
    let [ordinal] = ordinals.as_slice() else {
        return Err(format!(
            "W08 expected one authored Soulpit obelisk, found {}",
            ordinals.len()
        )
        .into());
    };
    let world = full_e2ef7::qualification_world(clients)?;
    let mut placement = world.base().digest().to_vec();
    let key = (u64::from(obelisk.x) << 32)
        | (u64::from(obelisk.y) << 16)
        | (u64::from(u8::try_from(-i16::from(obelisk.floor))?) << 8)
        | u64::from(u8::try_from(*ordinal)?);
    placement.extend_from_slice(&key.to_be_bytes());

    let inventory = client.inventory().ok_or("W08 admitted without inventory")?;
    let mut matching = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == core);
    let item = matching
        .next()
        .ok_or("W08 has no issued Soul Core handle")?;
    if item.count.get() != 1 || matching.next().is_some() {
        return Err("W08 expected one Soul Core in one stack".into());
    }
    let handle = item.handle;
    let mut expected_inventory = inventory_contents(client)?;
    expected_inventory
        .entries
        .retain(|entry| entry.item_definition_ref != core);
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("W08 obelisk USE encoding: {error:?}"))?;
    let source = client.join_snapshot().game_session_id;
    let snapshot = instance_assignments(clients).await;
    match snapshot {
        Ok(instances) => evidence(&format!(
            "W08_PRE_USE world={} map_digest={:02x?} source_session={} instances={instances}",
            uuid_text(&clients.world),
            world.base().digest(),
            uuid_text(source.as_bytes()),
        )),
        Err(error) => evidence(&format!("W08_PRE_USE capture_error={error}")),
    }
    let reply = client.session_mut().world_context_use(&payload).await?;
    evidence(&format!(
        "W08_RAW_USE status={:?} command_id={} server_sequence={} payload={:02x?}",
        reply.status, reply.command_id, reply.server_sequence, reply.payload,
    ));
    let result = obelisk_result(&reply.payload);
    if reply.status != CommandStatus::Accepted
        || !matches!(result, Ok((UseDisposition::Committed, None)))
    {
        return Err(format!(
            "W08 obelisk USE status={:?} result={result:?} payload={:02x?}",
            reply.status, reply.payload
        )
        .into());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.join_snapshot().game_session_id == source {
        if tokio::time::Instant::now() >= deadline {
            return Err("W08 obelisk USE did not admit an Instance".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let destination = client.join_snapshot().game_session_id;
    let position = tile(client.world_spatial().actor_position)?;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("W08 Instance scope absent")?;
    if scope.source_session != *source.as_bytes()
        || scope.session != *destination.as_bytes()
        || !matches!(
            scope.scope,
            oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
        )
        || position != soulpit::entry_destination(0)?
    {
        return Err(
            format!("W08 incorrect Soulpit handoff scope={scope:?} position={position:?}").into(),
        );
    }
    if inventory_contents(client)? != expected_inventory {
        return Err("W08 Soulpit entry inventory differs from the exact one-core debit".into());
    }
    Ok(())
}

async fn enable_chase(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::attack::{
        AttackIntentDisposition, ChaseMode, FightMode, FightModes,
    };
    let reply = client
        .session_mut()
        .set_fight_modes(&FightModes {
            fight_mode: FightMode::Offensive,
            chase: ChaseMode::Chase,
            secure: true,
        })
        .await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W08 fight mode refused: {reply:?}").into());
    }
    Ok(())
}

async fn attack_exact(
    client: &mut DevClientSession,
    target: &oteryn_dev_client::EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let reply = client.session_mut().attack_target(Some(target)).await?;
    evidence(&format!("W08_ATTACK target={target:?} reply={reply:?}"));
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W08 exact attack refused: {reply:?}").into());
    }
    Ok(())
}

async fn fight_soulpit(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial_entities::EntityKind;
    let session = client.join_snapshot().game_session_id;
    enable_chase(client).await?;
    let mut attacked = BTreeSet::new();
    let mut current = None;
    // Bound observation by the Global encounter's ten-minute limit.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("W08 Soulpit did not return the surviving fighter".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
        if client.join_snapshot().game_session_id != session {
            if attacked.is_empty() {
                return Err("W08 Soulpit returned before any attack".into());
            }
            evidence(&format!("W08_ARENA_ATTACKED distinct={}", attacked.len()));
            return Ok(());
        }
        let creatures = client
            .world_entities()
            .into_iter()
            .flat_map(|view| view.iter())
            .filter(|entity| entity.kind == EntityKind::Creature);
        if current.as_ref().is_some_and(|target| {
            client
                .world_entities()
                .is_some_and(|view| view.get(target).is_some())
        }) {
            continue;
        }
        let target = creatures
            .filter(|entity| {
                entity
                    .display_name
                    .is_some_and(|name| name.as_str() == Ok("Minotaur"))
                    && !attacked.contains(&(entity.entity.identity, entity.entity.generation))
            })
            .min_by_key(|entity| (entity.entity.identity, entity.entity.generation))
            .map(|entity| entity.entity);
        if let Some(target) = target {
            attack_exact(client, &target).await?;
            attacked.insert((target.identity, target.generation));
            current = Some(target);
        }
    }
}

async fn experience(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_protocol_oteryn::cyclopedia_character as stats;
    let tab = stats::CharacterTab::GeneralStats as u8;
    let reply = client
        .session_mut()
        .gated_command(
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[tab, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.payload.first() != Some(&tab) {
        return Err(format!("W08 GeneralStats refused: {reply:?}").into());
    }
    Ok(u64::from_le_bytes(
        reply
            .payload
            .get(1..9)
            .ok_or("W08 XP missing")?
            .try_into()?,
    ))
}

async fn verify_species_xp(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::world_spatial_entities::EntityKind;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let spawn = request_spawn(session, MINOTAUR.to_owned()).await?;
    let target = parse_spawned_entity(&spawn)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W08 species={MINOTAUR} target={target:?}"
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if client
            .world_entities()
            .and_then(|view| view.get(&target))
            .is_some_and(|entity| {
                entity.kind == EntityKind::Creature
                    && entity
                        .display_name
                        .is_some_and(|name| name.as_str() == Ok("Minotaur"))
            })
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("W08 exact Minotaur never became visible".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    let before = experience(client).await?;
    enable_chase(client).await?;
    attack_exact(client, &target).await?;
    let death = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[0]),
        MINOTAUR,
        target,
        tokio::time::Instant::now() + Duration::from_secs(30),
    )
    .await?;
    // TibiaWiki Minotaur gives 50 base XP. One mastery adds 2%.
    const EXPECTED_XP: u64 = 51;
    let after = experience(client).await?;
    if death.shared
        || death.awards != BTreeMap::from([(clients.characters[0], EXPECTED_XP)])
        || after.checked_sub(before) != Some(EXPECTED_XP)
    {
        return Err(format!(
            "W08 exact kill award differs: receipt={:?}, XP={before}->{after}",
            death.awards
        )
        .into());
    }
    Ok(EXPECTED_XP)
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W08_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut setup = connect_character(clients, 0xc8, 0).await?;
    let setup_session = setup.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(setup_session.as_bytes()),
        "--profile",
        "w08-soulpit".into(),
    )
    .await?;
    evidence("FIXTURE row=W08 profile=w08-soulpit vocation=knight level=100 minotaur_soul_core=1");
    if setup.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("W08 fixture setup logout refused".into());
    }
    drop(setup);
    stage(clients).await?;
    let mut client = connect_character(clients, 0xc9, 0).await?;
    if client.join_snapshot().game_session_id == setup_session {
        return Err("W08 fixture setup reused its admission".into());
    }
    // Global Knight progression: at level 8, 185 HP and 90 MP,
    // then 15 HP and 5 MP per level (TibiaWiki Knight).
    let (max_health, max_mana) = (1565, 550);
    let vitals = client.actor_vitals().ok_or("W08 admitted without vitals")?;
    if (vitals.max_health, vitals.max_mana) != (max_health, max_mana) {
        return Err(format!("W08 seeded Knight vitals differ: {vitals:?}").into());
    }
    let core = provisioning::item_reference(&provisioning::item_index()?, 47402)?;
    let count = core_count(&client, core)?;
    if count != 1 || tile(client.world_spatial().actor_position)? != ENTRY {
        return Err(format!(
            "W08 expected one Minotaur Soul Core and exact entry slot, found count={count}"
        )
        .into());
    }
    row.pass("seeded-prerequisites", (max_health, max_mana, count, ENTRY));
    let before = page(&mut client).await?;
    if before.total != 0 || !before.keys.is_empty() {
        row.fail(
            "initial-query",
            format!("expected empty mastery page, got {before:?}"),
        );
        return Ok(());
    }
    row.pass("initial-query", (&before.total, &before.keys));

    enter_soulpit(clients, &mut client, core).await?;
    row.pass(
        "soulpit-entry",
        "slot-zero Instance admission and one core consumed",
    );

    let instance_session = client.join_snapshot().game_session_id;
    if page(&mut client).await? != before {
        return Err("W08 mastery was awarded before combat".into());
    }
    fight_soulpit(&mut client).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT r.species_key
         FROM game_soulpit_survival_rewards r
         JOIN game_activity_handoff_participants p USING (handoff_id, character_id)
         JOIN game_soulpit_events e USING (handoff_id, occurrence_id)
         WHERE p.character_id=encode($1,'hex')::uuid
           AND p.destination_game_session_id=encode($2,'hex')::uuid
           AND e.terminal AND e.effect ? 'Completed'
         LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(instance_session.as_bytes().as_slice())
    .fetch_all(&mut db)
    .await?;
    db.close().await?;
    if receipts.as_slice() != [MINOTAUR] {
        return Err(format!(
            "W08 missing exact terminal reward for {instance_session:?}: {receipts:?}"
        )
        .into());
    }
    let completed = page(&mut client).await?;
    if completed.total != 1 || completed.keys.as_slice() != [MINOTAUR] {
        row.fail(
            "completion-observed",
            format!("expected player-earned Minotaur mastery, got {completed:?}"),
        );
        return Ok(());
    }
    row.pass("completion-observed", (&completed.total, &completed.keys));

    let mastery_session = client.join_snapshot().game_session_id;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        row.fail("fresh-admission-persistence", "logout-reply-not-accepted");
        return Ok(());
    }
    drop(client);
    let mut fresh = connect_character(clients, 0xca, 0).await?;
    if fresh.join_snapshot().game_session_id == mastery_session {
        row.fail(
            "fresh-admission-persistence",
            "mastery admission was reused",
        );
        return Ok(());
    }
    let durable = page(&mut fresh).await?;
    if durable != completed {
        row.fail(
            "fresh-admission-persistence",
            format!("completed={completed:?},fresh={durable:?}"),
        );
        return Ok(());
    }
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT species_key FROM game_character_animus_masteries
         WHERE character_id=encode($1,'hex')::uuid ORDER BY species_key",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut db)
    .await?;
    if stored.as_slice() != [MINOTAUR] {
        return Err(format!("W08 durable mastery differs: {stored:?}").into());
    }
    if core_count(&fresh, core)? != 0 {
        return Err("W08 consumed Soul Core reappeared after admission".into());
    }
    row.pass(
        "fresh-admission-persistence",
        (&durable.total, &durable.keys),
    );

    let xp_query = wire::AnimusPage {
        offset: 0,
        limit: 1,
    }
    .encode()
    .ok_or("W08 XP query did not encode")?;
    let xp = fresh
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ANIMUS_MASTERY_XP_V1,
            wire::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
            &xp_query,
        )
        .await?;
    // Global Animus Mastery gives a 2% bonus for one mastered species.
    if xp.status != CommandStatus::Accepted
        || wire::decode_xp_page(&xp.payload) != Some((200, durable.clone()))
    {
        return Err(format!("W08 expected one mastery and 200 basis points, got {xp:?}").into());
    }
    row.pass("advertised-xp-multiplier", 200);

    let awarded = verify_species_xp(&mut fresh, clients).await?;
    row.pass("species-xp-multiplier", awarded);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obelisk_result_preserves_negotiated_refusal() -> TestResult {
        use oteryn_protocol_oteryn::refusal_detail::{
            CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, append_refusal_detail,
        };
        use oteryn_protocol_oteryn::world_object::{UseDisposition, encode_use_result};
        let mut rejected = encode_use_result(UseDisposition::Rejected)
            .map_err(|error| format!("encode rejection: {error:?}"))?;
        append_refusal_detail(
            &mut rejected,
            &[CAPABILITY_REFUSAL_DETAIL_V1],
            Some(RefusalDetail::NotPossible),
        );
        assert_eq!(
            obelisk_result(&rejected)?,
            (UseDisposition::Rejected, Some(RefusalDetail::NotPossible)),
        );
        let committed = encode_use_result(UseDisposition::Committed)
            .map_err(|error| format!("encode commit: {error:?}"))?;
        assert_eq!(
            obelisk_result(&committed)?,
            (UseDisposition::Committed, None)
        );
        Ok(())
    }

    #[test]
    fn evidence_is_one_report_token() {
        assert_eq!(evidence_token("reply=[]; need x"), "reply=----need-x");
    }
}
