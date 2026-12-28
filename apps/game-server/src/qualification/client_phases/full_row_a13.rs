//! A13 projects live World clock, weather and player-light observations through the desktop
//! scene. Each step has its own deadline and verdict. The disposable qualification clock selects
//! weather and daylight windows, while casts and movement are ordinary player commands.

use super::*;
use crate::map::view::MapFacts;
use oteryn_client::play::{PlayView, Pushed};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    chat::{ChatDisposition, ChatIntent, ChatSpeechMode},
    world_clock::{self, WorldClock},
    world_weather::{self, WorldWeather},
};

const ROW: &str = "A13.full";
const WEATHER_STEPS: [&str; 3] = ["rain-login", "rain-underground", "rain-return"];
const LIGHT_STEPS: [&str; 4] = ["light", "walk-with-light", "great-light", "ultimate-light"];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let failures = Box::pin(journey(clients)).await;
    let status = if failures.is_empty() { "PASS" } else { "FAIL" };
    let detail = if failures.is_empty() {
        "clock-weather-and-personal-light".to_owned()
    } else {
        failures.join(",")
    };
    evidence(&format!(
        "e2e_all scenario={ROW} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

#[derive(Default)]
struct Report(Vec<&'static str>);

impl Report {
    fn record(&mut self, name: &'static str, result: TestResult) {
        match result {
            Ok(()) => evidence(&format!("A13_CHECK step={name} status=PASS")),
            Err(error) => {
                verdict::record_error(error.as_ref());
                evidence(&format!(
                    "A13_CHECK step={name} status=FAIL observed={error}"
                ));
                self.0.push(name);
            }
        }
    }

    async fn step(
        &mut self,
        name: &'static str,
        seconds: u64,
        check: impl Future<Output = TestResult>,
    ) {
        let result = verdict::indexed_timeout(Duration::from_secs(seconds), check)
            .await
            .unwrap_or_else(|_| Err(format!("step deadline exceeded ({seconds}s)").into()));
        self.record(name, result);
    }

    fn blocked(&mut self, names: &[&'static str], error: &dyn std::error::Error) {
        for &name in names {
            self.record(name, Err(format!("prerequisite: {error}").into()));
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> Vec<&'static str> {
    let mut report = Report::default();
    report.step("sunset", 38, clock_ramp(clients, false)).await;
    report.step("sunrise", 38, clock_ramp(clients, true)).await;

    match tokio::time::timeout(Duration::from_secs(30), rain_admission(clients)).await {
        Ok(Ok((mut client, mut scene, rain))) => {
            report.record(WEATHER_STEPS[0], weather_pixels(&scene, rain, true));
            let world = full_e2ef7::qualification_world(clients);
            match world {
                Ok(world) => {
                    report
                        .step(
                            WEATHER_STEPS[1],
                            50,
                            weather_floor(&mut client, &mut scene, world, rain, false),
                        )
                        .await;
                    report
                        .step(
                            WEATHER_STEPS[2],
                            50,
                            weather_floor(&mut client, &mut scene, world, rain, true),
                        )
                        .await;
                    report
                        .step("weather-logout", 45, retreat_and_logout(&mut client, world))
                        .await;
                }
                Err(error) => {
                    report.blocked(&WEATHER_STEPS[1..], error.as_ref());
                    report.step("weather-logout", 12, logout(&mut client)).await;
                }
            }
        }
        Ok(Err(error)) => report.blocked(&WEATHER_STEPS, error.as_ref()),
        Err(error) => report.blocked(&WEATHER_STEPS, &error),
    }

    match tokio::time::timeout(Duration::from_secs(35), light_caster(clients)).await {
        Ok(Ok(mut client)) => {
            report
                .step(LIGHT_STEPS[0], 20, cast_light(&mut client, "utevo lux", 6))
                .await;
            report
                .step(LIGHT_STEPS[1], 12, walking_light(&mut client, clients))
                .await;
            report
                .step(
                    LIGHT_STEPS[2],
                    20,
                    cast_light(&mut client, "utevo gran lux", 8),
                )
                .await;
            report
                .step(
                    LIGHT_STEPS[3],
                    20,
                    cast_light(&mut client, "utevo vis lux", 8),
                )
                .await;
            report.step("light-logout", 18, logout(&mut client)).await;
        }
        Ok(Err(error)) => report.blocked(&LIGHT_STEPS, error.as_ref()),
        Err(error) => report.blocked(&LIGHT_STEPS, &error),
    }
    report
        .step("damage-number", 70, damage_number(clients))
        .await;
    report.0
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("logout refused: {detail}").into());
    }
    Ok(())
}

fn clock_snapshot(client: &mut DevClientSession) -> TestResult<WorldClock> {
    let snapshot = client
        .session_mut()
        .gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("WORLD_CLOCK snapshot missing")?;
    world_clock::decode_world_clock(&snapshot.payload)
        .map_err(|error| format!("WORLD_CLOCK snapshot: {error:?}").into())
}

fn weather_snapshot(client: &mut DevClientSession) -> TestResult<WorldWeather> {
    let snapshot = client
        .session_mut()
        .gated_snapshot(world_weather::STATE_DOMAIN_WORLD_WEATHER)
        .ok_or("WORLD_WEATHER snapshot missing")?;
    world_weather::decode_world_weather(&snapshot.payload)
        .map_err(|error| format!("WORLD_WEATHER snapshot: {error:?}").into())
}

fn view(client: &mut DevClientSession) -> TestResult<PlayView> {
    let mut view = PlayView::from_join(client.join_snapshot())?;
    let own = *client
        .world_entities()
        .ok_or("spatial snapshot missing")?
        .own_identity();
    view.set_own_identity(own);
    refresh_scene(client, &mut view, None)?;
    view.apply_pushed(&Pushed {
        world_clock: Some(clock_snapshot(client)?),
        ..Pushed::default()
    })?;
    Ok(view)
}

fn refresh_scene(
    client: &mut DevClientSession,
    view: &mut PlayView,
    weather: Option<WorldWeather>,
) -> TestResult {
    let own = client.world_spatial().actor_position;
    let session = client.session_mut();
    let map = session.world_map_snapshot().ok_or("World map missing")?;
    view.apply_pushed(&Pushed {
        own: Some(own),
        map: Some(Box::new(map)),
        appearances: Some(session.visible_appearances()),
        world_weather: weather,
        ..Pushed::default()
    })?;
    Ok(())
}

fn utc_ms() -> TestResult<u64> {
    crate::world_clock::now_utc_ms().ok_or_else(|| "qualification UTC clock unavailable".into())
}

fn advance_to(target: u64) -> TestResult {
    let now = utc_ms()?;
    full_e2ef7::advance_qualification_time(Duration::from_millis(
        target
            .checked_sub(now)
            .ok_or("qualification window already elapsed")?,
    ))
}

fn require_clock_control() -> TestResult {
    if std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_none() {
        return Err("A13 needs the disposable qualification clock".into());
    }
    Ok(())
}

async fn clock_ramp(clients: &SeamClients<'_>, dawn: bool) -> TestResult {
    require_clock_control()?;
    // Separate fixture slots keep a failed dusk disconnect from holding up the dawn step.
    let mut client = connect_character(clients, 0xa1, usize::from(!dawn)).await?;
    let result: TestResult = async {
        let mut view = view(&mut client)?;
        // WORLDINT0-RL-17 starts ramps at 06:00 and 17:30. Use points inside one
        // ramp, well away from both plateaux, and wait for each real clock delta.
        let start = if dawn { 360 } else { 1050 };
        let now = utc_ms()?;
        let hour = 3_600_000;
        let epoch = now / hour * hour + hour;
        let mut previous = None;
        for minute in [start + 20, start + 60] {
            advance_to(epoch + u64::from(minute) * 2500)?;
            let reading =
                character_prep::await_state(&mut client, "clock ramp sample", |_, events| {
                    events.into_iter().find_map(|event| match event {
                        SessionEvent::WorldClock(delta)
                            if (minute..minute + 12).contains(&delta.value.tibian_minute) =>
                        {
                            Some(delta.value)
                        }
                        _ => None,
                    })
                })
                .await?;
            let band = ((reading.tibian_minute - start) / 4 + 1) as u8;
            let expected = if dawn { 40 + 7 * band } else { 250 - 7 * band };
            view.apply_pushed(&Pushed {
                world_clock: Some(reading),
                ..Pushed::default()
            })?;
            let ambient = view.scene().sprites().lighting.ambient;
            let clock = format!(
                "{:02}:{:02}",
                reading.tibian_minute / 60,
                reading.tibian_minute % 60
            );
            if reading.light_color != 215
                || ambient != [expected; 3]
                || view.world_clock_text().as_deref() != Some(&clock)
                || previous.is_some_and(|value| {
                    if dawn {
                        ambient <= value
                    } else {
                        ambient >= value
                    }
                })
            {
                return Err(format!(
                    "clock {reading:?} drew ambient {ambient:?}, expected {expected} and {clock}"
                )
                .into());
            }
            previous = Some(ambient);
        }
        Ok(())
    }
    .await;
    let cleanup = logout(&mut client).await;
    result.and(cleanup)
}

async fn rain_admission(
    clients: &SeamClients<'_>,
) -> TestResult<(DevClientSession, PlayView, WorldWeather)> {
    require_clock_control()?;
    let mut client = connect_world(clients, 0xa2).await?;
    let position = client.world_spatial().actor_position;
    logout(&mut client).await?;
    drop(client);
    wait_character_released(clients, 1).await?;

    use oteryn_gameplay_weather::{WEATHER_SLOT_MS, shipped};
    let source = shipped().ok_or("shipped weather source unavailable")?;
    let slot = utc_ms()? / WEATHER_SLOT_MS;
    // Select a real rain period for the login tile from the shipped regional schedule.
    // The time jump seeds neither a weather observation nor the character's location.
    let (time, expected) = (slot + 1..=slot + 192)
        .map(|slot| slot * WEATHER_SLOT_MS + 30_000)
        .map(|time| (time, source.observe(position, time)))
        .find(|(_, weather)| matches!(weather, WorldWeather::Active { kind: 3, .. }))
        .ok_or("no scheduled rain for the login tile within two days")?;
    advance_to(time)?;

    let mut client = connect_world(clients, 0xa3).await?;
    let prepared = (|| {
        let mut view = view(&mut client)?;
        let observed = weather_snapshot(&mut client)?;
        if observed != expected {
            return Err(
                format!("joined with {observed:?}, expected scheduled rain {expected:?}").into(),
            );
        }
        let clock = clock_snapshot(&mut client)?;
        view.apply_pushed(&Pushed {
            world_weather: Some(observed),
            world_clock: Some(clock),
            ..Pushed::default()
        })?;
        Ok((view, observed))
    })();
    match prepared {
        Ok((view, rain)) => Ok((client, view, rain)),
        Err(error) => {
            let _ = logout(&mut client).await;
            Err(error)
        }
    }
}

fn weather_pixels(view: &PlayView, rain: WorldWeather, outdoors: bool) -> TestResult {
    let WorldWeather::Active {
        kind: 3, intensity, ..
    } = rain
    else {
        return Err("rain comparison needs an active rain period".into());
    };
    if (view.floor().abs() <= 7) != outdoors {
        return Err(format!("rain comparison reached wrong floor {}", view.floor()).into());
    }
    let mut clear = view.clone();
    clear.apply_pushed(&Pushed {
        world_weather: Some(WorldWeather::Unavailable),
        ..Pushed::default()
    })?;
    let normal = clear.scene().atlas();
    let drawn = view.scene().atlas();
    // Weather presentation rule: rain RGB (65,105,155), blended at 24/255 per
    // intensity tier. Compare whole pixels, including unchanged alpha.
    let weight = if outdoors {
        i32::from(intensity) * 24
    } else {
        0
    };
    if drawn.width() != normal.width()
        || drawn.height() != normal.height()
        || !drawn
            .rgba()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(normal.rgba().as_chunks::<4>().0.iter())
            .all(|(actual, base)| {
                actual[3] == base[3]
                    && [65, 105, 155]
                        .into_iter()
                        .enumerate()
                        .all(|(channel, target)| {
                            let base = i32::from(base[channel]);
                            i32::from(actual[channel])
                                == base + ((target - base) * weight).div_euclid(255)
                        })
            })
        || (outdoors && drawn == normal)
    {
        return Err(format!(
            "wrong rain pixels at floor {} with intensity {intensity}",
            view.floor()
        )
        .into());
    }
    Ok(())
}

async fn weather_floor(
    client: &mut DevClientSession,
    view: &mut PlayView,
    world: &BundleWorld,
    rain: WorldWeather,
    outdoors: bool,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    if (from.floor.abs() <= 7) == outdoors {
        return Err("floor check requires a real crossing of the surface boundary".into());
    }
    let path = town_action_route(world, from, |at| (at.floor.abs() <= 7) == outdoors, true)
        .ok_or("no reachable crossing of the surface boundary")?;
    client.take_events();
    let mut weather = follow_route(client, world, &path).await?;
    let landed = client.world_spatial().actor_position;
    await_route_state(
        client,
        "map window on the landing floor",
        &mut weather,
        |client| {
            client
                .session_mut()
                .world_map_snapshot()
                .filter(|map| map.header.origin.floor == landed.floor)
                .map(|_| ())
        },
    )
    .await?;
    if weather.is_some_and(|weather| weather != rain) {
        return Err("rain changed while crossing the floor boundary".into());
    }
    refresh_scene(client, view, weather)?;
    weather_pixels(view, rain, outdoors)
}

async fn light_caster(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let index = client_row_w20b::LIGHT_CHARACTER;
    let level = native_spell_book()?
        .spoken("utevo vis lux")
        .ok_or("Ultimate Light missing")?
        .spell
        .level;
    character_prep::declare_seeded(
        ROW,
        "W20b sorcerer level for three personal light spells",
        "a normal starter cannot cast all three light spells within this journey",
    );
    character_prep::prepare_build(clients, index, level, "w20b-sorcerer").await?;
    require_clock_control()?;
    let hour = 3_600_000;
    // Begin at 02:00 (within the World light level-40 night plateau).
    advance_to(utc_ms()? / hour * hour + hour + 120 * 2500)?;
    connect_character(clients, 0xa4, index).await
}

async fn cast_light(client: &mut DevClientSession, words: &str, level: u8) -> TestResult {
    let mut view = view(client)?;
    let own = *client
        .world_entities()
        .ok_or("own entity missing")?
        .own_identity();
    let lit = |client: &mut DevClientSession| {
        client
            .session_mut()
            .visible_appearances()
            .into_iter()
            .any(|entry| entry.entity.entity.identity == own && entry.light.is_some())
    };
    if lit(client) {
        // Give any previous personal light its full authored duration before the next
        // cast. Equal-strength spells otherwise need not publish a changed light.
        require_clock_control()?;
        full_e2ef7::advance_qualification_time(Duration::from_secs(3600))?;
        character_prep::await_state(client, "previous light expiry", |client, _| {
            (!lit(client)).then_some(())
        })
        .await?;
    }
    client.take_events();
    let cast = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.into(),
        })
        .await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        return Err(format!("{words} was refused: {cast:?}").into());
    }
    // Require a new own-actor publication even when Great and Ultimate both
    // start at level 8. A still-visible glow from the previous spell is insufficient.
    character_prep::await_state(client, "cast light spatial update", |client, events| {
        let updated = events.iter().any(|event| {
            matches!(event, SessionEvent::WorldSpatialEntities(delta)
            if delta.value.update.iter().any(|entry| entry.entity.identity == own))
        });
        (updated
            && client
                .session_mut()
                .visible_appearances()
                .iter()
                .any(|entry| {
                    entry.entity.entity.identity == own && entry.light == Some((level, 215))
                }))
        .then_some(())
    })
    .await?;
    refresh_scene(client, &mut view, None)?;
    // The shipped Light condition profiles start at 6/8/8 in palette white 215.
    light_at_player(&view, level)
}

fn light_at_player(view: &PlayView, level: u8) -> TestResult {
    let scene = view.scene();
    let tile = scene.view().tile_px() as f32;
    let [x, y] = scene.view().tile_to_screen(view.own());
    let scroll = view
        .camera_offset(std::time::Instant::now())
        .unwrap_or_default();
    let at = [x + tile / 2. - scroll[0], y + tile / 2. - scroll[1]];
    let lighting = &scene.sprites().lighting;
    if lighting.ambient != [40; 3]
        || !lighting.sources.iter().any(|light| {
            light.radius == f32::from(level) * tile
                && light.color == [255; 3]
                && light
                    .position
                    .into_iter()
                    .zip(at)
                    .all(|(a, b)| (a - b).abs() <= 4.)
        })
        || lighting.sample(at).iter().any(|value| *value < 0.97)
    {
        return Err(format!(
            "player glow at {at:?} missing or wrong: {:?}",
            lighting.sources
        )
        .into());
    }
    Ok(())
}

async fn walking_light(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let mut view = view(client)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let at = tile(client.world_spatial().actor_position)?;
    let path = route(world, at, |next| next != at && next.floor == at.floor)
        .ok_or("no reachable same-floor step for the light check")?;
    let direction = *path.first().ok_or("empty light route")?;
    let outcome = client.step(direction).await?;
    if outcome.status != CommandStatus::Accepted || outcome.disposition != StepDisposition::Moved {
        return Err(format!("walking light step refused: {:?}", outcome.disposition).into());
    }
    view.apply(&outcome)?;
    if !view
        .camera_offset(std::time::Instant::now())
        .is_some_and(|offset| offset != [0.; 2])
    {
        return Err("accepted step did not scroll the desktop scene".into());
    }
    light_at_player(&view, 6)
}

async fn follow_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[TownAction],
) -> TestResult<Option<WorldWeather>> {
    let mut weather = None;
    for &action in path {
        let before = tile(client.world_spatial().actor_position)?;
        let (direction, expected) = match action {
            TownAction::Step(direction) => (
                direction,
                destination(world, before, direction).ok_or("route has no planned landing")?,
            ),
            TownAction::OpenDoor { key, step } => {
                let object = use_route_object(client, world, key, true, &mut weather).await?;
                (step, object)
            }
            TownAction::ChangeFloor { key, landing } => {
                use_route_object(client, world, key, false, &mut weather).await?;
                await_route_state(client, "ladder or sewer landing", &mut weather, |client| {
                    (tile(client.world_spatial().actor_position).ok() == Some(landing))
                        .then_some(())
                })
                .await?;
                continue;
            }
        };
        let outcome =
            harness_support::route_step_observed(client, direction, before, expected).await?;
        // On profiles without pacing receipts, use the duration published on the
        // own entity by the accepted movement before sending the next distinct step.
        let motion_ms = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .find(|entry| &entry.entity.identity == entities.own_identity())
                    .and_then(|entry| entry.motion)
                    .map(|motion| motion.step_duration_ms)
            })
            .unwrap_or_default();
        let wait = outcome.step_wait_ms.max(motion_ms);
        if wait > 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(wait)))
                .await?;
        }
        verdict::Harness::global().progress("A13 route step");
    }
    observe_route_weather(&mut weather, client.take_events());
    Ok(weather)
}

fn observe_route_weather(weather: &mut Option<WorldWeather>, events: Vec<SessionEvent>) {
    for event in events {
        if let SessionEvent::WorldWeather(delta) = event {
            *weather = Some(delta.value);
        }
    }
}

async fn await_route_state<T>(
    client: &mut DevClientSession,
    what: &str,
    weather: &mut Option<WorldWeather>,
    mut found: impl FnMut(&mut DevClientSession) -> Option<T>,
) -> TestResult<T> {
    character_prep::await_state(client, what, |client, events| {
        observe_route_weather(weather, events);
        found(client)
    })
    .await
}

async fn use_route_object(
    client: &mut DevClientSession,
    world: &BundleWorld,
    key: u64,
    door: bool,
    weather: &mut Option<WorldWeather>,
) -> TestResult<TilePos> {
    use oteryn_protocol_oteryn::{world_map::MapOrigin, world_object::UseDisposition};
    let (pos, ordinal) =
        crate::map::view::placement_of(key).ok_or("invalid town object placement")?;
    let (appearance, revision, digest) =
        await_route_state(client, "town route map object", weather, |client| {
            let map = client.session_mut().world_map_snapshot()?;
            if map.header.bundle_digest != world.base().digest() {
                return None;
            }
            let cell = map
                .tiles
                .iter()
                .find(|cell| tile(cell.position).ok() == Some(pos))?;
            cell.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal: seen,
                    object_revision,
                } if seen == ordinal => Some((
                    item.appearance_id,
                    object_revision,
                    map.header.bundle_digest,
                )),
                _ => None,
            })
        })
        .await?;
    if door {
        let cell = world
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .ok_or("authored door tile absent")?;
        let closed = cell
            .ids()
            .iter()
            .zip(cell.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))
            .and_then(|(&id, _)| world.facts().base_entry(pos, ordinal, id))
            .ok_or("authored door appearance absent")?
            .appearance_id;
        if crate::map::door::open_of(u32::from(closed)) == Some(u32::from(appearance)) {
            return Ok(pos);
        }
    }
    let mut placement = digest.to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let result = client.use_object(&placement, revision).await?;
    if result.status != CommandStatus::Accepted || result.disposition != UseDisposition::Committed {
        return Err(format!("route object at {pos:?} refused: {result:?}").into());
    }
    Ok(pos)
}

async fn retreat_and_logout(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    if client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        return logout(client).await;
    }
    let at = tile(client.world_spatial().actor_position)?;
    let occupied = visible_blocking_tiles(client);
    let path = town_action_route_avoiding(
        world,
        at,
        |next| {
            world
                .base()
                .tile(next.x, next.y, next.floor)
                .is_some_and(|tile| tile.protection_zone())
        },
        true,
        |next| !occupied.contains(&next),
    )
    .ok_or("no unoccupied route out of combat")?;
    follow_route(client, world, &path).await?;
    // In a protection zone nothing can refresh the lock. Advance its authored
    // duration before sending logout, so an InFight refusal is never repeated.
    require_clock_control()?;
    let rules = oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
        .ok_or("authored attack rules missing")?;
    full_e2ef7::advance_qualification_time(Duration::from_millis(rules.in_fight_ms))?;
    character_prep::await_state(client, "combat lock clear for logout", |client, _| {
        client
            .session_mut()
            .combat_state()
            .filter(|state| !state.in_fight)
            .map(|_| ())
    })
    .await?;
    logout(client).await
}

async fn damage_number(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1;

    let world = full_e2ef7::qualification_world(clients)?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let content = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let mut client =
        connect_world_with_capability(clients, 0xa5, CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
            .await?;
    let seen = tokio::time::timeout(Duration::from_secs(75), async {
        let start = tile(client.world_spatial().actor_position)?;
        let rat = "oteryn:creature.rat";
        let path = authored_spawn_path(world, start, &content.spawns, rat)
            .ok_or("no reachable Rat spawn")?;
        follow_route(&mut client, world, &path).await?;
        let name = creature_sweep::display_name(rat)?;
        let target =
            character_prep::await_state(&mut client, "nearby authored Rat", |client, _| {
                let here = client.world_spatial().actor_position;
                client
                    .world_entities()?
                    .others()
                    .find(|entry| {
                        creature_sweep::creature_named(entry, name)
                            && entry.position.floor == here.floor
                            && entry
                                .position
                                .x
                                .abs_diff(here.x)
                                .max(entry.position.y.abs_diff(here.y))
                                <= 1
                    })
                    .map(|entry| entry.entity)
            })
            .await?;
        draw_hit(&mut client, target).await
    })
    .await
    .unwrap_or_else(|_| Err("Rat damage observation timed out".into()));
    // Retreat from live combat before asking for an ordinary logout.
    let cleanup = retreat_and_logout(&mut client, world).await;
    seen.and(cleanup)
}

async fn attack(
    client: &mut DevClientSession,
    target: Option<&oteryn_dev_client::EntityRef>,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::{self, AttackIntentDisposition};
    let payload = attack::encode_attack_target_intent(target)
        .map_err(|error| format!("attack intent: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        attack::CAPABILITY_ATTACK_V1,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        &payload,
    )
    .await?;
    let disposition = attack::decode_attack_intent_result(&reply.payload)
        .map_err(|error| format!("attack reply: {error:?}, status={:?}", reply.status))?;
    if reply.status != CommandStatus::Accepted || disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack not accepted: {disposition:?}, {:?}", reply.status).into());
    }
    Ok(())
}

async fn draw_hit(
    client: &mut DevClientSession,
    target: oteryn_dev_client::EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        analyser::{AnalyserFact, AnalyserImpact},
        attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes},
        damage_element::DamageElement,
        presentation::{PresentationColor, PresentationEventKind, PresentationValueKind},
    };

    let entities = client.world_entities().ok_or("spatial state missing")?;
    let own = *entities.own_identity();
    let mut target_position = entities
        .get(&target)
        .ok_or("Rat left before attack")?
        .position;
    client.take_events();
    // The Rat moves and a swing can miss, so follow it as a player does.
    let modes = client
        .session_mut()
        .set_fight_modes(&FightModes {
            fight_mode: FightMode::Offensive,
            chase: ChaseMode::Chase,
            secure: true,
        })
        .await?;
    if modes.disposition != AttackIntentDisposition::Ok {
        return Err(format!("chase mode refused: {modes:?}").into());
    }
    attack(client, Some(&target)).await?;

    let (mut hit, mut damage) = (None, None);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    let mut watch = async || -> TestResult<_> {
        loop {
            for event in client.take_events() {
                match event {
                    SessionEvent::Presentation(delta) => {
                        hit = hit.or_else(|| {
                            delta.value.iter().find_map(|event| match event.kind {
                                PresentationEventKind::ValueText {
                                    kind: PresentationValueKind::DamageDealt,
                                    target: victim,
                                    attacker: Some(by),
                                    position,
                                    primary,
                                    ..
                                } if victim == target && by.identity == own => {
                                    Some((event.kind, position, primary, target_position))
                                }
                                _ => None,
                            })
                        });
                    }
                    SessionEvent::WorldSpatialEntities(delta) => {
                        if let Some(entry) = delta
                            .value
                            .update
                            .iter()
                            .chain(&delta.value.enter)
                            .find(|entry| entry.entity == target)
                        {
                            target_position = entry.position;
                        }
                    }
                    SessionEvent::AnalyserAttributedFacts(delta) => {
                        damage = damage.or_else(|| {
                            delta.value.iter().find_map(|entry| match entry.fact {
                                AnalyserFact::Impact(AnalyserImpact::Damage {
                                    value,
                                    element: DamageElement::Physical,
                                }) => Some(u64::from(value.get())),
                                _ => None,
                            })
                        });
                    }
                    _ => {}
                }
            }
            if let Some(seen) = hit.zip(damage) {
                return Ok(seen);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "no Rat hit with its analyser impact in 25 s: hit={hit:?} damage={damage:?}"
                )
                .into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    };
    let seen = watch().await;

    let stopped = attack(client, None).await;
    let ((kind, position, primary, target_position), expected) = seen?;
    stopped?;
    // The starter melee weapon deals physical damage (red). The separately
    // published analyser impact supplies the exact applied amount of the first swing.
    if position != target_position
        || primary.value != expected
        || primary.color != PresentationColor::Red
    {
        return Err(format!("Rat number {primary:?} at {position:?}, expected physical damage {expected} at {target_position:?}").into());
    }
    let quiet = view(client)?;
    let mut drawn = quiet.clone();
    drawn.apply_pushed(&Pushed {
        visuals: vec![kind],
        ..Pushed::default()
    })?;
    if drawn.floor() != position.floor {
        return Err(format!(
            "hit floor {} does not match scene floor {}",
            position.floor,
            drawn.floor()
        )
        .into());
    }
    let scene = drawn.scene();
    let mut hit_tile = drawn.own();
    hit_tile.x = target_position.x;
    hit_tile.y = target_position.y;
    let target_screen = scene.view().tile_to_screen(hit_tile);
    let digits = scene
        .sprites()
        .instances()
        .strip_prefix(quiet.scene().sprites().instances())
        .ok_or("damage cue changed the base scene")?;
    // In the headless desktop scene the compact 3 × 5 number is centered over
    // its tile. Each set bit in the fallback font is a 2-pixel square.
    const INK: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let text = expected.to_string();
    let [x, y] = target_screen;
    let left = x + scene.view().tile_px() as f32 / 2. - (text.len() as f32 * 8. - 2.) / 2.;
    let expected_pixels: Vec<_> = text
        .bytes()
        .enumerate()
        .flat_map(|(digit, ascii)| {
            INK[usize::from(ascii - b'0')]
                .into_iter()
                .enumerate()
                .flat_map(move |(row, bits)| {
                    (0..3)
                        .filter(move |column| bits & (4 >> column) != 0)
                        .map(move |column| {
                            [left + (digit * 8 + column * 2) as f32, (row * 2) as f32]
                        })
                })
        })
        .collect();
    let top = digits
        .iter()
        .map(|quad| quad.position[1])
        .min_by(f32::total_cmp)
        .ok_or("Rat hit drew no number")?;
    let sprites = scene.sprites();
    let upload = sprites.lighting.instance_bytes(sprites.instances());
    let stride = upload.len() / sprites.instances().len();
    // The last four uploaded floats are the linear modulation RGBA. Value text
    // starts fully opaque and emissive even when terrain has night tint.
    let unmodulated = [1f32; 4].map(f32::to_ne_bytes);
    let mut drawn_pixels = upload
        .chunks_exact(stride)
        .skip(sprites.instances().len() - digits.len());
    if !drawn_pixels.all(|pixel| pixel.ends_with(unmodulated.as_flattened())) {
        return Err("Rat damage number lost its color or opacity in the renderer upload".into());
    }
    let atlas = scene.atlas();
    if digits.len() != expected_pixels.len()
        || !(y - 2. ..=y).contains(&top)
        || digits.iter().zip(&expected_pixels).any(|(quad, &[x, dy])| {
            let u = (quad.uv[0] * atlas.width() as f32).floor() as usize;
            let v = (quad.uv[1] * atlas.height() as f32).floor() as usize;
            let index = 4 * (v * atlas.width() as usize + u);
            quad.size != [2.; 2]
                || quad.position != [x, top + dy]
                || atlas.rgba().get(index..index + 4) != Some(&[255, 0, 0, 255])
        })
    {
        return Err(format!(
            "Rat damage {expected} at {position:?} did not draw the centered red digits"
        )
        .into());
    }
    Ok(())
}
