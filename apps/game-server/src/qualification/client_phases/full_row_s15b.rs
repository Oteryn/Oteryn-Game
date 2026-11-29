//! S15b — login protection: monster targeting protection after reconnect.
//!
//! Concrete player scenario, derived from the S15b matrix/audit row and its runtime owner:
//! 1. Admit the node-boot character, walk out of town protection and place a Rat with the
//!    qualification spawn fixture. After fresh-login protection expires, require a damage
//!    frame attributed to that Rat and an HP loss.
//! 2. Lose the real TLS connection and resume it with the native reconnect command. Require the
//!    same session/actor continuity supplied by the shared recovery helper.
//! 3. During the four-second reentry window, send SET_FIGHT_MODES, ATTACK_TARGET and
//!    ATTACK_TARGET(None). Require accepted mode/clear replies, the exact reentry refusal
//!    for a new attack, and no monster-attributed damage or HP loss. After expiry, require
//!    that the same target can be selected and cleared.
//! 4. After the window, require a new monster-attributed damage frame and HP loss. Then send
//!    LOGOUT while in fight and require the server's refusal; wait for the ordinary combat
//!    lock to expire and require an accepted logout on the first request.
//! 5. Freshly admit at the saved tile, observe the stationary login window, then
//!    return to the exact Rat and require damage after its
//!    expiry. This re-check proves that logout did not durably retain or extend the reconnect
//!    epoch; only the separately owned fresh-admission window applies.
use super::*;
use client_row_s15b::{Collateral, walk_s15b};
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};

const ROW: &str = "S15b";
const JOURNEY_TIMEOUT: Duration = Duration::from_secs(240);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        JOURNEY_TIMEOUT,
        verdict::observe(oteryn_dev_client::native_session::trace_client_frames(
            journey(clients),
        )),
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err(format!(
            "step=journey observed=timeout-{}s need=responsive monster AI and combat-lock expiry",
            JOURNEY_TIMEOUT.as_secs()
        )
        .into()),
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

const COMBAT_STATE_OBSERVATION: Duration = Duration::from_secs(2);
// Canary 99902524 src/creatures/creature.hpp:47 (think) and
// data-otservbr-global/monster/mammals/rat.lua:86 (melee).
const EXPIRY_OBSERVATION: Duration = Duration::from_millis(1_000 + 2_000);
fn reconnect_quiet_window() -> Duration {
    Duration::from_secs(4)
}

fn fresh_quiet_budget(elapsed: Duration) -> Duration {
    // Global 9.50 grants ten seconds of invisibility while the player is idle.
    Duration::from_secs(10).saturating_sub(elapsed)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0x8b).await?;
    let mut pending_collateral = Collateral::default();
    pending_collateral.require_admission_capacity(&mut client).await?;
    let pending_landing = destination(
        world,
        tile(client.world_spatial().actor_position)?,
        StepDirection::West,
    )
    .ok_or("step=2 pending STEP requires a real landing")?;
    client = client_disconnect_resume::recover_checked(
        client,
        clients,
        ActorPosition {
            x: i32::from(pending_landing.x),
            y: i32::from(pending_landing.y),
            floor: -i16::from(pending_landing.floor),
        },
        &mut pending_collateral,
    )
    .await?;
    require_fresh_step_cancellation(client.join_snapshot().game_session_id.as_bytes())?;
    logout_checked(&mut pending_collateral, &mut client, clients.url).await?;
    drop(client);
    let mut client = connect_world(clients, 0x8d).await?;
    let mut collateral = Collateral::default();
    collateral.require_admission_capacity(&mut client).await?;
    stow_equipment(&mut client).await?;
    // Establish the baseline after the deliberate setup moves.
    client.take_events();
    let mut durability = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::PgConnection::connect(clients.url),
    )
    .await??;
    let durable_before = client_row_s15b::durable_inventory(&mut durability, clients).await?;
    let (monster, _) = approach_rat(&mut collateral, &mut client, world).await?;
    require_attribution(&client)?;
    require_damage(
        &mut collateral,
        &mut client,
        monster,
        Duration::from_secs(20),
        "step=1 baseline targeting",
    )
    .await?;
    evidence("S15B_CHECK step=1 baseline-monster-target PASS");

    collateral.take_checked_events(&mut client)?;
    let (recovered, resume_joined) = client_disconnect_resume::recover_idle(client, clients)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            verdict::context(
                format!("step=2 reconnect observed={error} need=committed CompleteReconnect"),
                error,
            )
        })?;
    client = recovered;
    let protected_hp = health(&client)?;
    require_attribution(&client)?;
    evidence("S15B_CHECK step=2 committed-reconnect PASS");

    player_commands(
        &mut client,
        monster,
        AttackIntentDisposition::ReentryProtected,
    )
    .await?;

    let reentry_expiry = require_owner_protection_evidence(
        &mut collateral,
        &mut client,
        monster,
        world,
        resume_joined + reconnect_quiet_window(),
        "reentry_protection",
        4_000_000,
        false,
        protected_hp,
    )
    .await?;
    evidence("S15B_CHECK step=3 reentry-refusal-and-monster-suppression PASS");

    player_commands(&mut client, monster, AttackIntentDisposition::Ok).await?;
    require_damage(
        &mut collateral,
        &mut client,
        monster,
        Duration::from_secs(20),
        "step=4 post-expiry client damage",
    )
    .await?;
    let refused = client.session_mut().logout().await?;
    let Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { retry_after_ms }) =
        refused.result
    else {
        return Err(
            format!("step=4 combat logout refusal observed={refused:?} need=InFight").into(),
        );
    };
    evidence(&format!(
        "S15B_FULL_REFUSAL outcome=InFight command_id={} server_sequence={} retry_after_ms={retry_after_ms}",
        refused.command_id, refused.result_server_sequence
    ));
    let resumed_session = client.join_snapshot().game_session_id;
    let lock = client_row_s15b::require_exact_logout_lock(
        resumed_session.as_bytes(),
        retry_after_ms,
        None,
    )?;
    require_post_expiry_lock(resumed_session.as_bytes(), monster, reentry_expiry, lock)?;
    let fight_tile = tile(client.world_spatial().actor_position)?;
    retreat(&mut collateral, &mut client, world).await?;
    // Hold in refuge until the served lock clears. An aggressor can follow a
    // player who immediately leaves refuge, even if it is briefly out of view.
    wait_combat_clear(&mut collateral, &mut client).await?;
    let aggressors = logout_aggressors(resumed_session.as_bytes())?;
    let occupied = client.world_entities().ok_or("missing served entity view")?;
    let threats = occupied.iter()
        .filter(|entry| aggressors.contains(&(uuid_text(&entry.entity.identity), entry.entity.generation)))
        .map(|entry| tile(entry.position))
        .collect::<TestResult<Vec<_>>>()?;
    let occupied_tiles = occupied.iter()
        .filter_map(|entry| tile(entry.position).ok())
        .collect::<Vec<_>>();
    let outside = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| {
            at.floor == fight_tile.floor
                && at.x.abs_diff(fight_tile.x).max(at.y.abs_diff(fight_tile.y)) >= 12
                && world.base().tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone() && !tile.no_logout())
                && threats.iter().all(|threat| at.floor != threat.floor
                    || at.x.abs_diff(threat.x).max(at.y.abs_diff(threat.y)) >= 12)
        },
        |at| !occupied_tiles.contains(&at),
    )
    .ok_or("step=4 no reachable outside logout tile away from aggressors")?;
    walk_s15b(&mut collateral, &mut client, world, &outside).await?;
    require_aggressors_out_of_view(&client, resumed_session.as_bytes())?;
    wait_combat_clear(&mut collateral, &mut client).await?;
    require_aggressors_out_of_view(&client, resumed_session.as_bytes())?;
    let saved_position = client.world_spatial().actor_position;
    logout_checked(&mut collateral, &mut client, clients.url).await?;
    require_outside_expiry(resumed_session.as_bytes(), lock)?;
    let released =
        client_row_s15b::observe_logout_session(&mut durability, resumed_session.as_bytes())
            .await?;
    if released.0 != 3 || released.1 {
        return Err(format!("step=4 accepted logout lacks terminal release: {released:?}").into());
    }
    evidence("S15B_CHECK step=4 expiry-damage-and-logout-refusal PASS");
    drop(client);

    let admission_started = tokio::time::Instant::now();
    let mut fresh = connect_world(clients, 0x8c).await.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        verdict::context(format!("step=5 fresh admission observed={error}"), error)
    })?;
    let admitted_at = tokio::time::Instant::now();
    collateral.require_admission_capacity(&mut fresh).await?;
    if !fresh
        .inventory()
        .is_some_and(|view| view.equipment.is_empty())
    {
        return Err("step=5 fresh-login need=unarmoured-fixture-retained-on-relog".into());
    }
    if client_row_s15b::durable_inventory(&mut durability, clients).await? != durable_before {
        return Err("step=5 fresh-login durable inventory or nested containment changed".into());
    }
    let fresh_session = fresh.join_snapshot().game_session_id;
    let fresh_owner =
        client_row_s15b::observe_logout_session(&mut durability, fresh_session.as_bytes()).await?;
    if fresh_session == resumed_session
        || fresh.world_spatial().actor_position != saved_position
        || fresh_owner != (2, true, false)
    {
        return Err(format!(
            "step=5 fresh identity, exact saved tile or loss epoch mismatch: {fresh_owner:?}"
        )
        .into());
    }
    require_fresh_owner_epoch(fresh_session.as_bytes())?;
    if admitted_at.duration_since(admission_started) >= fresh_quiet_budget(Duration::ZERO) {
        return Err("step=5 missing observable fresh-login protection window".into());
    }
    require_attribution(&fresh)?;
    require_quiet(
        &mut collateral,
        &mut fresh,
        monster,
        fresh_quiet_budget(admission_started.elapsed()),
        "step=5 stationary fresh-login protection",
    )
    .await?;
    fresh
        .service_liveness(fresh_quiet_budget(admitted_at.elapsed()))
        .await?;
    collateral.take_checked_events(&mut fresh)?;
    let return_route = route(world, tile(fresh.world_spatial().actor_position)?, |at| at == fight_tile)
        .ok_or("step=5 no map route back to the pinned Rat arena")?;
    for direction in return_route {
        if fresh.world_entities().is_some_and(|view| view.get(&monster).is_some()) {
            break;
        }
        walk_s15b(&mut collateral, &mut fresh, world, &[direction]).await?;
    }
    approach_exact_rat(&mut collateral, &mut fresh, world, monster).await?;
    require_damage(
        &mut collateral,
        &mut fresh,
        monster,
        Duration::from_secs(20),
        "step=5 fresh-login post-expiry client damage",
    )
    .await?;
    evidence("S15B_CHECK step=5 fresh-admission-window-not-reentry-epoch PASS");
    retreat_and_logout(&mut collateral, &mut fresh, world, clients.url).await
}

// Global reference: https://tibia.fandom.com/wiki/Updates/9.50#Anti-kick_feature
fn require_fresh_step_cancellation(session: &[u8; 16]) -> TestResult {
    use client_row_s15b::{owner_field as field, read_owner_log};
    let log = read_owner_log()?;
    let session = uuid_text(session);
    let mut lines = log.lines().filter(|line| field(line, "session") == Some(session.as_str()));
    let window = lines.find(|line| field(line, "event") == Some("fresh_login_protection"))
        .ok_or("missing fresh login window before STEP")?;
    let mut cancelled = lines.filter(|line| field(line, "event") == Some("fresh_login_protection_cancelled"));
    let line = cancelled.next().ok_or("accepted STEP did not cancel fresh login protection")?;
    let timestamp = |line, key| -> TestResult<u64> { Ok(field(line, key).ok_or(key)?.parse()?) };
    let start = timestamp(window, "start_us")?;
    let expiry = timestamp(window, "expiry_us")?;
    let at = timestamp(line, "owner_us")?;
    if expiry.checked_sub(start) != Some(10_000_000)
        || field(line, "action") != Some("step")
        || timestamp(line, "expiry_us")? != expiry
        || !(start..expiry).contains(&at)
        || cancelled.next().is_some()
    {
        return Err(format!("invalid early cancellation: {window} {line}").into());
    }
    evidence(&format!("S15B_FRESH_EARLY_CANCEL {line}"));
    Ok(())
}

fn require_fresh_owner_epoch(session: &[u8; 16]) -> TestResult {
    use client_row_s15b::{owner_field as field, read_owner_log};
    let log = read_owner_log()?;
    let session = uuid_text(session);
    let mut fresh = None;
    for line in log
        .lines()
        .filter(|line| field(line, "session") == Some(&session))
    {
        match field(line, "event") {
            Some("reentry_protection") => {
                return Err(format!("step=5 stale reentry interval: {line}").into());
            }
            Some("fresh_login_protection") if fresh.is_none() => fresh = Some(line),
            Some("fresh_login_protection") => {
                return Err("step=5 duplicate fresh protection interval".into());
            }
            _ => {}
        }
    }
    let line = fresh.ok_or("step=5 missing fresh owner interval")?;
    let start: u64 = field(line, "start_us")
        .ok_or("missing fresh start")?
        .parse()?;
    let expiry: u64 = field(line, "expiry_us")
        .ok_or("missing fresh expiry")?
        .parse()?;
    if expiry.checked_sub(start) != Some(10_000_000) {
        return Err(format!("step=5 incorrect fresh owner interval: {line}").into());
    }
    evidence(&format!("S15B_FRESH_OWNER {line}"));
    Ok(())
}

fn require_outside_expiry(session: &[u8; 16], lock: u64) -> TestResult {
    use client_row_s15b::{owner_field as field, read_owner_log};
    let log = read_owner_log()?;
    let session = uuid_text(session);
    let mut decisions = log.lines().filter(|line| {
        field(line, "session") == Some(&session)
            && field(line, "event") == Some("logout_outside_clear")
    });
    let line = decisions
        .next()
        .ok_or("step=4 missing outside-zone logout decision")?;
    let at: u64 = field(line, "owner_us")
        .ok_or("missing outside logout timestamp")?
        .parse()?;
    if decisions.next().is_some() || at < lock {
        return Err(
            format!("step=4 logout before ordinary expiry or duplicate decision: {line}").into(),
        );
    }
    evidence(&format!(
        "S15B_OUTSIDE_EXPIRY previous_lock_us={lock} {line}"
    ));
    Ok(())
}

fn lock_matches_post_expiry(expiry: u64, hit: Option<u64>, swing: Option<u64>, lock: u64) -> bool {
    hit.is_some_and(|at| at >= expiry && Some(at) <= swing)
        && swing.and_then(|at| at.checked_add(60_000_000)) == Some(lock)
}

fn require_post_expiry_lock(
    session: &[u8; 16],
    rat: EntityRef,
    expiry: u64,
    lock: u64,
) -> TestResult {
    use client_row_s15b::{owner_field as field, read_owner_log};
    let log = read_owner_log()?;
    let session = uuid_text(session);
    let rat_id = uuid_text(&rat.identity);
    let generation = rat.generation.to_string();
    let mut last_swing = None;
    let mut post_expiry_hit = None;
    let decision = log
        .lines()
        .find(|line| {
            field(line, "session") == Some(&session)
                && field(line, "event") == Some("logout_pve_lock")
        })
        .ok_or("step=4 missing lock decision")?;
    let decided: u64 = field(decision, "owner_us")
        .ok_or("missing lock timestamp")?
        .parse()?;
    for line in log.lines().filter(|line| {
        field(line, "session") == Some(&session)
            && field(line, "attacker") == Some(&rat_id)
            && field(line, "generation") == Some(&generation)
            && field(line, "event") == Some("monster_melee_swing")
    }) {
        let at: u64 = field(line, "owner_us")
            .ok_or("missing swing timestamp")?
            .parse()?;
        if at >= expiry && at <= decided {
            match field(line, "outcome") {
                Some("hit") => {
                    post_expiry_hit = post_expiry_hit.max(Some(at));
                    last_swing = last_swing.max(Some(at));
                }
                Some("zero_roll" | "blocked_or_miss") => last_swing = last_swing.max(Some(at)),
                _ => {}
            }
        }
    }
    if !lock_matches_post_expiry(expiry, post_expiry_hit, last_swing, lock) {
        return Err(format!("step=4 lock lacks post-expiry Rat damage or is stale: {decision} last_swing={last_swing:?}").into());
    }
    evidence(&format!(
        "S15B_POST_EXPIRY_LOCK last_swing={last_swing:?} {decision}"
    ));
    Ok(())
}

async fn require_owner_protection_evidence(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    rat: EntityRef,
    world: &BundleWorld,
    latest_expiry: tokio::time::Instant,
    protection_event: &str,
    duration_us: u64,
    expiry_inclusive: bool,
    protected_hp: u32,
) -> TestResult<u64> {
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let attacker = uuid_text(&rat.identity);
    let generation = rat.generation.to_string();
    fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
        line.split_whitespace()
            .filter_map(|token| token.split_once('='))
            .find_map(|(key, value)| (key == name).then_some(value))
    }
    loop {
        let events = collateral.take_checked_events(client)?;
        let log = std::fs::read_to_string(&path)?;
        let lines = || {
            log.lines()
                .filter(|line| field(line, "session") == Some(session.as_str()))
        };
        let mut windows = lines().filter(|line| field(line, "event") == Some(protection_event));
        let window = windows
            .next()
            .ok_or_else(|| format!("missing owner interval for {protection_event}"))?;
        let number =
            |line: &str, key| -> TestResult<u64> { Ok(field(line, key).ok_or(key)?.parse()?) };
        let start = number(window, "start_us")?;
        let expiry = number(window, "expiry_us")?;
        if windows.next().is_some()
            || field(window, "trace").is_none()
            || expiry.checked_sub(start) != Some(duration_us)
        {
            return Err(format!("invalid {protection_event} interval: {window}").into());
        }
        let pinned = |line: &&str| {
            field(line, "attacker") == Some(attacker.as_str())
                && field(line, "generation") == Some(generation.as_str())
        };
        let mut frames = Vec::new();
        let mut attempts = Vec::new();
        for line in lines().filter(pinned) {
            match field(line, "event") {
                Some("rat_owner_frame") => {
                    let owner_us = number(line, "owner_us")?;
                    if owner_us >= start {
                        frames.push((owner_us, line));
                    }
                }
                Some("monster_melee_swing") => {
                    let owner_us = number(line, "owner_us")?;
                    if owner_us >= start {
                        attempts.push((owner_us, line));
                    }
                }
                _ => {}
            }
        }
        let emit = || {
            evidence(&format!("S15B_OWNER_PROTECTION {window}"));
            let mut previous_target = None;
            for &(_, frame) in &frames {
                let target = field(frame, "target");
                if target != previous_target {
                    evidence(&format!("S15B_RAT_TARGET {frame}"));
                    previous_target = target;
                }
                evidence(&format!("S15B_RAT_FRAME {frame}"));
            }
            for &(_, attempt) in &attempts {
                evidence(&format!("S15B_SWING {attempt}"));
            }
        };
        let first = attempts.first().copied();
        if first.is_none()
            && (health(client)? < protected_hp
                || events
                    .iter()
                    .any(|event| incoming_damage(event, Some(rat)) > 0))
        {
            return Err("step=3 client observed damage without a post-protection Rat swing".into());
        }
        if let Some((owner_us, swing)) = first
            && (owner_us < expiry || (expiry_inclusive && owner_us == expiry))
        {
            emit();
            return Err(
                format!("{protection_event} Rat swung at the protected player: {swing}").into(),
            );
        }
        // Global 9.50 specifies renewed visibility, without a targeting cadence.
        // Crystal 201189f8 monster.cpp:475 and :1169 select on move or think.
        let acquisition = frames.iter().find_map(|&(at, frame)| {
            (at >= expiry && field(frame, "target") == Some("player")).then_some(at)
        });
        let mut bound_us = EXPIRY_OBSERVATION.as_micros() as u64;
        let mut distance_at_expiry = None;
        let mut steps = 0;
        let mut advanced = false;
        if let Some(index) = frames.iter().rposition(|(at, _)| *at <= expiry) {
            let (_, baseline) = frames[index];
            let player =
                evidence_tile(field(baseline, "player").ok_or("player position missing")?)?;
            let mut rat = evidence_tile(field(baseline, "rat").ok_or("Rat position missing")?)?;
            let distance = rat_distance(player, rat)?;
            distance_at_expiry = Some(distance);
            let mut arrived = distance <= 1;
            let mut translation = number(baseline, "translation")?;
            for &(at, frame) in &frames[index + 1..] {
                if first.is_some_and(|(swing_at, _)| at > swing_at) {
                    break;
                }
                if acquisition.is_some_and(|acquired| at.saturating_sub(acquired) > bound_us) {
                    advanced = true;
                    break;
                }
                let current_player =
                    evidence_tile(field(frame, "player").ok_or("player position missing")?)?;
                if current_player != player {
                    emit();
                    return Err(format!("player moved after protection expiry: {frame}").into());
                }
                let next = evidence_tile(field(frame, "rat").ok_or("Rat position missing")?)?;
                let revision = number(frame, "translation")?;
                if revision != translation {
                    if !cardinal_neighbor(rat, next.x, next.y, next.floor) {
                        emit();
                        return Err(format!(
                            "pinned Rat movement evidence is not one cardinal step: {frame}"
                        )
                        .into());
                    }
                    if !arrived {
                        bound_us +=
                            rat_step_us(world.base().ground_speed(next.x, next.y, next.floor))
                                .ok_or("Rat step lacks ground speed")?;
                        steps += 1;
                        arrived = rat_distance(player, next)? <= 1;
                    }
                } else if next != rat {
                    emit();
                    return Err(format!(
                        "Rat position changed without a movement revision: {frame}"
                    )
                    .into());
                }
                rat = next;
                translation = revision;
            }
            if let Some((owner_us, swing)) = first
                && acquisition.is_some_and(|acquired| {
                    owner_us >= acquired && owner_us - acquired <= bound_us
                })
                && arrived
                && matches!(
                    field(swing, "outcome"),
                    Some("zero_roll" | "blocked_or_miss" | "hit")
                )
            {
                emit();
                evidence(&format!(
                    "S15B_RAT_EXPIRY session={session} attacker={attacker} generation={generation} expiry_us={expiry} distance={distance} steps={steps} bound_us={bound_us} frame={baseline}"
                ));
                return Ok(expiry);
            }
        }
        // One extra sampling interval lets the owner furnish a frame beyond the
        // bound. It grants no additional time to a swing or a movement step.
        let deadline = latest_expiry + Duration::from_secs(10)
            + Duration::from_micros(bound_us) + Duration::from_secs(1);
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if (advanced && first.is_some()) || remaining.is_zero() {
            emit();
            let classification = if distance_at_expiry == Some(1) && (advanced || first.is_some()) {
                "BLOCKER-SERVER"
            } else {
                "FAIL"
            };
            return Err(format!(
                "{classification} no qualifying pinned Rat swing expiry_us={expiry} distance={distance_at_expiry:?} steps={steps} bound_us={bound_us}: {window}"
            ).into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

fn evidence_tile(value: &str) -> TestResult<TilePos> {
    let mut fields = value.split('_');
    let x = fields.next().ok_or("missing x")?.parse()?;
    let y = fields.next().ok_or("missing y")?.parse()?;
    let z: i8 = fields.next().ok_or("missing floor")?.parse()?;
    if !(0..=15).contains(&z) {
        return Err("Rat owner frame floor outside the bundle coordinate range".into());
    }
    let floor = -z;
    if fields.next().is_some() {
        return Err("extra coordinate in Rat owner frame".into());
    }
    Ok(TilePos { x, y, floor })
}

fn rat_distance(player: TilePos, rat: TilePos) -> TestResult<u16> {
    if player.floor != rat.floor {
        return Err("pinned Rat is on a different floor".into());
    }
    Ok(player.x.abs_diff(rat.x).max(player.y.abs_diff(rat.y)))
}

fn rat_step_us(ground_speed: u16) -> Option<u64> {
    // Canary 99902524 rat.lua:37 gives 67. The donor speed formula
    // (content/movement/step_speed_v1.json:3-4) gives a step speed of 172.
    // Canary creature.cpp:1618-1620 divides by step speed and rounds to
    // SERVER_BEAT (50 ms). Only pre-adjacency cardinal steps earn time.
    const DONOR_RAT_STEP_SPEED: u64 = 172;
    const SERVER_BEAT_MS: u64 = 50;
    (ground_speed > 0).then(|| {
        let raw_ms = 1000 * u64::from(ground_speed) / DONOR_RAT_STEP_SPEED;
        raw_ms.div_ceil(SERVER_BEAT_MS) * SERVER_BEAT_MS * 1000
    })
}

async fn stow_equipment(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome};

    // Remove mitigation as a possible explanation for an otherwise legal zero-damage swing.
    let equipment = client
        .inventory()
        .ok_or("step=setup need=equipment-view")?
        .equipment
        .clone();
    for entry in equipment {
        let moved = client
            .move_item(&ItemMoveIntent {
                source: entry.item.handle,
                destination: ItemMoveDestination::MainBackpack,
            })
            .await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("step=setup could not stow {:?}: {moved:?}", entry.slot).into());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !client
        .inventory()
        .is_some_and(|view| view.equipment.is_empty())
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=setup need=served-unarmoured-combat-character".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    Ok(())
}

async fn approach_rat(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<(EntityRef, TilePos)> {
    let started = tokio::time::Instant::now();
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        unprotected(world, at)
    })
    .ok_or("step=setup need=walkable-unprotected-tile")?;
    walk_s15b(collateral, client, world, &path).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let spawn = request_spawn(session, "oteryn:creature.rat".into())
        .await
        .map_err(|error| format!("step=setup Rat fixture refused: {error}"))?;
    let rat = parse_spawned_entity(&spawn)?;
    evidence(&format!(
        "mechanic=S15b.full fixture=FIXTURE_PLACEMENT creature=oteryn:creature.rat entity={rat:?}"
    ));
    let visible_by = tokio::time::Instant::now() + Duration::from_secs(5);
    while !client
        .world_entities()
        .is_some_and(|view| view.get(&rat).is_some())
    {
        if tokio::time::Instant::now() >= visible_by {
            return Err("step=setup need=exact-spawned-Rat-visible".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let (here, target) = approach_exact_rat(collateral, client, world, rat).await?;
    evidence(&format!(
        "S15B_TARGET actor={here:?} rat={target:?} distance=1 approach_seconds={:.3}",
        started.elapsed().as_secs_f64()
    ));
    Ok((rat, here))
}

async fn approach_exact_rat(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    world: &BundleWorld,
    rat: EntityRef,
) -> TestResult<(TilePos, TilePos)> {
    for _ in 0..32 {
        let here = tile(client.world_spatial().actor_position)?;
        let target = client
            .world_entities()
            .and_then(|entities| entities.iter().find(|entry| entry.entity == rat))
            .ok_or("S15b rat left the served entity view")?;
        let target = tile(target.position)?;
        let path = route_avoiding(
            world,
            here,
            |at| cardinal_neighbor(at, target.x, target.y, target.floor) && unprotected(world, at),
            |at| at != target,
        )
        .ok_or("S15b has no cardinal, unprotected approach to the visible rat")?;
        let Some(direction) = path.first() else {
            return Ok((here, target));
        };
        walk_s15b(collateral, client, world, &[*direction]).await?;
    }
    Err("S15b rat moved away from every cardinal approach".into())
}

fn cardinal_neighbor(at: TilePos, x: u16, y: u16, floor: i8) -> bool {
    at.floor == floor && u32::from(at.x.abs_diff(x)) + u32::from(at.y.abs_diff(y)) == 1
}

fn unprotected(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| !tile.protection_zone())
}

async fn retreat(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let refuge = route(world, from, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone())
    })
    .ok_or("step=logout-lock need=walkable-protection-zone-to-break-rat-aggro")?;
    walk_s15b(collateral, client, world, &refuge).await
}

async fn retreat_and_logout(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    world: &BundleWorld,
    url: &str,
) -> TestResult {
    retreat(collateral, client, world).await?;
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight)
    {
        return Err("step=5 expected active lock at protection-zone cleanup".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    logout_checked(collateral, client, url).await?;
    client_row_s15b::require_active_pz_decision(&session, 0)
}

fn require_attribution(client: &DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("step=setup need=negotiated-damage-attribution".into());
    }
    Ok(())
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
    let (modes_reply, result) = client
        .session_mut()
        .set_fight_modes_with_result(&modes)
        .await?;
    evidence(&format!(
        "S15B_COMMAND command=SET_FIGHT_MODES result={result:?}"
    ));
    if modes_reply.disposition != AttackIntentDisposition::Ok {
        return Err(
            format!("step=3 command=SET_FIGHT_MODES observed={modes_reply:?} need=Ok").into(),
        );
    }
    let (attack, result) = client
        .session_mut()
        .attack_target_with_result(Some(&monster))
        .await?;
    evidence(&format!(
        "S15B_COMMAND command=ATTACK_TARGET result={result:?}"
    ));
    if attack.disposition != expected {
        return Err(format!("step=attack-target observed={attack:?} need={expected:?}").into());
    }
    let target = (expected == AttackIntentDisposition::Ok).then_some(monster);
    wait_combat_state(client, target, &modes, "step=attack-target").await?;
    let (clear, result) = client.session_mut().attack_target_with_result(None).await?;
    evidence(&format!(
        "S15B_COMMAND command=CLEAR_ATTACK_TARGET result={result:?}"
    ));
    if clear.disposition != AttackIntentDisposition::Ok {
        return Err(format!(
            "step=3 command=ATTACK_TARGET(None) observed={clear:?} need=Ok plus cleared delta"
        )
        .into());
    }
    wait_combat_state(client, None, &modes, "step=clear-attack-target").await
}

pub(super) async fn wait_combat_state(
    client: &mut DevClientSession,
    target: Option<EntityRef>,
    modes: &FightModes,
    step: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + COMBAT_STATE_OBSERVATION;
    loop {
        let observed = client.session_mut().combat_state();
        if observed.is_some_and(|state| state.target == target && &state.modes == modes) {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "{step} observed={observed:?} need=target-{target:?}-and-modes-{modes:?}"
            )
            .into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

pub(super) fn incoming_damage(event: &SessionEvent, attacker_filter: Option<EntityRef>) -> u64 {
    use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
    let SessionEvent::AnalyserAttributedFacts(delta) = event else {
        return 0;
    };
    delta
        .value
        .iter()
        .filter_map(|hit| match &hit.fact {
            AnalyserFact::DamageInput {
                source: AnalyserDamageSource::Creature(_),
                value,
                ..
            } if attacker_filter.is_none_or(|attacker| hit.attacker == Some(attacker)) => {
                Some(u64::from(value.get()))
            }
            _ => None,
        })
        .sum()
}

pub(super) fn health(client: &DevClientSession) -> TestResult<u32> {
    client
        .actor_vitals()
        .map(|vitals| vitals.health)
        .ok_or_else(|| "observed=own-actor-vitals-unavailable".into())
}

async fn require_quiet(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    monster: EntityRef,
    duration: Duration,
    step: &str,
) -> TestResult {
    let before = health(client)?;
    let deadline = tokio::time::Instant::now() + duration;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        if collateral
            .take_checked_events(client)?
            .iter()
            .any(|event| incoming_damage(event, Some(monster)) > 0)
            || health(client)? < before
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
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    monster: EntityRef,
    duration: Duration,
    step: &str,
) -> TestResult {
    // Movement or liveness before this observation can already have applied
    // damage to the client HP and left its corresponding facts in the queue.
    let prior_damage = collateral
        .take_checked_events(client)?
        .iter()
        .map(|event| incoming_damage(event, Some(monster)))
        .sum::<u64>();
    evidence(&format!(
        "S15B_DAMAGE_BASELINE step={step} queued-rat-damage={prior_damage}"
    ));
    let before = health(client)?;
    let mut observed_hp = before;
    let mut observed_loss = 0;
    let mut hp_edges = Vec::new();
    let deadline = tokio::time::Instant::now() + duration;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut attributed_damage = 0;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(25)).await?;
        for event in collateral.take_checked_events(client)? {
            attributed_damage += incoming_damage(&event, Some(monster));
            if let SessionEvent::ActorVitals(delta) = event {
                let loss = hp_loss_edge(&mut observed_hp, delta.value.health);
                if loss > 0 {
                    observed_loss += loss;
                    hp_edges.push((delta.new_revision, loss));
                }
            }
        }
        if attributed_damage > 0
            && observed_loss == attributed_damage
            && observed_hp == health(client)?
        {
            use client_row_s15b::owner_field as field;
            use harness_support::{DamageValue, ServerDamageEvidence, UnsolicitedDamageKey};
            let session = *client.join_snapshot().game_session_id.as_bytes();
            let session_id = uuid_text(&session);
            let attacker_id = uuid_text(&monster.identity);
            let generation = monster.generation.to_string();
            let log = client_row_s15b::read_owner_log()?;
            let mut records = Vec::new();
            for line in log.lines().filter(|line| {
                field(line, "event") == Some("monster_melee_swing")
                    && field(line, "session") == Some(session_id.as_str())
                    && field(line, "attacker") == Some(attacker_id.as_str())
                    && field(line, "generation") == Some(generation.as_str())
                    && field(line, "outcome") == Some("hit")
            }) {
                records.push(ServerDamageEvidence {
                    key: UnsolicitedDamageKey {
                        session,
                        attacker: monster,
                        vitals_revision: field(line, "vitals_revision").ok_or("missing owner vitals revision")?.parse()?,
                    },
                    value: DamageValue::Hit(field(line, "damage").ok_or("missing applied Rat damage")?.parse()?),
                });
            }
            for (vitals_revision, loss) in &hp_edges {
                harness_support::server_damage_oracle(
                    UnsolicitedDamageKey { session, attacker: monster, vitals_revision: *vitals_revision },
                    DamageValue::Hit(*loss),
                    &records,
                )?;
            }
            evidence(&format!(
                "S15B_CLIENT_DAMAGE step={step} rat={monster:?} attributed={attributed_damage} observed_loss={observed_loss} hp_before={before} hp_after={observed_hp}"
            ));
            return Ok(());
        }
    }
    Err(format!(
        "{step} observed=rat-damage:{attributed_damage},hp-loss-edges:{observed_loss},hp-before:{before},hp-after:{} need=Rat-attributed damage matching observed HP loss",
        health(client)?
    ).into())
}

fn hp_loss_edge(previous: &mut u32, next: u32) -> u64 {
    u64::from(std::mem::replace(previous, next).saturating_sub(next))
}

fn logout_aggressors(session: &[u8; 16]) -> TestResult<std::collections::BTreeSet<(String, u64)>> {
    use client_row_s15b::{owner_field as field, read_owner_log};
    let session = uuid_text(session);
    let log = read_owner_log()?;
    log.lines()
        .filter(|line| field(line, "session") == Some(session.as_str()))
        .filter_map(|line| match field(line, "event") {
            Some("monster_melee_swing") => Some((line, field(line, "attacker"))),
            Some("player_rat_aggression") => Some((line, field(line, "target"))),
            _ => None,
        })
        .map(|(line, identity)| Ok((
            identity.ok_or("missing combat actor identity")?.to_owned(),
            field(line, "generation").ok_or("missing combat actor generation")?.parse()?,
        )))
        .collect()
}

fn require_aggressors_out_of_view(client: &DevClientSession, session: &[u8; 16]) -> TestResult {
    let aggressors = logout_aggressors(session)?;
    if aggressors.is_empty() {
        return Err("expected owner receipts for the asserted combat lock".into());
    }
    let view = client.world_entities().ok_or("missing served entity view")?;
    if let Some(entry) = view.iter().find(|entry| {
        aggressors.contains(&(uuid_text(&entry.entity.identity), entry.entity.generation))
    }) {
        return Err(format!("step=4 aggressor still visible before logout: {:?}", entry.entity).into());
    }
    evidence(&format!("S15B_OUTSIDE_CLEAR aggressors={aggressors:?} position={:?}", client.world_spatial().actor_position));
    Ok(())
}

async fn wait_combat_clear(collateral: &mut Collateral, client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    while !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("step=logout-lock need=served-combat-clearance".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
        collateral.take_checked_events(client)?;
    }
    Ok(())
}

async fn logout_checked(
    collateral: &mut Collateral,
    client: &mut DevClientSession,
    url: &str,
) -> TestResult {
    harness_support::asserted_logout(client, url).await?;
    collateral.take_checked_events(client)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_edges_exclude_visible_healing_but_require_exact_attribution() {
        let mut hp = 138;
        assert_eq!(hp_loss_edge(&mut hp, 133), 5);
        assert_eq!(hp_loss_edge(&mut hp, 134), 0);
        assert_eq!(hp_loss_edge(&mut hp, 131), 3);
        assert_eq!(hp, 131);
        // A coalesced update only proves the loss actually exposed on the wire.
        assert_eq!(hp_loss_edge(&mut 138, 131), 7);
    }

    #[test]
    fn post_expiry_lock_requires_new_damage_and_rejects_a_carried_deadline() {
        assert!(lock_matches_post_expiry(
            100,
            Some(120),
            Some(130),
            60_000_130
        ));
        assert!(!lock_matches_post_expiry(
            100,
            Some(90),
            Some(130),
            60_000_130
        ));
        assert!(!lock_matches_post_expiry(
            100,
            Some(120),
            Some(130),
            60_000_090
        ));
        assert!(!lock_matches_post_expiry(100, None, Some(130), 60_000_130));
    }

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
fn expiry_observation_is_bounded_to_one_think_plus_one_rat_melee_interval() {
    assert_eq!(EXPIRY_OBSERVATION, Duration::from_secs(3));
}

#[test]
fn pinned_rat_step_budget_uses_donor_speed_and_destination_ground() {
    assert_eq!(rat_step_us(0), None);
    assert_eq!(rat_step_us(100), Some(600_000));
    assert_eq!(rat_step_us(150), Some(900_000));
}

#[test]
fn pinned_rat_adjacency_is_chebyshev_on_the_same_floor() {
    let player = evidence_tile("100_100_7").unwrap();
    assert_eq!(
        rat_distance(player, evidence_tile("101_101_7").unwrap()).unwrap(),
        1
    );
    assert_eq!(
        rat_distance(player, evidence_tile("102_101_7").unwrap()).unwrap(),
        2
    );
    assert!(rat_distance(player, evidence_tile("101_101_6").unwrap()).is_err());
}
