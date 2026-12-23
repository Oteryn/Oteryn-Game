//! S15a (login protection: monsters ignore a fresh login for 10 s):
//! 1. Place the released character beside a lone compiled rat spawn before the measured login.
//! 2. On fresh admission, bind the live rat and require no monster-attributed damage
//!    frame and no HP loss during the protection window.
//! 3. After the window, require a monster-attributed damage frame and a lower HP, proving the
//!    monster was only held back by the protection, then retreat to a protection zone and log
//!    out once the combat lock expires.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent};
use sqlx::Connection;

const WINDOW: Duration = Duration::from_secs(10);
const CHARACTER: usize = 1;

async fn journey(clients: &SeamClients<'_>) -> TestResult<Verdict> {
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
    let mut setup = connect_character(clients, 0x8c, CHARACTER).await?;
    logout(&mut setup).await?;
    drop(setup);
    place_character(clients, placement).await?;

    let mut client = connect_character(clients, 0x8d, CHARACTER).await?;
    let admitted = tokio::time::Instant::now();
    let actual = tile(client.world_spatial().actor_position)?;
    expect(actual == placement, "fixture-admission-position", actual)?;
    let (monster, own) = actors(&client)?;
    evidence(&format!("S15A_TARGET monster={monster:?} player={own:?}"));
    // Absolute boundary: quiet through admission + 10 s, damage counts only after it.
    require_quiet(
        &mut client,
        monster,
        own,
        admitted + WINDOW,
        "step=protected-window",
    )
    .await?;
    require_damage(
        &mut client,
        monster,
        own,
        Duration::from_secs(20),
        "step=after-window",
    )
    .await?;
    full_row_s15b::retreat_and_logout(&mut client, world).await?;
    Ok((
        "PASS",
        format!(
            "quiet-until-{:.1}s-after-admission-then-monster-damage",
            WINDOW.as_secs_f64()
        ),
    ))
}

/// No other spawn point within this many tiles: the bound rat is then the only attacker.
const ISOLATION: u16 = 10;

/// A tile beside a lone rat spawn, walkable from the town and back to a protection zone.
fn rat_placement(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<TilePos> {
    let points: Vec<_> = spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().filter_map(|point| {
                let creature = spawns.creatures.get(point.creature as usize)?;
                let at = TilePos {
                    x: point.x,
                    y: point.y,
                    floor: source.floor,
                };
                Some((at, creature.key == "oteryn:creature.rat"))
            })
        })
        .collect();
    let distance = |a: TilePos, b: TilePos| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y));
    let mut lone: Vec<TilePos> = points
        .iter()
        .filter(|(at, rat)| {
            *rat && distance(*at, TOWN) <= 60
                && points
                    .iter()
                    .filter(|(other, _)| {
                        other.floor == at.floor && distance(*other, *at) <= ISOLATION
                    })
                    .count()
                    == 1
        })
        .map(|(at, _)| *at)
        .collect();
    lone.sort_by_key(|at| distance(*at, TOWN));
    let protected = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
    };
    lone.into_iter()
        .flat_map(|rat| {
            (-1..=1).flat_map(move |dy| {
                (-1..=1).filter_map(move |dx| {
                    let at = TilePos {
                        x: rat.x.checked_add_signed(dx)?,
                        y: rat.y.checked_add_signed(dy)?,
                        floor: rat.floor,
                    };
                    adjacent_spawn(at, rat.x, rat.y).then_some(at)
                })
            })
        })
        .find(|&at| {
            world.enterable(at)
                && !protected(at)
                && town_action_route(world, TOWN, |tile| tile == at, true).is_some()
                && town_action_route(world, at, protected, true).is_some()
        })
        .ok_or_else(|| "step=fixture;observed=no-reachable-lone-rat".into())
}

async fn place_character(clients: &SeamClients<'_>, at: TilePos) -> TestResult {
    wait_character_released(clients, CHARACTER).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    expect(
        updated.rows_affected() == 1,
        "fixture-write",
        updated.rows_affected(),
    )?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=S15a character={} position={at:?}",
        uuid_text(&clients.characters[CHARACTER])
    ));
    Ok(())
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

fn monster_damage(event: &SessionEvent, monster: EntityRef, own: EntityRef) -> bool {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    matches!(event, SessionEvent::Presentation(delta) if delta.value.iter().any(|event|
        matches!(&event.kind, PresentationEventKind::ValueText { target, attacker: Some(attacker), primary, .. }
            if *target == own && *attacker == monster && primary.value > 0)))
}

fn health(client: &DevClientSession, own: EntityRef) -> TestResult<u8> {
    let entry = client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity == own))
        .ok_or("observed=own-actor-left-entity-snapshot")?;
    match entry.detail {
        EntityDetail::Actor { health_percent, .. } => Ok(health_percent),
        _ => Err("observed=own-actor-has-no-health".into()),
    }
}

async fn require_quiet(
    client: &mut DevClientSession,
    monster: EntityRef,
    own: EntityRef,
    deadline: tokio::time::Instant,
    step: &str,
) -> TestResult {
    let before = health(client, own)?;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(25)).await?;
        if client
            .take_events()
            .iter()
            .any(|event| monster_damage(event, monster, own))
            || health(client, own)? < before
        {
            return Err(format!(
                "{step};observed=monster-damage-or-hp-loss-inside-login-protection"
            )
            .into());
        }
    }
    Ok(())
}

async fn require_damage(
    client: &mut DevClientSession,
    monster: EntityRef,
    own: EntityRef,
    duration: Duration,
    step: &str,
) -> TestResult {
    let before = health(client, own)?;
    client.take_events();
    let deadline = tokio::time::Instant::now() + duration;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut frame = false;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(25)).await?;
        frame |= client
            .take_events()
            .iter()
            .any(|event| monster_damage(event, monster, own));
        if frame && health(client, own)? < before {
            return Ok(());
        }
    }
    Err(format!(
        "{step};observed=damage-frame:{frame},hp-before:{before};needed=monster-damage-after-window"
    )
    .into())
}

type Verdict = (&'static str, String);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok((status, detail))) => (status, token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=S15a.full status={status} seconds={:.3} evidence={detail}",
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

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    expect(
        reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
        "logout",
        reply.result,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_no_whitespace_and_is_bounded() {
        let value = token(&format!("step=a b\tc\n{}", "x".repeat(400)));
        assert!(!value.contains(char::is_whitespace));
        assert!(value.len() <= 240);
        assert!(value.starts_with("step=a-b-c-"));
    }
}

fn adjacent_spawn(at: TilePos, x: u16, y: u16) -> bool {
    at.x.abs_diff(x).max(at.y.abs_diff(y)) == 1
}

#[test]
fn login_approach_excludes_spawn_and_distant_tiles() {
    let at = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    assert!(adjacent_spawn(at, 9, 11));
    assert!(!adjacent_spawn(at, 10, 10));
    assert!(!adjacent_spawn(at, 12, 10));
}
