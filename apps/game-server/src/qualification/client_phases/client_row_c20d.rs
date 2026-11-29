//! C20d client replay capture: temple position and restored vitals.

use super::*;
use oteryn_dev_client::SessionEvent;
use oteryn_dev_client::client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_dev_client::native_session::{Admission, qualification_replay};
use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::logout::LogoutResult;
use sha2::{Digest, Sha256};

const THAIS: u32 = 8;
// Global Hit Points: a level-one character starts with 150 HP.
const MAX_HEALTH: u32 = 150;
// Global Portal of Citizenship defines the selected-town behavior. Its map
// marks the portal upstairs; Crystal 201189f8 world.otbm supplies the exact town-8 spawn.
const THAIS_TEMPLE: ActorPosition = ActorPosition {
    x: 32_369,
    y: 32_241,
    floor: 7,
};
const CARDINAL: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];
const POISON_SPIDER: &str = "oteryn:creature.poison_spider";
// Global Poison Spider lists 0–20 physical melee damage.
const MAX_SPIDER_MELEE: u32 = 20;

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    full: bool,
) {
    let started = std::time::Instant::now();
    let row = if full { "C20d.full" } else { "C20d.client" };
    // Budget for the live walk, bounded damage observation and a fresh admission.
    let result = verdict::indexed_timeout(
        Duration::from_secs(450),
        verdict::observe(qualification_replay::capture_inbound(journey(
            clients, world, spawns, full,
        ))),
    )
    .await;
    let result = result.unwrap_or_else(|_| Err("C20d client capture timed out".into()));
    if let Err(error) = &result {
        evidence(&format!("C20D_CLIENT_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario={row} status={} seconds={:.3}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    full: bool,
) -> TestResult {
    let capture_dir =
        std::env::var_os("C20D_CAPTURE_DIR").ok_or("C20d fresh capture directory absent")?;
    let parent = std::path::PathBuf::from(capture_dir);
    if parent.symlink_metadata()?.file_type().is_symlink() {
        return Err("C20d capture parent is a symlink".into());
    }
    let capture_dir = parent.join(if full { "full" } else { "client" });
    std::fs::create_dir(&capture_dir)?;
    let account_env = if full {
        "NODE_BOOT_C20D_FULL_ACCOUNT"
    } else {
        "NODE_BOOT_C20D_ACCOUNT"
    };
    let fixture = character_prep::dedicated_character(clients, account_env).await?;
    let scoped = fixture.clients(clients);
    evidence(&format!(
        "FIXTURE C20D_ACCOUNT character={} account_env={account_env}",
        uuid_text(&scoped.characters[0])
    ));
    let temple = temple_reference(world)?;
    let mut db = sqlx::PgConnection::connect(scoped.url).await?;
    place_hometown(&mut db, &scoped, temple).await?;
    let mut client = connect_character(&scoped, 0xc2, 0).await?;
    let admission_sequence = client.last_server_sequence();
    let initial_items = durable_custody(&mut db, &scoped).await?;
    if !death_receipts(&mut db, &scoped).await?.is_empty() {
        return Err("C20d dedicated character already has a death receipt".into());
    }
    let result: TestResult<_> = async {
        let initial_inventory = client.inventory().cloned().ok_or("C20d admission inventory absent")?;
        let initial_vitals = *client.actor_vitals().ok_or("C20d admission vitals absent")?;
        if initial_vitals.health != MAX_HEALTH || initial_vitals.max_health != MAX_HEALTH
            || initial_vitals.mana != initial_vitals.max_mana
        {
            return Err(format!("C20d expected full admission pools with {MAX_HEALTH} HP: {initial_vitals:?}").into());
        }
        let initial = client.world_spatial().actor_position;
        if initial == temple {
            return Err("C20d initial admission already equals the chosen temple".into());
        }
        let target = approach_spawn(&mut client, world, spawns).await?;
        let encounter = client.world_spatial().actor_position;
        if encounter == temple {
            return Err("C20d lethal encounter reached the temple before death".into());
        }
        stop_attack(client.session_mut()).await?;
        let mut refused = false;
        let mut last_hit = None;
        let mut respawn_sequence = None;
        let mut restored_sequence = None;
        let mut damaged = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
        verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
        loop {
            client.service_liveness(Duration::from_millis(100)).await?;
            for event in client.take_events() {
                reject_collateral(&event)?;
                let location = match &event {
                    SessionEvent::WorldSpatial(delta) => Some((delta.server_sequence, delta.value.actor_position)),
                    SessionEvent::WorldSpatialEntities(delta) => Some((delta.server_sequence, delta.value.actor_position)),
                    _ => None,
                };
                if let Some((sequence, position)) = location {
                    if position == temple {
                        respawn_sequence.get_or_insert(sequence);
                    } else if position != encounter || respawn_sequence.is_some() {
                        return Err(format!("C20d unexpected position at {sequence}: {position:?}").into());
                    }
                }
                match event {
                    SessionEvent::ActorVitals(delta) => {
                        let vitals = delta.value;
                        if vitals.max_health != MAX_HEALTH || vitals.max_mana != initial_vitals.max_mana {
                            return Err(format!("C20d max health changed: {delta:?}").into());
                        }
                        if vitals.health < MAX_HEALTH {
                            if restored_sequence.is_some() {
                                return Err(format!("C20d damage after restoration: {delta:?}").into());
                            }
                            damaged = true;
                        } else if damaged {
                            if vitals.mana != initial_vitals.max_mana {
                                return Err(format!("C20d respawn left mana unrestored: {delta:?}").into());
                            }
                            if restored_sequence.replace(delta.server_sequence).is_some() {
                                return Err(format!("C20d duplicate restored vitals: {delta:?}").into());
                            }
                        }
                    }
                    SessionEvent::AnalyserAttributedFacts(delta) => {
                        for (ordinal, fact) in delta.value.into_iter().enumerate() {
                            if !matches!(fact.fact, AnalyserFact::DamageInput { .. }) {
                                return Err(format!("C20d unexpected analyser fact at {}: {fact:?}", delta.server_sequence).into());
                            }
                            if let AnalyserFact::DamageInput { source, value, .. } = fact.fact {
                                match (fact.attacker, source) {
                                    (Some(attacker), AnalyserDamageSource::Creature(_)) if attacker == target && value.get() <= MAX_SPIDER_MELEE => {
                                        last_hit = Some((value.get(), delta.server_sequence, ordinal));
                                    }
                                    // Periodic creature conditions only expose the source kind.
                                    // Neither this fact nor its damage can prove attacker identity.
                                    (None, AnalyserDamageSource::Creature(None)) => last_hit = None,
                                    _ => return Err(format!("C20d unexpected damage attacker={:?} source={source:?}", fact.attacker).into()),
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if full && !refused && damaged && respawn_sequence.is_none()
                && client.session_mut().combat_state().is_some_and(|state| state.in_fight)
            {
                let outcome = client.session_mut().logout().await?;
                evidence(&format!("C20D_IN_FIGHT_LOGOUT {outcome:?}"));
                if outcome.status != CommandStatus::Rejected
                    || !matches!(outcome.result, Some(LogoutResult::InFight { .. }))
                    || client.inventory() != Some(&initial_inventory)
                    || client.world_spatial().actor_position != encounter
                {
                    return Err(format!("C20d held combat lock did not refuse logout cleanly: {outcome:?}").into());
                }
                let released: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
                     WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3)",
                )
                .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
                .fetch_one(&mut db)
                .await?;
                if released {
                    return Err("C20d refused logout released the live session".into());
                }
                refused = true;
                continue;
            }
            if last_hit.is_some()
                && respawn_sequence.is_some()
                && restored_sequence.is_some()
                && client.world_spatial().actor_position == temple
                && client.actor_vitals().is_some_and(|vitals| {
                    vitals.health == MAX_HEALTH && vitals.max_health == MAX_HEALTH
                })
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "C20d lethal respawn observation expired: last_hit={last_hit:?} position={:?} vitals={:?} respawn_seq={respawn_sequence:?} restore_seq={restored_sequence:?}",
                    client.world_spatial().actor_position,
                    client.actor_vitals(),
                ).into());
            }
        }
        if full && !refused {
            return Err("C20d full journey omitted the asserted in-fight refusal".into());
        }
        let receipts = death_receipts(&mut db, &scoped).await?;
        let [(occurrence, death_cell, respawn_cell, home_world_channel, killer_count, killer, _)] = receipts.as_slice() else {
            return Err("C20d requires exactly one fresh committed death receipt".into());
        };
        if !home_world_channel || death_cell != &position_bytes(encounter) || respawn_cell != &position_bytes(temple) {
            return Err("C20d death receipt does not bind the encounter to the chosen temple".into());
        }
        if *killer_count != 1 || killer.as_deref() != Some(POISON_SPIDER) {
            return Err(format!("C20d death receipt killer differs from Poison Spider: {killer:?}").into());
        }
        let (damage, hit_sequence, hit_ordinal) = last_hit.ok_or("C20d terminal attributed hit absent")?;
        assert_terminal_hit(client.join_snapshot().game_session_id, occurrence, target, damage, hit_sequence, hit_ordinal)?;
        evidence(&format!("C20D_DEATH_RECEIPT id={occurrence} killer={POISON_SPIDER} attributed_attacker={target:?}"));
        if client.inventory() != Some(&initial_inventory) {
            return Err("C20d death changed the dedicated character's inventory".into());
        }
        let restore_sequence = restored_sequence.ok_or("C20d full-HP publication absent")?;
        let respawn_sequence = respawn_sequence.ok_or("C20d temple publication absent")?;
        evidence(&format!("C20D_RESPAWN_PUBLICATION spatial_seq={respawn_sequence} vitals_seq={restore_sequence}"));
        let vitals = *client.actor_vitals().ok_or("C20d respawn vitals absent")?;
        evidence(&format!(
            "C20D_TEMPLE_RESPAWN encounter={encounter:?} temple={temple:?} health={} max_health={}",
            vitals.health, vitals.max_health
        ));
        Ok((temple, encounter, vitals, initial_inventory, target, damage, hit_sequence, hit_ordinal, restore_sequence, respawn_sequence, client.last_server_sequence(), receipts))
    }
    .await;
    let capture = qualification_replay::finish_capture()
        .ok_or("C20d inbound capture missing or exceeded its bound")?;
    let commands = qualification_replay::finish_commands();
    let prior = client.join_snapshot().game_session_id;
    let (
        temple,
        encounter,
        vitals,
        inventory,
        target,
        damage,
        hit_sequence,
        hit_ordinal,
        restore_sequence,
        respawn_sequence,
        sequence,
        receipts,
    ) = result?;
    let (capacity, carried) = committed_capacity(prior)?;
    harness_support::capacity_baseline(
        &capture,
        client.selected_capabilities(),
        capacity,
        carried,
        admission_sequence,
    )
    .await?;
    let expiry = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(expiry, "C20d combat lock expiry");
    while client
        .session_mut()
        .combat_state()
        .ok_or("C20d combat state absent")?
        .in_fight
    {
        check_tail(&mut client, temple, &inventory, capacity)?;
        if tokio::time::Instant::now() >= expiry {
            return Err("C20d combat lock never published expiry".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    harness_support::asserted_logout(&mut client, scoped.url).await?;
    check_tail(&mut client, temple, &inventory, capacity)?;
    assert_saved(&mut db, &scoped, temple, &vitals).await?;
    drop(client);
    qualification_replay::capture_inbound(async {
        let mut fresh = connect_character(&scoped, 0xc2, 0).await?;
        let fresh_admission = fresh.last_server_sequence();
        if fresh.join_snapshot().game_session_id == prior
            || fresh.world_spatial().actor_position != temple
            || fresh.actor_vitals() != Some(&vitals)
            || fresh.inventory().map(relog_items) != Some(relog_items(&inventory))
        {
            return Err(
                "C20d fresh admission did not preserve the temple and restored health".into(),
            );
        }
        assert_saved(&mut db, &scoped, temple, &vitals).await?;
        if death_receipts(&mut db, &scoped).await? != receipts {
            return Err(
                "C20d committed death receipt or killer details changed after relog".into(),
            );
        }
        evidence(&format!(
            "C20D_TEMPLE_RELOG temple={temple:?} health={} max_health={}",
            vitals.health, vitals.max_health
        ));
        if durable_custody(&mut db, &scoped).await? != initial_items {
            return Err("C20d relog changed durable item custody".into());
        }
        let fresh_inventory = fresh
            .inventory()
            .cloned()
            .ok_or("C20d fresh inventory absent")?;
        check_tail(&mut fresh, temple, &fresh_inventory, capacity)?;
        harness_support::asserted_logout(&mut fresh, scoped.url).await?;
        check_tail(&mut fresh, temple, &fresh_inventory, capacity)?;
        let (fresh_capacity, fresh_carried) =
            committed_capacity(fresh.join_snapshot().game_session_id)?;
        if (fresh_capacity, fresh_carried) != (capacity, carried) {
            return Err("C20d committed capacity changed across relog".into());
        }
        let fresh_wire =
            qualification_replay::finish_capture().ok_or("C20d fresh admission capture absent")?;
        harness_support::capacity_baseline(
            &fresh_wire,
            fresh.selected_capabilities(),
            fresh_capacity,
            fresh_carried,
            fresh_admission,
        )
        .await
    })
    .await?;
    let commands = commands
        .filter(|bytes| !bytes.is_empty())
        .ok_or("C20d captured client commands absent")?;
    let commands_path = capture_dir.join("commands.wire");
    let file_name = format!("c20d-{}.wire", uuid_text(prior.as_bytes()));
    let path = capture_dir.join(file_name);
    use std::os::unix::fs::OpenOptionsExt;
    let files = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .clone();
    use std::io::Write;
    files.open(&path)?.write_all(&capture)?;
    files.open(&commands_path)?.write_all(&commands)?;
    let marker = ReplayMarker {
        full,
        character: scoped.characters[0],
        session: *prior.as_bytes(),
        sequence,
        temple: (temple.x, temple.y, temple.floor),
        encounter: (encounter.x, encounter.y, encounter.floor),
        max_health: vitals.max_health,
        attacker: (target.identity, target.generation),
        damage,
        hit_sequence,
        hit_ordinal,
        restore_sequence,
        respawn_sequence,
        digest: Sha256::digest(&capture).into(),
        commands_digest: Sha256::digest(&commands).into(),
    };
    let metadata = serde_json::to_string(&marker)?;
    let (_, test) = concat!(module_path!(), "::replays_live_c20d_temple_respawn")
        .split_once("::")
        .ok_or("C20d replay test path lacks a crate prefix")?;
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(std::env::current_exe()?)
            .args([test, "--exact", "--ignored", "--show-output"])
            .env("C20D_REPLAY_WIRE", &path)
            .env("C20D_REPLAY_COMMANDS", &commands_path)
            .env("C20D_REPLAY_MARKER", metadata)
            .output()
    })
    .await??;
    let mut log = output.stdout;
    log.extend_from_slice(&output.stderr);
    let replay_log = capture_dir.join("replay.log");
    std::fs::write(&replay_log, &log)?;
    let summary = "test result: ok. 1 passed; 0 failed; 0 ignored;";
    let text = String::from_utf8_lossy(&log);
    if !output.status.success()
        || text
            .lines()
            .filter(|line| line.starts_with(summary))
            .count()
            != 1
        || !text
            .lines()
            .any(|line| line == format!("test {test} ... ok"))
    {
        return Err(format!("C20d named replay failed: {text}").into());
    }
    evidence(&format!(
        "C20D_ORIGINAL_REPLAY status=PASS test={test} tests_passed=1 session={} sequence={sequence} capture={} log={}",
        uuid_text(prior.as_bytes()),
        capture_dir.display(),
        replay_log.display()
    ));
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ReplayMarker {
    full: bool,
    character: [u8; 16],
    session: [u8; 16],
    sequence: u64,
    temple: (i32, i32, i16),
    encounter: (i32, i32, i16),
    max_health: u32,
    attacker: ([u8; 16], u64),
    damage: u32,
    hit_sequence: u64,
    hit_ordinal: usize,
    restore_sequence: u64,
    respawn_sequence: u64,
    digest: [u8; 32],
    commands_digest: [u8; 32],
}

#[tokio::test]
#[ignore = "Requires the original C20d capture from the current node-boot invocation"]
async fn replays_live_c20d_temple_respawn() -> TestResult {
    let marker: ReplayMarker = serde_json::from_str(&std::env::var("C20D_REPLAY_MARKER")?)?;
    let capture =
        std::fs::read(std::env::var_os("C20D_REPLAY_WIRE").ok_or("C20d replay wire absent")?)?;
    let digest: [u8; 32] = Sha256::digest(&capture).into();
    if digest != marker.digest {
        return Err("C20d captured frames changed after recording".into());
    }
    let position = |(x, y, floor)| ActorPosition { x, y, floor };
    let commands = std::fs::read(
        std::env::var_os("C20D_REPLAY_COMMANDS").ok_or("C20d replay commands absent")?,
    )?;
    let commands_digest: [u8; 32] = Sha256::digest(&commands).into();
    if commands_digest != marker.commands_digest {
        return Err("C20d client commands changed after recording".into());
    }
    let rendered = harness_support::replay_production_path(
        &capture,
        &commands,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&marker.character)?,
            admission_material: b"c20d-offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(20),
        },
        async |session| {
            replay_controls(session, &commands, marker.full).await?;
            qualification_replay::verify_respawn(
                session,
                crate::foundation::GameSessionId::decode(&marker.session)?,
                marker.sequence,
                position(marker.temple),
                marker.max_health,
                Some(position(marker.encounter)),
                Some(qualification_replay::TerminalHit {
                    attacker: oteryn_dev_client::EntityRef {
                        identity: marker.attacker.0,
                        generation: marker.attacker.1,
                    },
                    damage: marker.damage,
                    server_sequence: marker.hit_sequence,
                    fact_ordinal: marker.hit_ordinal,
                    restore_sequence: marker.restore_sequence,
                    placement_sequence: marker.respawn_sequence,
                }),
            )
            .await
            .map_err(|error| error.to_string())?;
            Ok(oteryn_dev_client::client_ui::spell_action_bar::vitals_text(
                session.actor_vitals(),
            ))
        },
    )
    .await?;
    let hp = format!(
        "HP [██████████] {}/{}",
        marker.max_health, marker.max_health
    );
    if !rendered.starts_with(&hp) {
        return Err(format!("C20d native HUD did not render restored health: {rendered:?}").into());
    }
    evidence(&format!("C20D_NATIVE_HUD {rendered}"));
    Ok(())
}

async fn stop_attack<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
) -> TestResult {
    let result = run_combat(session, &mut Default::default(), CombatCommand::Stop).await?;
    if result != CombatReport::Stop(oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok) {
        return Err(format!("C20d attack clear refused: {result:?}").into());
    }
    Ok(())
}

async fn replay_controls(
    session: &mut harness_support::ReplaySession<'_, '_>,
    mut commands: &[u8],
    full: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, decode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, decode_step_intent,
    };
    let mut cleared = false;
    let mut refused = false;
    while !commands.is_empty() {
        let bytes = oteryn_dev_client::native_session::read_frame(&mut commands).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&bytes)?;
        let command = envelope.client_command(envelope.connection_generation())?;
        if command.command_id != session.next_command_id() {
            return Err(format!("C20d unexpected replay command {command:?}").into());
        }
        match command.command_type {
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT if !cleared => {
                let direction = decode_step_intent(command.payload)
                    .map_err(|error| format!("C20d captured step intent: {error:?}"))?;
                let result = session.step(direction).await?;
                if result.status != CommandStatus::Accepted
                    || result.disposition != StepDisposition::Moved
                {
                    return Err(format!("C20d replay step refused: {result:?}").into());
                }
                session.take_events();
            }
            COMMAND_TYPE_ATTACK_TARGET_INTENT
                if !cleared
                    && decode_attack_target_intent(command.payload)
                        .map_err(|error| format!("C20d captured attack intent: {error:?}"))?
                        .is_none() =>
            {
                stop_attack(session).await?;
                cleared = true;
            }
            oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
                if full && cleared && !refused && command.payload.is_empty() =>
            {
                let outcome = session.logout().await?;
                if outcome.status != CommandStatus::Rejected
                    || !matches!(outcome.result, Some(LogoutResult::InFight { .. }))
                {
                    return Err(format!("C20d replay in-fight logout mismatch: {outcome:?}").into());
                }
                refused = true;
            }
            _ => return Err(format!("C20d unsupported captured control {command:?}").into()),
        }
    }
    if !cleared || refused != full || !session.take_duplicate_outcomes().is_empty() {
        return Err("C20d replay missing original combat control or saw duplicate results".into());
    }
    Ok(())
}

fn assert_terminal_hit(
    session: crate::foundation::GameSessionId,
    occurrence: &str,
    target: oteryn_dev_client::EntityRef,
    damage: u32,
    server_sequence: u64,
    fact_ordinal: usize,
) -> TestResult {
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence, server_damage_oracle};
    use std::io::BufRead;
    let path =
        std::env::var_os("NODE_BOOT_CAST_EVIDENCE_LOG").ok_or("C20d server hit log absent")?;
    let session_text = uuid_text(session.as_bytes());
    let mut hits = Vec::new();
    let mut publications = Vec::new();
    for line in std::io::BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        let (fields, publication) =
            if let Some(fields) = line.strip_prefix("QUALIFICATION_LETHAL_HIT ") {
                (fields, false)
            } else if let Some(fields) = line.strip_prefix("QUALIFICATION_LETHAL_ANALYSER ") {
                (fields, true)
            } else {
                continue;
            };
        let fields: BTreeMap<_, _> = fields
            .split_whitespace()
            .filter_map(|part| part.split_once('='))
            .collect();
        if fields.get("session") != Some(&session_text.as_str())
            || fields.get("occurrence") != Some(&occurrence)
        {
            continue;
        }
        let field = |name: &str| {
            fields
                .get(name)
                .copied()
                .ok_or("malformed C20d lethal hit record")
        };
        evidence(&line);
        if publication {
            publications.push((
                field("server_sequence")?.parse::<u64>()?,
                field("ordinal")?.parse::<usize>()?,
            ));
            continue;
        }
        hits.push((
            oteryn_dev_client::EntityRef {
                identity: crate::node::operator_files::hex_bytes::<16>(
                    &field("attacker")?.replace('-', ""),
                )
                .map_err(|_| "invalid C20d attacker identity")?,
                generation: field("generation")?.parse()?,
            },
            DamageValue::Hp {
                before: field("hp_before")?.parse()?,
                after: field("hp_after")?.parse()?,
            },
        ));
    }
    let ([(attacker, value)], [(published_sequence, published_ordinal)]) =
        (hits.as_slice(), publications.as_slice())
    else {
        return Err(format!(
            "C20d expected one committed hit and one analyser publication for {occurrence}, got {} and {}",
            hits.len(), publications.len()
        ).into());
    };
    if *published_ordinal != fact_ordinal {
        return Err(format!("C20d terminal fact ordinal differs at {published_sequence}: wire={fact_ordinal} server={published_ordinal}").into());
    }
    server_damage_oracle(
        DamageKey {
            target,
            command_id: None,
            server_sequence,
        },
        DamageValue::Hp {
            before: u64::from(damage),
            after: 0,
        },
        &[ServerDamageEvidence {
            key: DamageKey {
                target: *attacker,
                command_id: None,
                server_sequence: *published_sequence,
            },
            value: *value,
        }],
    )
}

async fn assert_saved(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    temple: ActorPosition,
    vitals: &oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> TestResult {
    let saved: (i32, i32, i16, Option<i32>, Option<i32>, i32) = sqlx::query_as(
        "SELECT p.tile_x, p.tile_y, p.tile_floor, p.health, p.mana, h.town_id
         FROM game_character_last_positions p JOIN game_character_home_towns h USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(db)
    .await?;
    let pools = (
        Some(i32::try_from(vitals.health)?),
        Some(i32::try_from(vitals.mana)?),
    );
    // A null pair is the durable encoding of full health and full mana.
    if (saved.0, saved.1, saved.2) != (temple.x, temple.y, temple.floor)
        || u32::try_from(saved.5)? != THAIS
        || ((saved.3, saved.4) != pools
            && !((saved.3, saved.4) == (None, None)
                && vitals.health == vitals.max_health
                && vitals.mana == vitals.max_mana))
    {
        return Err(format!("C20d saved position, hometown or pools differ: {saved:?}").into());
    }
    evidence(&format!(
        "C20D_DURABLE temple={temple:?} pools={pools:?} town={}",
        saved.5
    ));
    Ok(())
}

type DeathReceipt = (String, Vec<u8>, Vec<u8>, bool, i64, Option<String>, String);

async fn death_receipts(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult<Vec<DeathReceipt>> {
    Ok(sqlx::query_as(
        "SELECT d.death_occurrence_id::text, d.death_spatial_position, d.respawn_position,
                d.death_world_id=encode($2,'hex')::uuid AND d.death_channel_id=encode($3,'hex')::uuid,
                k.count, k.final_creature,
                jsonb_build_array(to_jsonb(d), k.details)::text
         FROM game_character_death_receipts d
         CROSS JOIN LATERAL (
             SELECT count(*) AS count,
                    max(creature_key) FILTER (WHERE ordinal=0 AND kind='creature') AS final_creature,
                    jsonb_agg(to_jsonb(k) ORDER BY ordinal) AS details
             FROM game_public_death_killers k WHERE k.death_occurrence_id=d.death_occurrence_id
         ) k
         WHERE d.character_id=encode($1,'hex')::uuid LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .fetch_all(db)
    .await?)
}

fn position_bytes(position: ActorPosition) -> Vec<u8> {
    [
        position.x.to_be_bytes().as_slice(),
        position.y.to_be_bytes().as_slice(),
        position.floor.to_be_bytes().as_slice(),
    ]
    .concat()
}

fn temple_reference(world: &BundleWorld) -> TestResult<ActorPosition> {
    let towns = &world.base().subareas;
    if towns.default_town.is_none() || towns.default_town == Some(THAIS) {
        return Err("C20d fixture requires Thais to differ from the World default".into());
    }
    let default = towns
        .default_town
        .and_then(|id| towns.town(id))
        .and_then(|town| town.temple)
        .ok_or("C20d default temple absent")?;
    let home = towns
        .town(THAIS)
        .and_then(|town| town.temple)
        .ok_or("C20d Thais temple absent")?;
    if home == default {
        return Err("C20d chosen and default town share the same temple cell".into());
    }
    let temple = ActorPosition {
        x: i32::from(home.x),
        y: i32::from(home.y),
        floor: -i16::from(home.floor),
    };
    if temple != THAIS_TEMPLE {
        return Err(
            format!("C20d World does not match the Thais temple reference: {temple:?}").into(),
        );
    }
    Ok(THAIS_TEMPLE)
}

async fn place_hometown(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    temple: ActorPosition,
) -> TestResult {
    // Citizenship is a precondition for death routing. The bundled Thais
    // portal has no citizenship trigger, so set only the hometown selector
    // on the untouched fixture. The game owns the death and both placements.
    let town: i32 = sqlx::query_scalar(
        "INSERT INTO game_character_home_towns (character_id, town_id)
         VALUES (encode($1,'hex')::uuid, $2) RETURNING town_id",
    )
    .bind(clients.characters[0].as_slice())
    .bind(i32::try_from(THAIS)?)
    .fetch_one(db)
    .await?;
    if u32::try_from(town)? != THAIS {
        return Err(format!("C20d fixture committed unexpected hometown {town}").into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT C20D_CHOSEN_HOME character={} town={town} temple={temple:?}",
        uuid_text(&clients.characters[0]),
    ));
    Ok(())
}

async fn approach_spawn(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<oteryn_protocol_oteryn::world_spatial_entities::EntityRef> {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        at.floor == from.floor
            && encounter_tile(world, at)
            && CARDINAL
                .into_iter()
                .filter_map(|direction| destination(world, at, direction))
                .any(|next| next.floor == at.floor && encounter_tile(world, next))
            && !spawns.sources.iter().any(|source| {
                source.floor == at.floor
                    && source
                        .points
                        .iter()
                        .any(|point| at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= 12)
            })
    })
    .ok_or("C20d has no isolated encounter site")?;
    follow_route(client, world, path).await?;
    let origin = client.world_spatial().actor_position;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let target = parse_spawned_entity(&request_spawn(session, POISON_SPIDER.into()).await?)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT C20D_SPAWN key={POISON_SPIDER} entity={target:?} origin={origin:?}"
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        if let Some(creature) = client
            .world_entities()
            .and_then(|entities| entities.get(&target))
        {
            if creature.kind != oteryn_dev_client::EntityKind::Creature
                || creature.position.floor != origin.floor
                || creature
                    .position
                    .x
                    .abs_diff(origin.x)
                    .max(creature.position.y.abs_diff(origin.y))
                    != 1
                || creature
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    != Some("Poison Spider")
            {
                return Err(
                    "C20d spawned entity did not appear as an adjacent Poison Spider".into(),
                );
            }
            evidence(&format!(
                "C20D_ENCOUNTER entity={target:?} player={origin:?} creature={:?}",
                creature.position
            ));
            return Ok(target);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C20d exact spawned creature did not become visible".into());
        }
    }
}

async fn follow_route(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: Vec<StepDirection>,
) -> TestResult {
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("C20d invalid planned step")?;
        harness_support::route_step(client, direction, expected).await?;
        for event in client.take_events() {
            reject_collateral(&event)?;
            if matches!(event, SessionEvent::AnalyserAttributedFacts(_)) {
                return Err(format!(
                    "C20d received damage before the isolated encounter: {event:?}"
                )
                .into());
            }
        }
    }
    Ok(())
}

fn encounter_tile(world: &BundleWorld, at: TilePos) -> bool {
    world.enterable(at)
        && world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| cell.walkable() && !cell.protection_zone())
}

fn relog_items(
    inventory: &oteryn_dev_client::CharacterInventory,
) -> Vec<(u32, u16, u32, u32, u32)> {
    let item = |slot, item: &oteryn_dev_client::ItemEntry| {
        (
            slot,
            item.appearance_id,
            item.item_definition_ref.get(),
            item.count.get(),
            item.sub_type,
        )
    };
    inventory
        .main_backpack
        .iter()
        .map(|entry| item(0, entry))
        .chain(inventory.entries.iter().map(|entry| item(1, entry)))
        .chain(
            inventory
                .equipment
                .iter()
                .map(|entry| item(2 + entry.slot as u32, &entry.item)),
        )
        .collect()
}

async fn durable_custody(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult<Vec<(String, String)>> {
    let rows = sqlx::query_as(
        "WITH RECURSIVE carried(id, location) AS (
             (SELECT item_instance_id, 'backpack'::text FROM game_item_container_slots
              WHERE character_id=encode($1,'hex')::uuid
              UNION ALL SELECT item_instance_id, 'entry:' || parent_item_instance_id::text || ':' || placement_ordinal
              FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
              UNION ALL SELECT item_instance_id, 'equipment:' || slot
              FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid)
             UNION ALL SELECT n.item_instance_id, 'nested:' || n.parent_item_instance_id::text || ':' || n.placement_ordinal
             FROM game_item_nested_entries n JOIN carried p ON n.parent_item_instance_id=p.id
         )
         SELECT c.location, to_jsonb(i)::text
         FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.id
         ORDER BY i.item_instance_id LIMIT 501",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(db)
    .await?;
    if rows.len() > 500 {
        return Err("C20d carried item limit exceeded".into());
    }
    Ok(rows)
}

fn committed_capacity(
    session: crate::foundation::GameSessionId,
) -> TestResult<(InventoryCapacity, u64)> {
    use std::io::BufRead;
    let path =
        std::env::var_os("NODE_BOOT_CAST_EVIDENCE_LOG").ok_or("C20d capacity read log absent")?;
    let prefix = format!(
        "QUALIFICATION_COMMITTED_CAPACITY session={} ",
        uuid_text(session.as_bytes())
    );
    for line in std::io::BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        if let Some(fields) = line.strip_prefix(&prefix) {
            let (capacity, carried) = fields
                .strip_prefix("capacity=")
                .and_then(|fields| fields.split_once(" carried="))
                .ok_or("malformed C20d committed capacity")?;
            let carried = carried.parse()?;
            let capacity = InventoryCapacity::from_carried(capacity.parse()?, carried)
                .ok_or("committed C20d capacity outside wire range")?;
            evidence(&line);
            return Ok((capacity, carried));
        }
    }
    Err(format!("C20d committed capacity absent for {session:?}").into())
}

fn check_tail(
    client: &mut oteryn_dev_client::DevClientSession,
    temple: ActorPosition,
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    capacity: InventoryCapacity,
) -> TestResult {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("C20d duplicate outcomes before logout: {duplicates:?}").into());
    }
    if client.world_spatial().actor_position != temple {
        return Err("C20d left the temple before logout".into());
    }
    if client.inventory() != Some(inventory) {
        return Err("C20d logout changed inventory".into());
    }
    for event in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &event
            && delta.value != capacity
        {
            return Err(format!("C20d unexplained late capacity change: {delta:?}").into());
        }
        let position = match &event {
            SessionEvent::WorldSpatial(delta) => Some(delta.value.actor_position),
            SessionEvent::WorldSpatialEntities(delta) => Some(delta.value.actor_position),
            // The native client also emits a typed map snapshot for the generic domain
            // notification. The respawn can require this window refresh after the spatial delta.
            SessionEvent::WorldMapSnapshot(delta) => Some(delta.value.header.origin),
            SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id
                    != oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW =>
            {
                return Err(format!(
                    "C20d unexpected replacement domain {} at sequence {} through logout",
                    delta.value.domain_id, delta.server_sequence,
                )
                .into());
            }
            _ => None,
        };
        if let Some(position) = position
            && position != temple
        {
            return Err(
                format!("C20d unexpected spatial position through logout: {position:?}").into(),
            );
        }
        reject_collateral(&event)?;
        if matches!(
            event,
            SessionEvent::ActorVitals(_)
                | SessionEvent::AnalyserAttributedFacts(_)
                | SessionEvent::AnalyserFacts(_)
        ) {
            return Err(format!("C20d unexpected late event through logout: {event:?}").into());
        }
    }
    Ok(())
}

fn reject_collateral(event: &SessionEvent) -> TestResult {
    if matches!(
        event,
        SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::NpcConversation(_)
            | SessionEvent::NpcTradeWindow(_)
            | SessionEvent::QuestLog(_)
    ) {
        return Err(format!("C20d unexpected collateral event: {event:?}").into());
    }
    Ok(())
}
