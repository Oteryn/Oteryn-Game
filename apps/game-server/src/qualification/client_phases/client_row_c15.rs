//! Client replay capture for C15 — hunting stamina drain, recovery, and XP.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};
use std::collections::BTreeSet;

use full_row_c15::{Progress, assert_durable, decode_progress};

pub(super) async fn progress(
    client: &mut DevClientSession,
) -> TestResult<(
    Progress,
    oteryn_dev_client::native_session::GatedCommandResult,
)> {
    use oteryn_dev_client::{client_runtime, client_ui::cyclopedia_character as panel};
    let mut view = panel::CyclopediaCharacterPanel {
        selected: true,
        extensions: panel::TabExtensions {
            vocation: general_stats::selected(client),
            death_details: false,
        },
        ..Default::default()
    };
    let command = panel::request(
        &mut view,
        panel::Intent::SelectTab(client_runtime::cyclopedia_character::CharacterTab::GeneralStats),
    )
    .ok_or("C15 GeneralStats control did not issue a command")?;
    let reply = client_runtime::raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("C15 client GeneralStats refused: {reply:?}").into());
    }
    let value = decode_progress(&reply.payload, general_stats::selected(client))?;
    if !panel::apply_result(&mut view, &reply) {
        return Err("C15 panel failed to apply the correlated reply".into());
    }
    Ok((value, reply))
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let directory = required("E2E_ALL_CAPTURE_DIR")?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&directory).join(name))?;
    file.write_all(bytes)?;
    Ok(())
}

fn capture_stats(
    name: &str,
    reply: &oteryn_dev_client::native_session::GatedCommandResult,
    client: &DevClientSession,
) -> TestResult {
    let vocation_selected = general_stats::selected(client);
    let vocation = reply
        .payload
        .get(42)
        .map_or_else(|| "none".into(), u8::to_string);
    capture(
        &format!("{name}.selection"),
        format!(
            "vocation_selected={}\nvocation_id={vocation}\n",
            u8::from(vocation_selected)
        )
        .as_bytes(),
    )?;
    capture(name, &reply.payload)?;
    capture(
        &format!("{name}.result"),
        format!("{} {} Accepted\n", reply.command_id, reply.server_sequence).as_bytes(),
    )
}

async fn reach_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<(oteryn_dev_client::WorldSpatialEntity, BTreeSet<TilePos>)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let mut spawn_cells = BTreeSet::new();
    let mut rats = Vec::new();
    for source in &metadata.spawns.sources {
        for point in &source.points {
            let cell = TilePos {
                x: point.x,
                y: point.y,
                floor: source.floor,
            };
            spawn_cells.insert(cell);
            if metadata
                .spawns
                .creatures
                .get(point.creature as usize)
                .is_some_and(|creature| creature.key == "oteryn:creature.rat")
            {
                rats.push(cell);
            }
        }
    }
    // Plan the entire walk before sending STEP. A compiled spawn can put a
    // creature on walkable ground, so reserve those cells for their occupants.
    let path = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
                && rats.iter().any(|rat| {
                    rat.floor == at.floor && rat.x.abs_diff(at.x).max(rat.y.abs_diff(at.y)) == 1
                })
        },
        |at| !spawn_cells.contains(&at),
    )
    .ok_or("C15 no route to an unprotected Rat approach outside compiled spawn cells")?;
    let mut landing = tile(client.world_spatial().actor_position)?;
    let mut steps = Vec::with_capacity(path.len());
    for direction in path {
        landing =
            destination(world, landing, direction).ok_or("C15 planned step has no destination")?;
        steps.push((direction, landing));
    }
    let mut adjacent = rats.into_iter().filter(|rat| {
        rat.floor == landing.floor && rat.x.abs_diff(landing.x).max(rat.y.abs_diff(landing.y)) == 1
    });
    let rat_cell = adjacent
        .next()
        .ok_or("C15 planned approach has no Rat spawn")?;
    if adjacent.next().is_some() {
        return Err("C15 planned approach has multiple Rat spawns".into());
    }
    for (direction, expected) in steps {
        harness_support::route_step(client, direction, expected).await?;
        full_row_c15::check_hunt_events(client)?;
        verdict::Harness::global().progress("walk");
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let at = client.world_spatial().actor_position;
        if let Some(rat) = client.world_entities().and_then(|entities| {
            entities.iter().find(|entity| {
                full_row_c15::adjacent_hunt_target(entity, at)
                    && tile(entity.position).ok() == Some(rat_cell)
            })
        }) {
            evidence(&format!(
                "C15_RAT_APPROACH player={at:?} rat={:?}",
                rat.position
            ));
            return Ok((*rat, spawn_cells));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C15 Rat absent at the selected approach tile: {at:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        full_row_c15::check_hunt_events(client)?;
    }
}

async fn require_combat_publication(
    client: &mut DevClientSession,
    after: u64,
    changed_modes: Option<FightModes>,
    matches: impl FnOnce(oteryn_protocol_oteryn::attack::ActorCombatState) -> bool,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::pvp_expert::CAPABILITY_PVP_EXPERT_V1;

    let expert = changed_modes.filter(|_| {
        client
            .selected_capabilities()
            .contains(&CAPABILITY_PVP_EXPERT_V1)
    });
    let next = after
        .checked_add(1)
        .ok_or("C15 combat sequence exhausted")?;
    let combat_sequence = next
        .checked_add(u64::from(expert.is_some()))
        .ok_or("C15 combat sequence exhausted")?;
    full_row_c15::check_hunt_events(client)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut expert_seen = false;
    let mut combat = None;
    while combat.is_none() {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("C15 missing first combat-state publication")?;
        let events = client.wait_for_events(remaining).await?;
        for event in events {
            full_row_c15::check_hunt_event(&event)?;
            match event {
                SessionEvent::ExpertFightModes(delta) if delta.server_sequence >= next => {
                    if expert_seen
                        || delta.server_sequence != next
                        || expert != Some(delta.value.modes)
                    {
                        return Err(format!(
                            "C15 unexpected expert-fight-modes publication: {delta:?}"
                        )
                        .into());
                    }
                    expert_seen = true;
                }
                SessionEvent::ActorCombatState(delta) if delta.server_sequence >= next => {
                    if combat.is_some()
                        || delta.server_sequence != combat_sequence
                        || expert.is_some() != expert_seen
                    {
                        return Err(format!("C15 first combat publication mismatch: expected sequence {combat_sequence}, got {delta:?}").into());
                    }
                    combat = Some(delta);
                }
                _ => {}
            }
        }
    }
    let combat = combat.ok_or("C15 missing first combat-state publication")?;
    if !matches(combat.value) {
        return Err(format!("C15 unexpected combat-state publication: {combat:?}").into());
    }
    Ok(())
}

pub(super) async fn hunt(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let (target, spawn_cells) = reach_rat(client, world).await?;
    // The Global Rat flees at low HP, so hold the same target in chase mode.
    let modes = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    };
    let mode_reply = client.session_mut().set_fight_modes(&modes).await?;
    if mode_reply.status != CommandStatus::Accepted
        || mode_reply.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("C15 offensive chase refused: {mode_reply:?}").into());
    }
    require_combat_publication(
        client,
        mode_reply.result_server_sequence,
        Some(modes),
        |state| state.modes == modes && state.target.is_none(),
    )
    .await?;
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.status != CommandStatus::Accepted || attack.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("C15 client ATTACK refused: {attack:?}").into());
    }
    require_combat_publication(client, attack.result_server_sequence, None, |state| {
        state.modes == modes && state.target == Some(target.entity)
    })
    .await?;
    evidence(&format!("C15_ATTACK target={:?} {attack:?}", target.entity));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        full_row_c15::check_hunt_events(client)?;
        if client
            .world_entities()
            .is_some_and(|entities| entities.get(&target.entity).is_none())
        {
            let cleared = client.session_mut().attack_target(None).await?;
            if cleared.status != CommandStatus::Accepted
                || cleared.disposition != AttackIntentDisposition::Ok
            {
                return Err(format!("C15 clear target refused: {cleared:?}").into());
            }
            if !client
                .session_mut()
                .combat_state()
                .is_some_and(|state| state.in_fight)
            {
                return Err("C15 kill did not publish an active combat lock".into());
            }
            // A respawn can attack the hunter while the combat countdown runs.
            // Walk into protection before waiting for the expiry publication.
            let mut landing = tile(client.world_spatial().actor_position)?;
            let retreat = route_avoiding(
                world,
                landing,
                |at| {
                    world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|cell| cell.protection_zone())
                },
                |at| !spawn_cells.contains(&at),
            )
            .ok_or("C15 no route from the Rat to protection outside compiled spawn cells")?;
            for direction in retreat {
                landing = destination(world, landing, direction)
                    .ok_or("C15 planned retreat step has no destination")?;
                harness_support::route_step(client, direction, landing).await?;
                full_row_c15::check_hunt_events(client)?;
                verdict::Harness::global().progress("retreat");
            }
            evidence(&format!("C15_HUNT_RETREAT position={landing:?}"));
            return Ok(target.entity);
        }
        if tokio::time::Instant::now() >= deadline {
            let latest = client
                .world_entities()
                .and_then(|entities| entities.get(&target.entity))
                .copied();
            let player = client.world_spatial().actor_position;
            let combat = client.session_mut().combat_state().copied();
            return Err(format!("C15 ATTACK timed out: player={player:?} rat={latest:?} combat={combat:?} accepted={attack:?}").into());
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let fixture =
        character_prep::dedicated_character(clients, "NODE_BOOT_C15_CLIENT_ACCOUNT").await?;
    let scope = fixture.clients(clients);
    let clients = &scope;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = full_row_c15::prepare_hunter(clients, 0xc7, "C15.client").await?;
    let first_session = client.join_snapshot().game_session_id;
    character_prep::grant_premium(&client).await?;
    evidence(&format!(
        "FIXTURE row=C15.client premium=true session={first_session:?}"
    ));
    let (before, before_payload) = progress(&mut client).await?;
    let inventory = full_row_c15::inventory_tree(clients).await?;
    capture_stats("c15-before.bin", &before_payload, &client)?;

    let expected = full_row_c15::expected_rat_settlement(before)?;
    let target = hunt(&mut client, world).await?;
    let (after, after_payload) = progress(&mut client).await?;
    if after != expected {
        return Err(
            format!("C15 client kill mismatch: expected={expected:?} after={after:?}").into(),
        );
    }
    capture_stats("c15-after.bin", &after_payload, &client)?;
    full_row_c15::wait_for_combat_expiry(&mut client).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    full_row_c15::check_hunt_events(&mut client)?;
    drop(client);
    assert_durable(clients, after).await?;
    if full_row_c15::inventory_tree(clients).await? != inventory {
        return Err("C15 hunt changed durable carried inventory".into());
    }
    full_row_c15::assert_kill_receipt(clients, target, before, expected).await?;

    let recovery = full_row_c15::recovery_interval(after.stamina);
    verdict::Harness::global()
        .bounded_wait(tokio::time::Instant::now() + recovery, "offline-recovery");
    tokio::time::sleep(recovery).await;
    let mut fresh = connect_character_once(clients, 0xc8, 0).await?;
    if fresh.join_snapshot().game_session_id == first_session {
        return Err("C15 fresh admission reused the previous game session".into());
    }
    let (recovered, recovered_payload) = progress(&mut fresh).await?;
    if recovered.xp != after.xp
        || recovered.level != after.level
        || recovered.stamina != after.stamina + 1
    {
        return Err(
            format!("C15 client recovery mismatch: saved={after:?} fresh={recovered:?}").into(),
        );
    }
    capture_stats("c15-recovered.bin", &recovered_payload, &fresh)?;
    capture(
        "c15-expected.txt",
        format!(
            "{} {} {}\n{} {} {}\n{} {} {}\n",
            before.xp,
            before.level,
            before.stamina,
            expected.xp,
            expected.level,
            expected.stamina,
            expected.xp,
            expected.level,
            expected.stamina + 1
        )
        .as_bytes(),
    )?;
    assert_durable(clients, recovered).await?;
    if full_row_c15::inventory_tree(clients).await? != inventory {
        return Err("C15 readmission changed durable carried inventory".into());
    }
    full_row_c15::assert_recovery_receipt(
        clients,
        first_session,
        fresh.join_snapshot().game_session_id,
        after,
    )
    .await?;
    full_row_c15::assert_kill_receipt(clients, target, before, expected).await?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    full_row_c15::check_hunt_events(&mut fresh)?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(1_800),
        verdict::observe(journey(clients)),
    )
    .await;
    let result = result.unwrap_or_else(|_| Err("C15 client journey deadline".into()));
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C15.client status={}{}",
        if result.is_ok() { "CAPTURED" } else { "FAIL" },
        result
            .as_ref()
            .err()
            .map(|error| format!(" evidence={error}").replace(' ', "_"))
            .unwrap_or_default()
    ));
}
