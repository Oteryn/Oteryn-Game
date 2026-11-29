//! W06 live journey and replay for the Echo Warden encounter.
use super::*;
use harness_support::{drain_through_logout, exact_visible_actor};
use oteryn_dev_client::native_session::{GatedCommandResult, Session, SessionStream};
use oteryn_gameplay_domain::domain::echo_warden::{PORTAL_DELAY_MS, PORTAL_ITEM_ID};
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, GameSessionId,
    appearance::Look,
    attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes},
    charm_progression::{
        self as charm, CharmProgressionAction, CharmProgressionOutcome, catalogue,
    },
    item_view::OpenContainer,
    world_map::{MapDefinition, MapOrigin},
    world_object::UseDisposition,
    world_spatial_entities::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity},
};
use std::{num::NonZeroU64, path::PathBuf};

#[path = "full_row_w06/wire.rs"]
mod wire;
#[path = "full_row_w06/witness.rs"]
mod witness;

const CHARACTER: usize = 1;
const SPECIES: &str = "oteryn:creature.rat";
const NAME: &str = "Rat";
const WARDEN_NAME: &str = "Echo Warden";
// Fandom Echo Warden, 2026-07-17: one Basic Imbuement Scroll and one Proficiency Catalyst.
// Scroll IDs: Crystal 201189f8, ondropLoot Echo Warden, lines 10 and 14–24.
// Catalyst source IDs: Lesser, regular and Greater Proficiency Catalyst.
const BASIC_SCROLLS: std::ops::RangeInclusive<u32> = 53751..=53774;
const CATALYSTS: [u32; 3] = [54266, 51588, 51589];
const CORPSE_ITEM: u32 = 5964;
// Crystal 201189f871d23597b82caf88fd611454a2ddefb8 src/io/iobestiary.cpp:429-433.
// Rat has one Bestiary star, so the first Warden kill awards two major Charm Points.
const POINTS: u32 = 2;
const READ_ATTEMPTS: u8 = 3;
// Tibia Global news 8996 defines the formation, empowered damage, and forge dust.
const COMPANIONS: usize = 4;
const EMPOWERED_DAMAGE_PERCENT: u16 = 120;
const WARDEN_FORGE_DUST: u32 = 50;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(async {
            let witnesses = witness::LogWindow::open()?;
            let result = journey(clients).await;
            let witness_result = witnesses.report(result.is_ok());
            result.and(witness_result)
        }),
    )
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
    if required("NODE_BOOT_E2E_ONLY")? != "rows" || required("OTERYN_E2E_ROW_BATCH")? != "295:1" {
        return Err("W06 requires a dedicated W06-only qualification node".into());
    }
    if required("OTERYN_QUALIFICATION_ECHO_PORTAL")? != "1" {
        return Err("W06 forced Echo rolls inactive".into());
    }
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
    evidence("FIXTURE row=W06 profile=w06 vocation=knight level=100");
    evidence(&format!(
        "FIXTURE rng=forced row=W06 portal_roll=1 warden_outcome=forced expected_companions={COMPANIONS} expected_empowered_damage_percent={EMPOWERED_DAMAGE_PERCENT} expected_warden_forge_dust={WARDEN_FORGE_DUST}"
    ));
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
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::appearance::CAPABILITY_FORGE_CREATURE_V1)
    {
        return Err("W06 creature appearance capability absent from admission".into());
    }
    let session = client.join_snapshot().game_session_id;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[CHARACTER];
    let binding = client.world_map_snapshot().ok_or("W06 map absent")?.header;
    let fields = oteryn_protocol_oteryn::world_spatial_entities::EntityFields::selected(
        client.selected_capabilities(),
    );
    verdict::Harness::global().progress("W06 initial progression read");
    check_reward(&mut client, race, false, 0).await?;
    if portal_position(&client, portal).is_some() {
        return Err("W06 portal already present before the qualifying kill".into());
    }
    let existing = creature_ids(&client);
    verdict::Harness::global().progress("W06 trigger Rat spawn");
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
    let placed = client
        .world_entities()
        .and_then(|entries| entries.get(&rat))
        .ok_or("W06 placed Rat missing from the world view")?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W06 rat={rat:?} position={:?}",
        placed.position
    ));
    wait(
        &mut client,
        "trigger appearance",
        Duration::from_secs(5),
        |client| outfit(client, rat).is_some(),
    )
    .await?;
    let trigger_look = outfit(&client, rat).ok_or("W06 trigger outfit absent")?;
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
    let (role, corpse_id) = inspect_actor(session, rat).await?;
    if role != Role::Trigger {
        return Err("W06 trigger Rat already belongs to a raid".into());
    }
    let (trigger, death_position) = kill_and_read(
        &mut client,
        &mut database,
        character,
        rat,
        corpse_id,
        corpse,
        race,
        false,
    )
    .await?;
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
    let portal_step;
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
        portal_step = client.next_command_id();
        step(&mut client, world, back).await?;
    } else {
        let (last, approach) = route.split_last().ok_or("W06 empty portal route")?;
        for direction in approach {
            step(&mut client, world, *direction).await?;
        }
        portal_step = client.next_command_id();
        step(&mut client, world, *last).await?;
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

    let raid = |client: &Session<wire::Recorder>| {
        creature_ids(client)
            .into_iter()
            .filter(|id| *id != rat && !existing.contains(id))
            .collect::<Vec<_>>()
    };
    wait(
        &mut client,
        "complete Warden raid",
        Duration::from_secs(15),
        |client| raid(client).len() > COMPANIONS,
    )
    .await?;
    let mut companions = Vec::new();
    let mut warden = None;
    for id in raid(&client) {
        let entry = client
            .world_entities()
            .and_then(|entries| entries.get(&id))
            .ok_or("W06 raid member disappeared")?;
        let name = actor_name(entry).ok_or("W06 raid member name missing from wire")?;
        let (role, corpse_id) = inspect_actor(session, id).await?;
        match name {
            NAME if role == Role::Companion => companions.push((id, corpse_id)),
            WARDEN_NAME if warden.is_none() => warden = Some((id, corpse_id)),
            _ => return Err(format!("W06 unexpected raid member {id:?} name={name:?}").into()),
        }
        evidence(&format!(
            "W06_SPAWN name={name:?} species={SPECIES} entity={id:?}"
        ));
    }
    if companions.len() != COMPANIONS {
        return Err(format!(
            "W06 expected {COMPANIONS} companions, got {}",
            companions.len()
        )
        .into());
    }
    let warden = warden.ok_or("W06 Warden never spawned")?;
    wait(
        &mut client,
        "Warden appearance",
        Duration::from_secs(5),
        |client| outfit(client, warden.0).is_some(),
    )
    .await?;
    let warden_look = outfit(&client, warden.0).ok_or("W06 Warden outfit absent")?;
    assert_warden_look(trigger_look, warden_look)?;
    evidence(&format!(
        "W06_WARDEN_WIRE entity={:?} name={WARDEN_NAME:?} looktype={warden_look}",
        warden.0
    ));
    let mut deaths = Vec::new();
    for (target, corpse_id) in companions.into_iter().chain([warden]) {
        let earns_award = target == warden.0;
        let (death, _) = kill_and_read(
            &mut client,
            &mut database,
            character,
            target,
            corpse_id,
            corpse,
            race,
            earns_award,
        )
        .await?;
        deaths.push(death);
    }
    verify_first_species_receipt(&mut database, character, warden.0).await?;
    evidence(&format!(
        "W06_AWARD warden={:?} before=0 after={POINTS} award={POINTS}",
        warden.0
    ));
    let warden_death = deaths.pop().ok_or("W06 Warden death missing")?;
    let drops = DropReferences::load(&index)?;
    let loot_command =
        inspect_warden_loot(&mut client, world, warden_death.map_handle, &drops).await?;
    let hunt = wire::Hunt {
        trigger,
        portal_step,
        warden: warden_death,
        loot_command,
        companions: deaths,
    };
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
    let initial_logout = logout(&mut client, &initial).await?;
    drop(client);
    let initial_bytes = wire::tail(&initial, 0)?;
    wire::verify_hunt(
        initial_bytes
            .get(..initial_logout.0)
            .ok_or("W06 hunt boundary")?,
        binding,
        fields,
        portal,
        corpse,
        race,
        &hunt,
        &drops,
    )
    .await?;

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
    let relog_logout = logout(&mut client, &relog).await?;
    wire::save(
        &directory,
        &head,
        clients.characters[CHARACTER],
        (&initial, hunt, initial_logout),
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

fn actor_name(entry: &WorldSpatialEntity) -> Option<&str> {
    entry.display_name.as_ref()?.as_str().ok()
}

fn creature_ids<S: SessionStream>(client: &Session<S>) -> Vec<EntityRef> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entries| entries.iter())
        .filter(|entry| entry.kind == EntityKind::Creature)
        .map(|entry| entry.entity)
        .collect()
}

fn outfit<S: SessionStream>(client: &Session<S>, actor: EntityRef) -> Option<u32> {
    client
        .visible_appearances()
        .into_iter()
        .find_map(|visible| {
            if visible.entity.entity == actor
                && let Some(Look::Outfit { look_type, .. }) = visible.look
            {
                return Some(look_type);
            }
            None
        })
}

fn assert_warden_look(trigger: u32, warden: u32) -> TestResult {
    if warden == 0 || trigger == 0 || warden == trigger {
        return Err(format!("W06 invalid Warden looktype={warden}, trigger={trigger}").into());
    }
    Ok(())
}

fn corpse_handle(entity: &WorldSpatialEntity) -> Option<NonZeroU64> {
    match (entity.kind, entity.detail) {
        (
            EntityKind::Corpse,
            EntityDetail::Object { item_handle, .. }
            | EntityDetail::ObjectWithAppearance { item_handle, .. },
        ) => item_handle,
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Role {
    Trigger,
    Companion,
    Warden,
}

async fn inspect_actor(session: GameSessionId, target: EntityRef) -> TestResult<(Role, [u8; 16])> {
    let id: String = target
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let command = format!(
        "inspect-damage {} {id} {} w06\n",
        uuid_text(session.as_bytes()),
        target.generation,
    );
    let socket = required("NODE_BOOT_CONTROL_SOCKET")?;
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/qualification/e2e_all/w06_inspect.py");
    let output = tokio::task::spawn_blocking(move || {
        crate::qualification::provision_python()
            .arg(script)
            .args([socket, command])
            .output()
    })
    .await??;
    if !output.status.success() {
        return Err(format!("W06 exact actor inspection refused: {}", output.status).into());
    }
    let response = std::str::from_utf8(&output.stdout)?;
    let (role, corpse) = response
        .trim_end_matches('\n')
        .split_once(' ')
        .ok_or("W06 actor inspection missing")?;
    let role = match role {
        "trigger" => Role::Trigger,
        "companion" => Role::Companion,
        "warden" => Role::Warden,
        _ => return Err(format!("W06 actor inspection refused: {response:?}").into()),
    };
    let corpse = crate::node::operator_files::hex_bytes::<16>(corpse)
        .map_err(|_| "W06 invalid corpse identity")?;
    Ok((role, corpse))
}

fn mapped_corpses(
    tile: &oteryn_protocol_oteryn::world_map::MapTile,
    corpse: MapDefinition,
) -> impl Iterator<Item = NonZeroU64> + '_ {
    tile.items.iter().filter_map(move |item| match item.origin {
        MapOrigin::Handle(handle) if item.definition == corpse => Some(handle),
        _ => None,
    })
}

fn exact_mapped_corpse(
    entity: &WorldSpatialEntity,
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    definition: MapDefinition,
) -> Option<(ActorPosition, NonZeroU64)> {
    let handle = corpse_handle(entity)?;
    map.tiles
        .iter()
        .any(|tile| {
            tile.position == entity.position
                && mapped_corpses(tile, definition).any(|mapped| mapped == handle)
        })
        .then_some((entity.position, handle))
}

#[allow(clippy::too_many_arguments)] // The fixture supplies the exact actor, corpse and death context.
async fn kill_and_read<S: SessionStream>(
    client: &mut Session<S>,
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
    target: EntityRef,
    corpse_id: [u8; 16],
    corpse: MapDefinition,
    race: u16,
    earns_award: bool,
) -> TestResult<(wire::Death, ActorPosition)> {
    let corpse_ref = EntityRef {
        identity: corpse_id,
        generation: 0,
    };
    let entities = client.world_entities().ok_or("W06 entity store absent")?;
    exact_visible_actor(
        entities.iter(),
        target,
        if earns_award { WARDEN_NAME } else { NAME },
    )?;
    if entities.get(&corpse_ref).is_some() {
        return Err("W06 target's corpse already visible before attack".into());
    }
    let attack = client.next_command_id();
    if client.attack_target(Some(&target)).await?.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W06 attack refused: {target:?}").into());
    }
    let observed_corpse = |client: &Session<S>| {
        let entities = client.world_entities()?;
        if entities.get(&target).is_some() {
            return None;
        }
        let dead = entities.get(&corpse_ref)?;
        exact_mapped_corpse(dead, &client.world_map_snapshot()?, corpse)
    };
    if let Err(error) = wait(
        client,
        "exact Rat removal and mapped corpse",
        Duration::from_secs(25),
        |client| observed_corpse(client).is_some(),
    )
    .await
    {
        if let Some(dead) = client
            .world_entities()
            .and_then(|entities| entities.get(&corpse_ref))
            && let Some(map) = client.world_map_snapshot()
        {
            let handles: Vec<_> = map
                .tiles
                .iter()
                .filter(|tile| tile.position == dead.position)
                .flat_map(|tile| mapped_corpses(tile, corpse))
                .collect();
            evidence(&format!(
                "W06_CORPSE_BINDING target={target:?} corpse={corpse_ref:?} spatial_handle={:?} map_handles={handles:?}",
                corpse_handle(dead)
            ));
        }
        return Err(error);
    }
    let (position, map_handle) = observed_corpse(client).ok_or("W06 exact corpse disappeared")?;
    wait_kill_settlement(client, database, character, target).await?;
    let reward = client.next_command_id();
    check_reward(
        client,
        race,
        earns_award,
        if earns_award { POINTS } else { 0 },
    )
    .await?;
    evidence(&format!(
        "W06_KILL entity={target:?} corpse={corpse_ref:?} map_handle={map_handle} position={position:?}"
    ));
    Ok((
        wire::Death {
            identity: target.identity,
            generation: target.generation,
            corpse: corpse_id,
            map_handle,
            attack,
            reward,
        },
        position,
    ))
}

struct DropReferences {
    scrolls: Vec<(u32, u32)>,
    catalysts: Vec<(u32, u32)>,
}

impl DropReferences {
    fn load(index: &crate::content::item_ref::ItemDefinitionIndex) -> TestResult<Self> {
        let reference = |id| provisioning::item_reference(index, id).map(|key| (id, key.get()));
        Ok(Self {
            scrolls: BASIC_SCROLLS
                .clone()
                .map(reference)
                .collect::<TestResult<_>>()?,
            catalysts: CATALYSTS
                .into_iter()
                .map(reference)
                .collect::<TestResult<_>>()?,
        })
    }

    fn observed(&self, view: &OpenContainer) -> TestResult<(u32, u32)> {
        let exactly_one = |choices: &[(u32, u32)], label| -> TestResult<u32> {
            let mut found = view.entries.iter().filter_map(|entry| {
                let (id, _) = choices
                    .iter()
                    .find(|(_, reference)| *reference == entry.item_definition_ref.get())?;
                Some((*id, entry.count.get()))
            });
            match (found.next(), found.next()) {
                (Some((id, 1)), None) => Ok(id),
                _ => Err(format!("W06 corpse did not contain exactly one {label}").into()),
            }
        };
        Ok((
            exactly_one(&self.scrolls, "basic scroll")?,
            exactly_one(&self.catalysts, "proficiency catalyst")?,
        ))
    }
}

async fn inspect_warden_loot<S: SessionStream>(
    client: &mut Session<S>,
    world: &BundleWorld,
    handle: NonZeroU64,
    drops: &DropReferences,
) -> TestResult<u64> {
    let map = client
        .world_map_snapshot()
        .ok_or("W06 corpse map absent for USE")?;
    let corpse = map
        .tiles
        .iter()
        .find(|tile| {
            tile.items
                .iter()
                .any(|item| item.origin == MapOrigin::Handle(handle))
        })
        .ok_or("W06 Warden handle absent from map")?;
    let target = tile(corpse.position)?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
    })
    .ok_or("W06 Warden corpse unreachable")?;
    for direction in path {
        step(client, world, direction).await?;
    }
    let command = client.next_command_id();
    let reply = client.use_item(handle).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != UseDisposition::Committed {
        return Err(format!("W06 Warden corpse USE refused: {reply:?}").into());
    }
    wait(
        client,
        "Warden corpse contents",
        Duration::from_secs(5),
        |client| {
            client
                .open_container()
                .is_some_and(|view| view.container_handle == Some(handle))
        },
    )
    .await?;
    let view = client
        .open_container()
        .ok_or("W06 Warden corpse view disappeared")?;
    let (scroll, catalyst) = drops.observed(view)?;
    evidence(&format!(
        "W06_DROPS corpse_handle={handle} basic_scroll_id={scroll} catalyst_id={catalyst}"
    ));
    Ok(command)
}

// Echo credit runs before ordinary XP settlement. The exact XP receipt is a barrier for
// the reward reads, including the zero-balance check after every companion.
async fn wait_kill_settlement<S: SessionStream>(
    client: &mut Session<S>,
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
    target: EntityRef,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(deadline, "exact Rat XP settlement");
    tokio::time::timeout_at(deadline, async {
        loop {
            let settled: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_party_kill_xp_members
                 WHERE character_id=encode($1,'hex')::uuid
                   AND substring(sha256(convert_to('oteryn:runtime-player-placement:v1','UTF8')
                       || death_key) FROM 1 FOR 16)=$2
                   AND substring(death_key FROM 45 FOR 8)=$3)",
            )
            .bind(character.as_slice())
            .bind(target.identity.as_slice())
            .bind(target.generation.to_be_bytes().as_slice())
            .fetch_one(&mut *database)
            .await?;
            if settled {
                verdict::Harness::global().progress("exact Rat XP settled");
                return TestResult::Ok(());
            }
            client
                .service_liveness_discarding_events(Duration::from_millis(100))
                .await?;
        }
    })
    .await
    .map_err(|_| format!("W06 no committed XP receipt for {target:?}"))?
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
    let card = read_progression(client, "Bestiary", &payload).await?;
    assert_completion_card(&card.payload, race, completed)?;
    let payload = charm::encode_charm_progression_request(&CharmProgressionAction::Query)
        .map_err(|error| format!("{error:?}"))?;
    let response = read_progression(client, "Charm", &payload).await?;
    assert_charm_balance(&response.payload, points)
}

async fn read_progression<S: SessionStream>(
    client: &mut Session<S>,
    owner: &str,
    payload: &[u8],
) -> TestResult<GatedCommandResult> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    for attempt in 1..=READ_ATTEMPTS {
        let reply = tokio::time::timeout_at(
            deadline,
            client.gated_command(
                charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
                charm::COMMAND_TYPE_CHARM_PROGRESSION,
                payload,
            ),
        )
        .await
        .map_err(|_| format!("W06 {owner} read deadline"))??;
        match (reply.status, reply.payload.as_slice()) {
            (CommandStatus::Accepted, _) => return Ok(reply),
            (status, bytes) => {
                evidence(&format!(
                    "W06_READ_REFUSAL owner={owner} attempt={attempt} command_id={} server_sequence={} status={status:?} payload={bytes:?}",
                    reply.command_id, reply.server_sequence
                ));
                if !is_busy_read(status, bytes) {
                    return Err(format!("W06 {owner} read refused ({status:?})").into());
                }
                if attempt < READ_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
    Err(format!("W06 {owner} Busy retry limit").into())
}

fn is_busy_read(status: CommandStatus, payload: &[u8]) -> bool {
    (status, payload) == (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL)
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

async fn verify_first_species_receipt(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
    warden: EntityRef,
) -> TestResult {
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
    .bind(character.as_slice())
    .fetch_all(database)
    .await?;
    if !matches!(&rows[..], [(species, points, true, identity, generation)]
        if species == SPECIES && u32::try_from(*points).ok() == Some(POINTS)
            && warden.identity.as_slice() == identity
            && warden.generation.to_be_bytes().as_slice() == generation)
    {
        return Err(
            format!("W06 first-species receipt did not match the exact Warden: {rows:?}").into(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::{
        item_view::ItemEntry,
        world_map::{MapItem, MapTile, MapViewHeader, WorldMapViewSnapshot},
    };
    use std::num::NonZeroU32;

    #[test]
    fn w06_corpse_map_requires_the_exact_entity_handle() -> TestResult {
        let handle = NonZeroU64::new(11).ok_or("handle")?;
        let position = ActorPosition {
            x: 4,
            y: 5,
            floor: 7,
        };
        let corpse = WorldSpatialEntity {
            entity: EntityRef {
                identity: [5; 16],
                generation: 0,
            },
            kind: EntityKind::Corpse,
            position,
            motion: None,
            display_name: None,
            detail: EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: Some(handle),
            },
        };
        let definition = MapDefinition::Item(NonZeroU32::MIN);
        let mut map = WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [1; 32],
                bundle_digest: [1; 32],
                reset_epoch: 0,
                origin: position,
                first_visible_floor: 0,
            },
            tiles: vec![MapTile {
                position,
                more: false,
                ground_speed: 0,
                items: vec![MapItem {
                    definition,
                    count: 1,
                    sub_type: 0,
                    appearance_id: 0,
                    origin: MapOrigin::Handle(NonZeroU64::MIN),
                }],
            }],
        };
        assert_eq!(exact_mapped_corpse(&corpse, &map, definition), None);
        map.tiles[0].items[0].origin = MapOrigin::Handle(handle);
        assert_eq!(
            exact_mapped_corpse(&corpse, &map, definition),
            Some((position, handle))
        );
        Ok(())
    }

    #[test]
    fn w06_corpse_requires_one_scroll_and_one_catalyst() -> TestResult {
        let drops = DropReferences {
            scrolls: vec![(53751, 1)],
            catalysts: vec![(54266, 2)],
        };
        let catalyst = ItemEntry {
            handle: NonZeroU64::new(3).ok_or("item handle")?,
            item_definition_ref: NonZeroU32::new(2).ok_or("item reference")?,
            count: NonZeroU32::MIN,
            appearance_id: 0,
            sub_type: 0,
        };
        let mut view = OpenContainer {
            container_handle: Some(NonZeroU64::MIN),
            entries: vec![ItemEntry {
                handle: NonZeroU64::new(2).ok_or("item handle")?,
                item_definition_ref: NonZeroU32::MIN,
                ..catalyst
            }],
        };
        assert!(drops.observed(&view).is_err());
        view.entries.push(catalyst);
        assert_eq!(drops.observed(&view)?, (53751, 54266));
        view.entries[1].count = NonZeroU32::new(2).ok_or("count")?;
        assert!(drops.observed(&view).is_err());
        Ok(())
    }
}
