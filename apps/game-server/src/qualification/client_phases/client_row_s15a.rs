//! S15a.client: the S15a.full login-protection journey (monsters ignore a fresh login for 10 s)
//! observed through the client's battle panel: the own row keeps its health beside a live rat
//! during the protection window and shows the loss only after it. The character's saved
//! position is put back afterwards.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, report};
use super::*;
use oteryn_dev_client::client_ui::battle::{self, BattlePanel};
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent};
use sqlx::Connection;

const WINDOW: Duration = Duration::from_secs(10);
const CHARACTER: usize = 1;

fn rat_placement(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<TilePos> {
    let beside_rat = |at: TilePos| {
        spawns.sources.iter().any(|source| {
            source.floor == at.floor
                && source.points.iter().any(|point| {
                    spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|creature| creature.key == "oteryn:creature.rat")
                        && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) == 1
                })
        })
    };
    let path = route(world, TOWN, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && beside_rat(at)
    })
    .ok_or("step=fixture;observed=no-reachable-rat-approach")?;
    path.into_iter()
        .try_fold(TOWN, |at, direction| destination(world, at, direction))
        .ok_or_else(|| "step=fixture;observed=invalid-rat-approach".into())
}

/// Saved position as stored: x, y and the positive wire floor.
async fn saved_position(clients: &SeamClients<'_>) -> TestResult<(i32, i32, i16)> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?)
}

async fn save_position(clients: &SeamClients<'_>, (x, y, floor): (i32, i32, i16)) -> TestResult {
    wait_character_released(clients, CHARACTER).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(x)
    .bind(y)
    .bind(floor)
    .bind(clients.characters[CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    ensure(
        updated.rows_affected() == 1,
        "fixture-write",
        updated.rows_affected(),
    )
}

fn actors(client: &DevClientSession) -> TestResult<(EntityRef, EntityRef)> {
    let entities = client
        .world_entities()
        .ok_or("step=setup;observed=missing-entity-snapshot")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("step=setup;observed=own-actor-absent")?;
    let here = client.world_spatial().actor_position;
    let mut rats = entities.iter().filter(|entry| {
        entry.kind == EntityKind::Creature
            && entry.position.floor == here.floor
            && entry
                .position
                .x
                .abs_diff(here.x)
                .max(entry.position.y.abs_diff(here.y))
                <= 1
            && entry
                .display_name
                .as_ref()
                .and_then(|name| name.as_str().ok())
                == Some("Rat")
    });
    let monster = rats
        .next()
        .ok_or("step=setup;observed=no-adjacent-rat")?
        .entity;
    if rats.next().is_some() {
        return Err("step=setup;observed=multiple-adjacent-rats".into());
    }
    Ok((monster, own))
}

/// Project the client's live entities into its battle panel.
fn project(client: &DevClientSession, panel: &mut BattlePanel) -> TestResult {
    let entities: Vec<_> = client
        .world_entities()
        .ok_or("step=panel;observed=missing-entity-snapshot")?
        .iter()
        .copied()
        .collect();
    panel.replace_entities(&entities, Some(client.world_spatial().actor_position.floor));
    Ok(())
}

/// The health shown on the battle panel row of `actor`.
fn shown_health(panel: &BattlePanel, actor: EntityRef) -> TestResult<u8> {
    let row = panel
        .rows
        .iter()
        .find(|row| row.entity == actor)
        .ok_or("step=panel;observed=actor-row-absent")?;
    match row.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => Ok(health_percent),
        _ => Err("step=panel;observed=row-has-no-health".into()),
    }
}

/// One capture line per watched actor: its row facts and the text the panel shows for it.
fn record(
    log: &mut String,
    phase: &str,
    panel: &BattlePanel,
    actors: [EntityRef; 2],
) -> TestResult {
    for actor in actors {
        let row = panel
            .rows
            .iter()
            .find(|row| row.entity == actor)
            .ok_or("step=panel;observed=actor-row-absent")?;
        log.push_str(&format!(
            "row {phase} {:?} {} {} {} {} {} {} {}\n",
            row.kind,
            hex(&row.entity.identity),
            row.entity.generation,
            shown_health(panel, actor)?,
            row.position.x,
            row.position.y,
            row.position.floor,
            hex(battle::row_text(row).as_bytes())
        ));
    }
    Ok(())
}

fn monster_damage(event: &SessionEvent, monster: EntityRef, own: EntityRef) -> bool {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    matches!(event, SessionEvent::Presentation(delta) if delta.value.iter().any(|event|
        matches!(&event.kind, PresentationEventKind::ValueText { target, attacker: Some(attacker), primary, .. }
            if *target == own && *attacker == monster && primary.value > 0)))
}

async fn journey(
    clients: &SeamClients<'_>,
    origin: &mut Option<(i32, i32, i16)>,
) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let placement = rat_placement(world, &metadata.spawns)?;
    let mut setup = connect_character(clients, 0x14, CHARACTER).await?;
    super::full_row_p05::logout_after_combat(&mut setup).await?;
    drop(setup);
    wait_character_released(clients, CHARACTER).await?;
    *origin = Some(saved_position(clients).await?);
    save_position(
        clients,
        (
            i32::from(placement.x),
            i32::from(placement.y),
            -i16::from(placement.floor),
        ),
    )
    .await?;

    // The server starts login protection while it admits, so only a window counted from before
    // the join lies wholly inside it; counted from the admitted client it can outlast it.
    let requested = tokio::time::Instant::now();
    let mut client = connect_character(clients, 0x14, CHARACTER).await?;
    ensure(
        requested.elapsed() < WINDOW,
        "fixture-admission",
        "admission-outlasted-login-protection",
    )?;
    let actual = tile(client.world_spatial().actor_position)?;
    ensure(
        actual == placement,
        "fixture-admission-position",
        format_args!("{actual:?};expected={placement:?}"),
    )?;
    let (monster, own) = actors(&client)?;
    let mut panel = BattlePanel::default();
    project(&client, &mut panel)?;
    let before = shown_health(&panel, own)?;
    let mut log = String::new();
    record(&mut log, "admitted", &panel, [own, monster])?;

    while tokio::time::Instant::now() < requested + WINDOW {
        client.service_liveness(Duration::from_millis(25)).await?;
        project(&client, &mut panel)?;
        ensure(
            !client
                .take_events()
                .iter()
                .any(|event| monster_damage(event, monster, own))
                && shown_health(&panel, own)? >= before,
            "protected-window",
            "monster-damage-or-hp-loss-inside-login-protection",
        )?;
    }
    record(&mut log, "window-end", &panel, [own, monster])?;

    let held = shown_health(&panel, own)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut frame = false;
    loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        frame |= client
            .take_events()
            .iter()
            .any(|event| monster_damage(event, monster, own));
        project(&client, &mut panel)?;
        if frame && shown_health(&panel, own)? < held {
            break;
        }
        ensure(
            tokio::time::Instant::now() < deadline,
            "after-window",
            format!("damage-frame:{frame},shown-hp:{held};needed=monster-damage-after-window"),
        )?;
    }
    let elapsed = requested.elapsed();
    record(&mut log, "damaged", &panel, [own, monster])?;
    log.push_str(&format!("damaged-after-ms {}\n", elapsed.as_millis()));
    super::full_row_p05::logout_after_combat(&mut client).await?;
    write_capture("s15a-exchanges.txt", &log)?;
    Ok(format!(
        "battle-panel-health-held-{before}-through-window-then-dropped-at-{}ms",
        elapsed.as_millis()
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut origin = None;
    report("S15a.client", 240, journey(clients, &mut origin)).await;
    // Later rows use this character: take it away from the rat again.
    if let Some(origin) = origin
        && let Err(error) = save_position(clients, origin).await
    {
        evidence(&format!("S15A_CLIENT_RESTORE_FAILED error={error}"));
    }
}
