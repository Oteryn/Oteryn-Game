//! W06. Crystal 201189f8 supplies the Echo portal timing, raid and first-species reward.
use super::*;
use harness_support::{drain_through_logout, exact_visible_actor};
use oteryn_dev_client::native_session::{Session, SessionStream};
use oteryn_gameplay_domain::domain::echo_warden::{
    EchoRaidPlan, PORTAL_DELAY_MS, PORTAL_ITEM_ID, WARDEN_ADDS_MIN, first_species_charm_points,
};
use oteryn_protocol_oteryn::{
    attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes},
    charm_progression::{
        self as charm, CharmProgressionAction, CharmProgressionOutcome, catalogue,
    },
    world_map::{MapDefinition, MapOrigin},
    world_spatial_entities::{EntityKind, EntityRef, WorldSpatialEntity},
};
use std::{num::NonZeroU64, path::PathBuf};

#[path = "full_row_w06/wire.rs"]
mod wire;

const CHARACTER: usize = 1;
const SPECIES: &str = "oteryn:creature.rat";
const NAME: &str = "Rat";
const CORPSE_ITEM: u32 = 5964;
const POINTS: u32 = first_species_charm_points(1);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "portal-entered_raid-cleared_first-species-charm_relog".to_owned(),
        ),
        Ok(Err(error)) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
        Err(_) => ("FAIL", "W06-journey-deadline".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=W06.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64(),
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let head = required("OTERYN_E2E_CAPTURE_HEAD")?;
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let portal = MapDefinition::Item(provisioning::item_reference(
        &index,
        u32::from(PORTAL_ITEM_ID),
    )?);
    let corpse = MapDefinition::Item(provisioning::item_reference(&index, CORPSE_ITEM)?);
    let race = rat_race()?;

    // Level-only qualification. Character creation and its carried items follow the native owners.
    let mut setup = connect_character(clients, 0xe2, CHARACTER).await?;
    request_fixture_control(
        uuid_text(setup.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "w06".to_owned(),
    )
    .await?;
    let open = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && [
                StepDirection::East,
                StepDirection::West,
                StepDirection::North,
                StepDirection::South,
            ]
            .into_iter()
            .all(|dir| {
                destination(world, at, dir).is_some_and(|next| {
                    next.floor == at.floor
                        && world
                            .base()
                            .tile(next.x, next.y, next.floor)
                            .is_some_and(|tile| !tile.protection_zone())
                })
            })
    };
    let approach = route(world, tile(setup.world_spatial().actor_position)?, open)
        .ok_or("W06 open hunt site unreachable")?;
    for direction in approach {
        step(setup.session_mut(), world, direction).await?;
    }
    let site = setup.world_spatial().actor_position;
    let (result, detail, attempts, _) = logout_once(&mut setup).await?;
    if result != Some(LogoutResult::Accepted) || attempts != 1 {
        return Err(format!("W06 setup logout {detail}").into());
    }

    let initial = wire::ObservedWire::default();
    let mut client =
        client_row_i12::connect_for_capture(clients, 0xe3, CHARACTER, wire::CAPABILITIES, |tls| {
            wire::Recorder::new(tls, initial.clone())
        })
        .await?;
    if client.world_spatial().actor_position != site {
        return Err("W06 fresh hunt admission did not restore the hunt position".into());
    }
    let session = client.join_snapshot().game_session_id;
    check_reward(&mut client, race, false, 0).await?;
    if portal_position(&client, portal).is_some() {
        return Err("W06 portal already present before the qualifying kill".into());
    }
    let existing = rat_ids(&client);
    let rat = parse_spawned_entity(
        &request_spawn(uuid_text(session.as_bytes()), SPECIES.to_owned()).await?,
    )?;
    wait(
        &mut client,
        "placed Rat",
        Duration::from_secs(10),
        |client| {
            client
                .world_entities()
                .is_some_and(|entries| exact_visible_actor(entries.iter(), rat, NAME).is_ok())
        },
    )
    .await?;
    if client
        .set_fight_modes(&FightModes {
            fight_mode: FightMode::Offensive,
            chase: ChaseMode::Chase,
            ..FightModes::DEFAULT
        })
        .await?
        .disposition
        != AttackIntentDisposition::Ok
    {
        return Err("W06 offensive chase was refused".into());
    }
    let death_position = kill(&mut client, rat, corpse).await?;
    verdict::Harness::global().progress("W06 first Rat dead");

    wait(
        &mut client,
        "portal map item",
        Duration::from_millis(PORTAL_DELAY_MS) + Duration::from_secs(15),
        |client| portal_position(client, portal).is_some(),
    )
    .await?;
    let position = portal_position(&client, portal).ok_or("W06 portal disappeared")?;
    if position != death_position {
        return Err("W06 portal did not appear on the triggering Rat's death tile".into());
    }
    let target = tile(position)?;
    let here = tile(client.world_spatial().actor_position)?;
    let route = route(world, here, |at| at == target).ok_or("W06 portal unreachable")?;
    if route.is_empty() {
        let (away, back) = [
            (StepDirection::East, StepDirection::West),
            (StepDirection::West, StepDirection::East),
            (StepDirection::North, StepDirection::South),
            (StepDirection::South, StepDirection::North),
        ]
        .into_iter()
        .find(|(away, back)| {
            destination(world, here, *away).and_then(|next| destination(world, next, *back))
                == Some(here)
        })
        .ok_or("W06 cannot step off the portal tile")?;
        step(&mut client, world, away).await?;
        step(&mut client, world, back).await?;
    } else {
        for direction in route {
            step(&mut client, world, direction).await?;
        }
    }
    if client.world_spatial().actor_position != position {
        return Err("W06 step did not land on the portal's observed tile".into());
    }
    wait(
        &mut client,
        "portal consumed",
        Duration::from_secs(10),
        |client| portal_position(client, portal).is_none(),
    )
    .await?;

    let count = usize::from(EchoRaidPlan::new(WARDEN_ADDS_MIN)?.spawn_count());
    let raid = |client: &Session<wire::Recorder>| {
        rat_ids(client)
            .into_iter()
            .filter(|id| *id != rat && !existing.contains(id))
            .collect::<Vec<_>>()
    };
    wait(
        &mut client,
        "complete Warden raid",
        Duration::from_secs(15),
        |client| raid(client).len() == count,
    )
    .await?;
    let targets = raid(&client);
    for target in &targets {
        kill(&mut client, *target, corpse).await?;
    }
    if !raid(&client).is_empty() {
        return Err("W06 raid still has live members".into());
    }
    verdict::Harness::global().progress("W06 raid cleared");
    wait(
        &mut client,
        "fight lock released",
        Duration::from_secs(85),
        |client| client.combat_state().is_some_and(|combat| !combat.in_fight),
    )
    .await?;
    let reward_command = client.next_command_id();
    check_reward(&mut client, race, true, POINTS).await?;
    let initial_logout = logout(&mut client, &initial).await?;
    drop(client);

    let relog = wire::ObservedWire::default();
    let mut client =
        client_row_i12::connect_for_capture(clients, 0xe4, CHARACTER, wire::CAPABILITIES, |tls| {
            wire::Recorder::new(tls, relog.clone())
        })
        .await?;
    if client.join_snapshot().game_session_id == session || client.next_command_id() != 1 {
        return Err("W06 relog did not open a fresh GameSession".into());
    }
    check_reward(&mut client, race, true, POINTS).await?;
    verify_first_species_receipt(clients, &targets).await?;
    let relog_logout = logout(&mut client, &relog).await?;
    wire::save(
        &directory,
        &head,
        clients.characters[CHARACTER],
        (&initial, reward_command, initial_logout),
        &relog,
        relog_logout,
    )?;
    Ok(())
}

async fn step<S: SessionStream>(
    client: &mut Session<S>,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let expected =
        destination(world, from, direction).ok_or("W06 missing authored step landing")?;
    let reply = client.step(direction).await?;
    if reply.disposition != StepDisposition::Moved
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!("W06 {direction:?} step refused").into());
    }
    Ok(())
}

async fn wait<S: SessionStream>(
    client: &mut Session<S>,
    stage: &'static str,
    budget: Duration,
    satisfied: impl Fn(&Session<S>) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + budget;
    verdict::Harness::global().bounded_wait(deadline, stage);
    while !satisfied(client) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("W06 deadline: {stage}").into());
        }
        client
            .service_liveness_discarding_events(remaining.min(Duration::from_millis(100)))
            .await?;
    }
    verdict::Harness::global().progress(stage);
    Ok(())
}

fn portal_position<S: SessionStream>(
    client: &Session<S>,
    portal: MapDefinition,
) -> Option<ActorPosition> {
    client
        .world_map_snapshot()?
        .tiles
        .into_iter()
        .find(|tile| tile.items.iter().any(|item| item.definition == portal))
        .map(|tile| tile.position)
}

fn is_rat(entry: &WorldSpatialEntity) -> bool {
    entry.kind == EntityKind::Creature
        && entry
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            == Some(NAME)
}

fn rat_ids<S: SessionStream>(client: &Session<S>) -> Vec<EntityRef> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entries| entries.iter())
        .filter(|entry| is_rat(entry))
        .map(|entry| entry.entity)
        .collect()
}

fn corpses<S: SessionStream>(
    client: &Session<S>,
    corpse: MapDefinition,
) -> Vec<(NonZeroU64, ActorPosition)> {
    client
        .world_map_snapshot()
        .into_iter()
        .flat_map(|map| map.tiles)
        .flat_map(|tile| {
            tile.items
                .into_iter()
                .filter_map(move |item| match (item.definition, item.origin) {
                    (definition, MapOrigin::Handle(handle)) if definition == corpse => {
                        Some((handle, tile.position))
                    }
                    _ => None,
                })
        })
        .collect()
}

async fn kill<S: SessionStream>(
    client: &mut Session<S>,
    target: EntityRef,
    corpse: MapDefinition,
) -> TestResult<ActorPosition> {
    exact_visible_actor(
        client
            .world_entities()
            .ok_or("W06 entity store absent")?
            .iter(),
        target,
        NAME,
    )?;
    let previous = corpses(client, corpse);
    let new_corpse = |client: &Session<S>| {
        corpses(client, corpse)
            .into_iter()
            .find(|(handle, _)| !previous.iter().any(|(old, _)| old == handle))
    };
    if client.attack_target(Some(&target)).await?.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W06 attack refused: {target:?}").into());
    }
    wait(
        client,
        "exact Rat death and new corpse",
        Duration::from_secs(25),
        |client| {
            client
                .world_entities()
                .is_some_and(|entities| entities.get(&target).is_none())
                && new_corpse(client).is_some()
        },
    )
    .await?;
    new_corpse(client)
        .map(|(_, position)| position)
        .ok_or_else(|| "W06 new corpse disappeared".into())
}

async fn check_reward<S: SessionStream>(
    client: &mut Session<S>,
    race: u16,
    completed: bool,
    points: u32,
) -> TestResult {
    let payload = catalogue::encode_echo_request(catalogue::Request {
        after: 0,
        race,
        category: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    let card = client
        .gated_command(
            charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            charm::COMMAND_TYPE_CHARM_PROGRESSION,
            &payload,
        )
        .await?;
    if card.status != CommandStatus::Accepted {
        return Err(format!("W06 Bestiary query refused: {:?}", card.status).into());
    }
    assert_completion_card(&card.payload, race, completed)?;
    let payload = charm::encode_charm_progression_request(&CharmProgressionAction::Query)
        .map_err(|error| format!("{error:?}"))?;
    let response = client
        .gated_command(
            charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            charm::COMMAND_TYPE_CHARM_PROGRESSION,
            &payload,
        )
        .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("W06 Charm query refused: {:?}", response.status).into());
    }
    assert_charm_balance(&response.payload, points)
}

fn assert_completion_card(payload: &[u8], race: u16, completed: bool) -> TestResult {
    let page = catalogue::decode_page(payload).map_err(|error| format!("{error:?}"))?;
    if !matches!(&page.cards[..], [card] if card.race == race && card.name == NAME && card.echo_warden_completed == Some(completed))
    {
        return Err(format!(
            "W06 unexpected Rat completion wanted={completed} got={:?}",
            page.cards
        )
        .into());
    }
    Ok(())
}

fn assert_charm_balance(payload: &[u8], points: u32) -> TestResult {
    let reply =
        charm::decode_charm_progression_reply(payload).map_err(|error| format!("{error:?}"))?;
    if reply.outcome != CharmProgressionOutcome::Query
        || reply.charms.charm_points_available != points
    {
        return Err(format!(
            "W06 Charm balance wanted={points} got={}",
            reply.charms.charm_points_available
        )
        .into());
    }
    Ok(())
}

async fn verify_first_species_receipt(clients: &SeamClients<'_>, raid: &[EntityRef]) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    type Receipt = (String, i16, bool, Vec<u8>, Vec<u8>);
    let rows: Vec<Receipt> = sqlx::query_as(
        "SELECT r.species_key, r.charm_points, k.first_species,
                substring(sha256(convert_to('oteryn:runtime-player-placement:v1','UTF8')
                    || m.death_key) FROM 1 FOR 16),
                substring(m.death_key FROM 45 FOR 8)
         FROM game_character_echo_warden_rewards r
         JOIN game_character_echo_warden_kill_receipts k
           ON k.character_id=r.character_id AND k.occurrence_id=r.first_occurrence_id
         JOIN game_party_kill_xp_members m
           ON m.character_id=r.character_id AND m.reward_occurrence_id=r.first_occurrence_id
         WHERE r.character_id=encode($1,'hex')::uuid ORDER BY r.species_key LIMIT 2",
    )
    .bind(clients.characters[CHARACTER].as_slice())
    .fetch_all(&mut database)
    .await?;
    if !matches!(&rows[..], [(species, points, true, identity, generation)]
        if species == SPECIES && u32::try_from(*points).ok() == Some(POINTS)
            && raid.iter().any(|target| target.identity.as_slice() == identity
                && target.generation.to_be_bytes().as_slice() == generation))
    {
        return Err(
            format!("W06 first-species receipt did not match the defeated raid: {rows:?}").into(),
        );
    }
    Ok(())
}

async fn logout(
    client: &mut Session<wire::Recorder>,
    wire: &wire::ObservedWire,
) -> TestResult<(usize, u64)> {
    let offset = wire::len(wire)?;
    let command = client.next_command_id();
    if client.logout().await?.result != Some(LogoutResult::Accepted) {
        return Err("W06 single logout command was refused".into());
    }
    // All expected publications are already observed. Permit no late inventory or quest deltas.
    drain_through_logout(&mut wire::tail(wire, offset)?.as_slice(), command, &[]).await?;
    Ok((offset, command))
}

fn rat_race() -> TestResult<u16> {
    let races = crate::content::canonical_bestiary_rows(crate::content::ProjectEvidenceLimits {
        max_documents: 5,
        max_document_bytes: 2_500_000,
        max_total_bytes: 8_000_000,
        max_json_depth: 10,
        max_decoded_fields: 65_000,
        max_string_bytes: 1_000_000,
        max_locator_bytes: 128,
        max_locator_segments: 5,
        max_reference_records: 4096,
        max_import_records: 1,
        max_reimport_states: 1,
    })
    .map_err(|error| format!("W06 Bestiary catalogue: {error:?}"))?;
    let index = races
        .iter()
        .position(|(race, _)| race.key() == SPECIES)
        .ok_or("W06 Rat absent from the canonical Bestiary")?;
    Ok(u16::try_from(index + 1)?)
}
