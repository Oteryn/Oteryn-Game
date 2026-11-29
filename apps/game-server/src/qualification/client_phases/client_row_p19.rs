//! Verify the first visible Forge binding for exact creatures selected by the live Forge population.
use super::*;
use oteryn_dev_client::native_session::AppearanceUpdate;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::appearance::CAPABILITY_FORGE_CREATURE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[derive(serde::Deserialize)]
pub(super) struct MarkedCreature {
    identity: [u8; 16],
    generation: u64,
    x: u16,
    y: u16,
    floor: i8,
    pub(super) stacks: u8,
    pub(super) difficulty: u8,
}

impl MarkedCreature {
    pub(super) fn entity(&self) -> EntityRef {
        EntityRef {
            identity: self.identity,
            generation: self.generation,
        }
    }

    fn tile(&self) -> TilePos {
        TilePos {
            x: self.x,
            y: self.y,
            floor: -self.floor,
        }
    }

    fn in_view(&self, client: &DevClientSession) -> bool {
        client.world_entities().is_some_and(|entities| {
            entities
                .iter()
                .any(|entity| entity.kind == EntityKind::Creature && entity.entity == self.entity())
        })
    }
}

async fn census(client: &DevClientSession) -> TestResult<Vec<MarkedCreature>> {
    census_for_session(uuid_text(client.join_snapshot().game_session_id.as_bytes())).await
}

pub(super) async fn census_for_session(session: String) -> TestResult<Vec<MarkedCreature>> {
    let response = request_fixture_control(session, "--inspect-forge", None).await?;
    serde_json::from_str(&response)
        .map_err(|error| format!("P19 Forge census could not be read: {error}").into())
}

fn log_census(client: &DevClientSession, marked: &[MarkedCreature]) {
    evidence(&format!(
        "DIAGNOSTIC row=P19 forge_marked={} marked_in_view={}",
        marked.len(),
        marked.iter().filter(|mark| mark.in_view(client)).count(),
    ));
    for mark in marked {
        let identity: String = mark
            .identity
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!(
            "DIAGNOSTIC row=P19 forge_id={identity} generation={} position={:?} stacks={} in_view={}",
            mark.generation,
            mark.tile(),
            mark.stacks,
            mark.in_view(client),
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(330),
        verdict::observe(prove(clients, world)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(
            "e2e_all scenario=P19.client status=PASS evidence=first-appearance-influenced-3-and-fiendish-15",
        ),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P19.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P19.client status=FAIL evidence=timeout"),
    }
}

async fn prove(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let capture = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("P19 requires a fresh replay capture directory")?;
    let capture = Path::new(&capture);
    // Global Summon Creature unlocks at level 25; a Rat costs 200 mana.
    const OWNER: usize = 1;
    const FIXTURE_LEVEL: u32 = 100;
    const RAT_MANA: u32 = 200;
    let client = connect_character(clients, 0x19, OWNER).await?;
    evidence("FIXTURE row=P19 profile=sorcerer level=100 starting_items=3276,3003,3457");
    let mut client =
        provisioning::provision_profile_once(client, clients, OWNER, FIXTURE_LEVEL, "sorcerer")
            .await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_FORGE_CREATURE_V1)
    {
        return Err("P19 Forge appearance capability absent".into());
    }
    let start = tile(client.world_spatial().actor_position)?;
    let outside = route(world, start, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    })
    .ok_or("P19 has no route outside the protection zone")?;
    walk_once(&mut client, world, &outside).await?;
    let mana = client
        .actor_vitals()
        .ok_or("P19 summon vitals missing")?
        .mana;
    if mana < RAT_MANA {
        return Err(format!(
            "P19 requires {RAT_MANA} mana for Summon Creature (Rat), observed {mana}"
        )
        .into());
    }
    let existing: Vec<_> = client
        .world_entities()
        .ok_or("P19 pre-summon entity store missing")?
        .iter()
        .map(|entity| entity.entity)
        .collect();
    client.take_events();
    let reply = client
        .chat(&oteryn_dev_client::client_runtime::chat::ChatIntent::Say {
            mode: oteryn_dev_client::client_runtime::chat::ChatSpeechMode::Say,
            text: "utevo res \"rat\"".into(),
        })
        .await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_protocol_oteryn::chat::ChatDisposition::Ok
    {
        return Err(format!("P19 live summon refused: {reply:?}").into());
    }
    let summon = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            for event in client.take_events() {
                if let SessionEvent::WorldSpatialEntities(delta) = event {
                    let mut rats = delta.value.enter.iter().filter(|entity| {
                        entity.kind == EntityKind::Creature
                            && !existing.contains(&entity.entity)
                            && entity
                                .display_name
                                .as_ref()
                                .is_some_and(|name| name.as_str() == Ok("Rat"))
                    });
                    if let Some(rat) = rats.next() {
                        if rats.next().is_some() {
                            return Err("P19 summon enter identity is ambiguous".into());
                        }
                        return TestResult::Ok(rat.entity);
                    }
                }
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| "P19 live summon did not enter the world stream")??;
    evidence(&format!(
        "P19_SUMMON entity={summon:?} command_id={} server_sequence={}",
        reply.command_id, reply.result_server_sequence
    ));
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    use std::io::Write as _;
    writeln!(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(capture.join("p19-session.txt"))?,
        "{session} {} {}",
        reply.command_id,
        reply.result_server_sequence
    )?;
    let before = census(&client).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(35);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "P19 did not observe a new live Forge selection while the summon was present"
                    .into(),
            );
        }
        client.service_liveness(Duration::from_secs(1)).await?;
        if !client
            .world_entities()
            .is_some_and(|entities| entities.get(&summon).is_some())
        {
            return Err(
                format!("P19 owned summon {summon:?} left before population selection").into(),
            );
        }
        let after = census(&client).await?;
        if after.iter().any(|mark| mark.entity() == summon) {
            return Err(
                format!("P19 live Forge population selected owned summon {summon:?}").into(),
            );
        }
        if let Some(selected) = after.iter().find(|mark| {
            before
                .iter()
                .all(|old| old.entity() != mark.entity() || old.stacks != mark.stacks)
        }) {
            evidence(&format!(
                "P19_POPULATION new={:?} stacks={} owned_summon={summon:?}",
                selected.entity(),
                selected.stacks
            ));
            break;
        }
    }
    for (stacks, folder) in [(3, ""), (15, "fiendish")] {
        let marks = census(&client).await?;
        log_census(&client, &marks);
        if marks.iter().any(|mark| mark.entity() == summon) {
            return Err(
                format!("P19 live Forge population selected owned summon {summon:?}").into(),
            );
        }
        let from = tile(client.world_spatial().actor_position)?;
        let (exact, path) = marks
            .iter()
            .filter(|mark| mark.stacks == stacks)
            .filter_map(|mark| {
                let target = mark.tile();
                let path = route(world, from, |at| {
                    at.floor == target.floor
                        && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) == 1
                })?;
                Some((mark.entity(), path))
            })
            .min_by_key(|(_, path)| path.len())
            .ok_or_else(|| {
                format!("P19 live population has no reachable creature with {stacks} stacks")
            })?;
        walk_once(&mut client, world, &path).await?;
        let mut reported_missing = false;
        let first = 'mapping: loop {
            for event in client.take_events() {
                if let SessionEvent::Appearance(delta) = event
                    && let AppearanceUpdate::Mappings(mappings) = delta.value
                    && let Some(binding) = mappings
                        .upserts
                        .iter()
                        .find(|binding| binding.entity == exact)
                {
                    break 'mapping (binding.forge_stacks, delta.server_sequence);
                }
            }
            if !reported_missing {
                let marked = census(&client).await?;
                if marked
                    .iter()
                    .any(|mark| mark.entity() == exact && mark.in_view(&client))
                {
                    log_census(&client, &marked);
                    evidence(&format!(
                        "DIAGNOSTIC row=P19 marked_entity={exact:?} in_view=true mapping_received=false"
                    ));
                    reported_missing = true;
                }
            }
            let tick = Duration::from_secs(1);
            verdict::Harness::global().bounded_wait(
                tokio::time::Instant::now() + tick,
                "forge-appearance-mapping",
            );
            client.service_liveness(tick).await?;
        };
        log_census(&client, &census(&client).await?);
        if first.0 != Some(stacks) {
            return Err(format!(
                "P19 {stacks}-stack creature first wire binding was {:?}",
                first.0
            )
            .into());
        }
        let files = client
            .session_mut()
            .p19_capture_files(exact)
            .ok_or("P19 exact live creature replay capture missing")?;
        let directory = capture.join(folder);
        if !folder.is_empty() {
            std::fs::create_dir(&directory)?;
        }
        for (name, bytes) in files {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join(name))?
                .write_all(&bytes)?;
        }
        evidence(&format!(
            "P19_FORGE entity={exact:?} forge_stacks={stacks} sequence={}",
            first.1
        ));
        let marks = census(&client).await?;
        if marks.iter().any(|mark| mark.entity() == summon) {
            return Err(
                format!("P19 live Forge population selected owned summon {summon:?}").into(),
            );
        }
    }
    let position = client.world_spatial().actor_position;
    let session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x19).await?;
    if fresh.join_snapshot().game_session_id == session
        || fresh.world_spatial().actor_position != position
    {
        return Err("P19 fresh admission did not resume the saved observation position".into());
    }
    logout(&mut fresh).await
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let landing = destination(world, before, direction).ok_or("P19 route landing absent")?;
        let reply = client.step(direction).await?;
        if reply.status != CommandStatus::Accepted || reply.disposition != StepDisposition::Moved {
            let occupant = client.world_entities().and_then(|entities| {
                entities
                    .iter()
                    .find(|entity| {
                        matches!(
                            entity.kind,
                            EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                        ) && tile(entity.position).ok() == Some(landing)
                    })
                    .map(|entity| entity.entity)
            });
            return Err(format!(
                "P19 STEP refused landing={landing:?} occupant={occupant:?}: {reply:?}"
            )
            .into());
        }
        if reply.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != landing
        {
            return Err(format!("P19 STEP missed planned landing {landing:?}: {reply:?}").into());
        }
        verdict::Harness::global().progress("walk");
        client
            .service_liveness(Duration::from_millis(u64::from(reply.step_wait_ms)))
            .await?;
    }
    Ok(())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("P19 logout refused: {reply:?}").into());
    }
    Ok(())
}
