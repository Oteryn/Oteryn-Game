//! S15b — login protection: monster targeting protection after reconnect.
//!
//! Concrete player scenario, derived from the S15b matrix/audit row and its runtime owner:
//! 1. Admit the node-boot character, walk from town to a compiled rat spawn, wait through the
//!    fresh-login window, and require a monster-attributed damage presentation plus a lower HP
//!    delta. This proves that the live monster can perceive and target this character.
//! 2. Lose the real TLS connection and resume it with the native reconnect command. Require the
//!    same session/actor continuity supplied by the shared recovery helper.
//! 3. During the four-second reentry window, send SET_FIGHT_MODES, ATTACK_TARGET and
//!    ATTACK_TARGET(None). Require accepted mode/clear replies, the exact reentry refusal
//!    for a new attack, and no monster-attributed damage or HP loss. After expiry, require
//!    that the same target can be selected and cleared.
//! 4. After the window, require a new monster-attributed damage frame and HP loss. Then send
//!    LOGOUT while in fight and require the server's refusal; retry only until the ordinary
//!    combat lock expires and require an accepted logout.
//! 5. Perform a fresh admission, walk back to a live rat using player STEP commands, require the
//!    fresh-login protection interval to suppress monster damage, then require damage after its
//!    expiry. This re-check proves that logout did not durably retain or extend the reconnect
//!    epoch; only the separately owned fresh-admission window applies.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};

const ROW: &str = "S15b";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err(
            "step=journey observed=timeout-240s need=responsive monster AI and combat-lock expiry"
                .into(),
        ),
    };
    if let Err(error) = &result {
        evidence(&format!("S15B_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario={ROW}.full status={} seconds={:.3}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result
            .err()
            .map(|error| format!(" evidence={}", compact(&error.to_string())))
            .unwrap_or_default(),
    ));
}

fn compact(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_whitespace() {
                '-'
            } else {
                character
            }
        })
        .collect()
}

const EXPIRY_OBSERVATION: Duration = Duration::from_secs(2);
fn reconnect_quiet_window() -> Duration {
    Duration::from_secs(4)
}

fn fresh_quiet_budget(elapsed: Duration) -> Duration {
    Duration::from_micros(
        oteryn_gameplay_entities::carrier::runtime_actor_reentry::FRESH_LOGIN_PROTECTION_MICROS,
    )
    .saturating_sub(elapsed)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // The shared core character stands wherever an earlier row left it.
    reset_core_fixture_position(
        clients,
        ActorPosition {
            x: i32::from(TOWN.x),
            y: i32::from(TOWN.y),
            floor: -i16::from(TOWN.floor),
        },
    )
    .await?;
    let mut client = connect_world(clients, 0x8b).await?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let (monster, own) = actors(&client)?;
    require_damage(
        &mut client,
        monster,
        own,
        Duration::from_secs(20),
        "step=1 baseline targeting",
    )
    .await?;
    evidence("S15B_CHECK step=1 baseline-monster-target PASS");

    let expected = destination(
        world,
        tile(client.world_spatial().actor_position)?,
        StepDirection::West,
    )
    .map(actor_position);
    let resume_started = tokio::time::Instant::now();
    client = client_disconnect_resume::recover(client, clients, expected)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            verdict::context(
                format!("step=2 reconnect observed={error} need=committed CompleteReconnect"),
                error,
            )
        })?;
    let resumed_at = tokio::time::Instant::now();
    if resumed_at.duration_since(resume_started) >= reconnect_quiet_window() {
        return Err(
            "step=3 reentry need=observable-recovery-commit-window-before-protection-expires"
                .into(),
        );
    }
    let (monster, own) = actors(&client)?;
    evidence("S15B_CHECK step=2 committed-reconnect PASS");

    let hp_before_commands = health(&client, own)?;
    player_commands(
        &mut client,
        monster,
        AttackIntentDisposition::ReentryProtected,
    )
    .await?;
    if health(&client, own)? < hp_before_commands {
        return Err("step=3 reentry need=no-monster-damage-during-protected-commands".into());
    }
    let remaining = reconnect_quiet_window().saturating_sub(resume_started.elapsed());
    if remaining.is_zero() {
        return Err("step=3 reentry need=protected-observation-after-native-commands".into());
    }
    require_quiet(
        &mut client,
        monster,
        own,
        remaining,
        "step=3 four-second protection",
    )
    .await?;
    evidence("S15B_CHECK step=3 reentry-refusal-and-monster-suppression PASS");
    require_damage(
        &mut client,
        monster,
        own,
        (resumed_at + reconnect_quiet_window() + EXPIRY_OBSERVATION)
            .saturating_duration_since(tokio::time::Instant::now()),
        "step=4 reentry expiry",
    )
    .await?;

    player_commands(&mut client, monster, AttackIntentDisposition::Ok).await?;
    let refused = client.session_mut().logout().await?;
    if !matches!(
        refused.result,
        Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { .. })
    ) {
        return Err(format!(
            "step=4 combat logout refusal observed={refused:?} need=Refused while in-fight"
        )
        .into());
    }
    retreat_and_logout(&mut client, world).await?;
    evidence("S15B_CHECK step=4 expiry-damage-and-logout-refusal PASS");
    drop(client);

    let admission_started = tokio::time::Instant::now();
    let mut fresh = connect_world(clients, 0x8c).await.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        verdict::context(format!("step=5 fresh admission observed={error}"), error)
    })?;
    let admitted_at = tokio::time::Instant::now();
    // The commit is between the request start and the joined-session receipt.
    // Demand silence only through the earliest possible expiry.
    if admitted_at.duration_since(admission_started) >= fresh_quiet_budget(Duration::ZERO) {
        return Err(
            "step=5 fresh-login need=observable-admission-commit-window-before-protection-expires"
                .into(),
        );
    }
    walk_during_fresh_protection(&mut fresh, world, &metadata.spawns, admission_started).await?;
    let (monster, own) = actors(&fresh)?;
    let remaining = fresh_quiet_budget(admission_started.elapsed());
    if remaining.is_zero() {
        return Err(
            "step=5 fresh-login need=reachable-rat-within-admission-protection-window".into(),
        );
    }
    require_quiet(
        &mut fresh,
        monster,
        own,
        remaining,
        "step=5 fresh-login protection",
    )
    .await?;
    require_damage(
        &mut fresh,
        monster,
        own,
        (admitted_at + fresh_quiet_budget(Duration::ZERO) + EXPIRY_OBSERVATION)
            .saturating_duration_since(tokio::time::Instant::now()),
        "step=5 fresh-login expiry",
    )
    .await?;
    evidence("S15B_CHECK step=5 fresh-admission-window-not-reentry-epoch PASS");
    retreat_and_logout(&mut fresh, world).await
}

async fn walk_during_fresh_protection(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    admitted_at: tokio::time::Instant,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let path = hunt_approach_route(world, here, "oteryn:creature.rat", |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && spawns.sources.iter().any(|source| {
                source.floor == at.floor
                    && source.points.iter().any(|point| {
                        spawns
                            .creatures
                            .get(point.creature as usize)
                            .is_some_and(|creature| creature.key == "oteryn:creature.rat")
                            && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) == 1
                    })
            })
    })
    .ok_or("step=5 fresh-login need=walkable-route-to-rat")?;
    let entities = client
        .world_entities()
        .ok_or("step=5 fresh-login need=entity-snapshot")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("step=5 fresh-login need=own-actor")?;
    let before = health(client, own)?;
    for action in path {
        let budget = fresh_quiet_budget(admitted_at.elapsed());
        if budget.is_zero() {
            return Err("step=5 fresh-login route exceeded the protection window".into());
        }
        let next = match action {
            TownAction::Step(direction) => {
                let landing = destination(
                    world,
                    tile(client.world_spatial().actor_position)?,
                    direction,
                )
                .ok_or("step=5 route no longer has a STEP landing")?;
                Some((direction, landing))
            }
            _ => tokio::time::timeout(budget, use_town_action(client, world, action))
                .await
                .map_err(|_| "step=5 fresh-login route exceeded the protection window")??,
        };
        if let Some((direction, expected)) = next {
            let outcome = tokio::time::timeout(
                fresh_quiet_budget(admitted_at.elapsed()),
                client.step_retrying(direction),
            )
            .await
            .map_err(|_| "step=5 fresh-login route exceeded the protection window")??;
            if outcome.disposition != StepDisposition::Moved
                || tile(client.world_spatial().actor_position)? != expected
            {
                return Err(format!(
                    "step=5 fresh-login STEP did not reach the rat route: {outcome:?}"
                )
                .into());
            }
            verdict::Harness::global().progress("walk");
        }
        let lost_health = health(client, own)? < before;
        let saw_damage = client
            .take_events()
            .iter()
            .any(|event| incoming_damage(event, None, own));
        if lost_health || saw_damage {
            return Err("step=5 fresh-login observed=damage-during-route-to-rat".into());
        }
    }
    Ok(())
}

/// Leaves the fight for a protection zone first, so no creature renews the in-fight lock.
pub(super) async fn retreat_and_logout(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    retreat_to_protection_zone(client, world).await?;
    logout_after_combat(client).await
}

/// Walks to the nearest reachable protection zone, so no creature renews the in-fight lock.
pub(super) async fn retreat_to_protection_zone(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let protected = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
    };
    // The rat stands on one way out: plan a plain walk around every visible body first.
    let occupied = visible_blocking_tiles(client);
    if let Some(path) = route_avoiding(world, from, protected, |at| !occupied.contains(&at)) {
        walk(client, world, &path).await?;
    } else {
        let refuge = town_action_route(world, from, protected, true)
            .ok_or("step=logout-lock need=walkable-protection-zone-to-break-rat-aggro")?;
        walk_town_actions(client, world, &refuge).await?;
    }
    Ok(())
}

fn actor_position(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

fn actors(client: &DevClientSession) -> TestResult<(EntityRef, EntityRef)> {
    let entities = client
        .world_entities()
        .ok_or("step=setup observed=missing entity snapshot")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("step=setup observed=own actor absent")?;
    let here = client.world_spatial().actor_position;
    let monster = entities
        .iter()
        .filter(|entry| entry.kind == EntityKind::Creature && entry.position.floor == here.floor)
        .min_by_key(|entry| {
            entry
                .position
                .x
                .abs_diff(here.x)
                .max(entry.position.y.abs_diff(here.y))
        })
        .map(|entry| entry.entity)
        .ok_or("step=setup observed=no visible monster")?;
    Ok((monster, own))
}

async fn player_commands(
    client: &mut DevClientSession,
    monster: EntityRef,
    expected: AttackIntentDisposition,
) -> TestResult {
    let modes = FightModes {
        fight_mode: FightMode::Defensive,
        chase: ChaseMode::Stand,
        secure: true,
    };
    let modes_reply = client.session_mut().set_fight_modes(&modes).await?;
    if modes_reply.disposition != AttackIntentDisposition::Ok {
        return Err(
            format!("step=3 command=SET_FIGHT_MODES observed={modes_reply:?} need=Ok").into(),
        );
    }
    let attack = client.session_mut().attack_target(Some(&monster)).await?;
    if attack.disposition != expected {
        return Err(format!("step=attack-target observed={attack:?} need={expected:?}").into());
    }
    let target = (expected == AttackIntentDisposition::Ok).then_some(monster);
    if client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.target != target || state.modes != modes)
    {
        return Err(
            format!("step=attack-target observed=wrong-combat-state need=target-{target:?}-and-modes-{modes:?}").into(),
        );
    }
    let clear = client.session_mut().attack_target(None).await?;
    if clear.disposition != AttackIntentDisposition::Ok
        || client
            .session_mut()
            .combat_state()
            .is_none_or(|state| state.target.is_some())
    {
        return Err(format!(
            "step=3 command=ATTACK_TARGET(None) observed={clear:?} need=Ok plus cleared delta"
        )
        .into());
    }
    Ok(())
}

fn monster_damage(event: &SessionEvent, monster: EntityRef, own: EntityRef) -> bool {
    incoming_damage(event, Some(monster), own)
}

fn incoming_damage(
    event: &SessionEvent,
    attacker_filter: Option<EntityRef>,
    own: EntityRef,
) -> bool {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    matches!(event, SessionEvent::Presentation(delta) if delta.value.iter().any(|event|
        matches!(&event.kind, PresentationEventKind::ValueText { target, attacker: Some(attacker), primary, .. }
            if *target == own && attacker_filter.is_none_or(|wanted| wanted == *attacker) && primary.value > 0)))
}

fn health(client: &DevClientSession, own: EntityRef) -> TestResult<u8> {
    let entry = client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity == own))
        .ok_or("observed=own actor left entity snapshot")?;
    match entry.detail {
        EntityDetail::Actor { health_percent, .. } => Ok(health_percent),
        _ => Err("observed=own actor has no health delta".into()),
    }
}

async fn require_quiet(
    client: &mut DevClientSession,
    monster: EntityRef,
    own: EntityRef,
    duration: Duration,
    step: &str,
) -> TestResult {
    let before = health(client, own)?;
    let deadline = tokio::time::Instant::now() + duration;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        if client
            .take_events()
            .iter()
            .any(|event| monster_damage(event, monster, own))
            || health(client, own)? < before
        {
            return Err(format!("{step} observed=monster damage/HP loss before protection deadline need=no eligible monster target").into());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

async fn require_damage(
    client: &mut DevClientSession,
    monster: EntityRef,
    own: EntityRef,
    duration: Duration,
    step: &str,
) -> TestResult {
    let before = health(client, own)?;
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
    Err(format!("{step} observed=damage-frame:{frame},hp-before:{before},hp-after:{} need=monster-attributed damage frame and lower HP", health(client, own)?).into())
}

async fn logout_after_combat(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let reply = client.session_mut().logout().await?;
        match reply.result {
            Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) => return Ok(()),
            Some(
                oteryn_protocol_oteryn::logout::LogoutResult::InFight { .. }
                | oteryn_protocol_oteryn::logout::LogoutResult::Busy,
            ) if tokio::time::Instant::now() < deadline => {
                client.service_liveness(Duration::from_millis(250)).await?;
            }
            _ => {
                return Err(format!(
                    "step=4 eventual logout observed={reply:?} need=Accepted after combat expiry"
                )
                .into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_time_does_not_extend_fresh_login_protection() {
        assert_eq!(
            fresh_quiet_budget(Duration::from_secs(8)),
            Duration::from_secs(2)
        );
        assert_eq!(fresh_quiet_budget(Duration::from_secs(10)), Duration::ZERO);
    }

    #[test]
    fn evidence_is_one_token() {
        assert_eq!(compact("step=3 missing delta"), "step=3-missing-delta");
    }
}

#[test]
fn reconnect_observation_covers_the_last_second() {
    assert_eq!(reconnect_quiet_window(), Duration::from_secs(4));
}

#[test]
fn expiry_observation_is_bounded_to_one_attack_interval() {
    assert_eq!(EXPIRY_OBSERVATION, Duration::from_secs(2));
}
