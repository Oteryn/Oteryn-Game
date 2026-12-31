//! S09 idle removal on the shipped thresholds: a warning after 15 minutes without a gameplay
//! action and the removal after 16 (`connection/gameplay_idle.rs`). No row budget holds that long,
//! so a character that no other F4 row uses waits in its own task while the other rows run.
use super::*;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use tokio::time::Instant;

/// `connection/serve/idle.rs`: the server's line for the default thresholds. It comes as a
/// status text of the notices domain (23), not as a server message (57).
const WARNING: &str = "There was no variation in your behaviour for 15 minutes. You will be disconnected in one minute if there is no change in your actions until then.";
const WARNING_AFTER: Duration = Duration::from_secs(15 * 60);
const REMOVAL_AFTER: Duration = Duration::from_secs(16 * 60);
/// The server looks at the idle time with each liveness probe, every five seconds, and puts a
/// removal that meets a busy owner off to the next one: six probes.
const LATEST: Duration = Duration::from_secs(30);
/// The idle time before the one step. It is longer than `LATEST`, so a warning that still counted
/// from the admission would come too early for the step.
const BEFORE_STEP: Duration = Duration::from_secs(60);

/// W23 is an indexed row and has released this character before F4 starts.
const ACCOUNT: &str = "NODE_BOOT_W23_ACCOUNT";

pub(super) struct Idle {
    identity: character_prep::DedicatedCharacter,
    task: tokio::task::JoinHandle<Result<Observed, String>>,
}

struct Observed {
    session: oteryn_protocol_oteryn::GameSessionId,
    position: ActorPosition,
    warned: Duration,
    removed: Duration,
    end: String,
}

/// What the idle character met, for the row that reports it.
pub(super) struct Removal {
    identity: character_prep::DedicatedCharacter,
    observed: Observed,
}

/// Admits the idle character on a temple tile of another town, where no F4 row walks, and leaves
/// it to its own task. Only this admission waits; its error is S09's.
pub(super) async fn start(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<Idle> {
    let identity = character_prep::dedicated_character(clients, ACCOUNT).await?;
    let home = character_prep::home_temple(clients, 1, world).await?;
    let (at, direction) = resting_place(world, home)
        .ok_or("idle: no other town has a protected temple tile with a neighbour")?;
    character_prep::declare_seeded(
        "S09",
        "the idle character starts at another town's temple",
        "it stands there for 16 minutes and must not be in the way of the other rows",
    );
    // This account has no Platform login; the row proves inactivity, not admission.
    evidence("E2EF4_SEEDED S09 idle character admitted with the local signer");
    let client = with_local_admission(async {
        let scope = identity.clients(clients);
        let mut seed = connect_character(&scope, 0x8b, 0).await?;
        super::super::full_e2ef5::player_logout(&mut seed).await?;
        drop(seed);
        character_prep::place_released_character(&scope, 0, "S09", at, "idle character").await?;
        connect_character(&scope, 0x8c, 0).await
    })
    .await?;
    if tile(client.world_spatial().actor_position)? != at {
        return Err(format!("idle: admission did not restore fixture tile {at:?}").into());
    }
    Ok(Idle {
        identity,
        task: tokio::spawn(stay_idle(client, direction, clients.url.to_owned())),
    })
}

fn resting_place(world: &BundleWorld, home: TilePos) -> Option<(TilePos, StepDirection)> {
    let towns = &world.base().subareas;
    towns
        .areas
        .iter()
        .filter(|area| area.hometown && area.town_id != towns.default_town)
        .filter_map(|area| area.temple)
        .find_map(|temple| {
            let at = TilePos {
                x: temple.x,
                y: temple.y,
                floor: temple.floor,
            };
            // The dead of the other rows respawn there.
            if at == home {
                return None;
            }
            if at.floor == TOWN.floor && full_row_w01b::distance(at, TOWN) < 100 {
                return None;
            }
            if !world.enterable(at) || !is_logout_rest_tile(world, at) {
                return None;
            }
            let direction = town_actions::CARDINAL_STEPS
                .into_iter()
                .find(|&direction| {
                    destination(world, at, direction).is_some_and(|to| {
                        full_row_w01b::distance(at, to) == 1 && is_logout_rest_tile(world, to)
                    })
                })?;
            Some((at, direction))
        })
}

/// One step a minute after the admission is the only action. From then on the character answers
/// only liveness probes until the server ends the session.
async fn stay_idle(
    mut client: DevClientSession,
    direction: StepDirection,
    url: String,
) -> Result<Observed, String> {
    let admitted = Instant::now();
    while admitted.elapsed() < BEFORE_STEP {
        client
            .service_liveness(Duration::from_millis(250))
            .await
            .map_err(|error| format!("idle-start: {error}"))?;
        client.take_events();
    }
    let steps_until = Instant::now() + Duration::from_secs(10);
    let (stepped, answered) = loop {
        // The server counts from its receipt of the step, between these two instants.
        let stepped = Instant::now();
        let outcome = client
            .step_retrying(direction)
            .await
            .map_err(|error| format!("gameplay-resets-idle: step: {error}"))?;
        if outcome.disposition == StepDisposition::Moved {
            break (stepped, Instant::now());
        }
        if stepped >= steps_until {
            return Err(format!("gameplay-resets-idle: step refused: {outcome:?}"));
        }
        client
            .service_liveness(Duration::from_millis(500))
            .await
            .map_err(|error| format!("gameplay-resets-idle: {error}"))?;
    };
    let session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let mut warned = None;
    loop {
        let served = client.service_liveness(Duration::from_millis(250)).await;
        let now = Instant::now();
        for event in client.take_events() {
            if matches!(&event, oteryn_dev_client::SessionEvent::TutorialNotice(delta)
                if matches!(&delta.value, TutorialNotice::StatusText(text) if text == WARNING))
            {
                if warned.is_some() {
                    return Err("idle-warning: the server warned twice".into());
                }
                let after = now - stepped;
                if after < WARNING_AFTER {
                    return Err(format!(
                        "gameplay-resets-idle: warned {after:?} after the step and {:?} after the admission",
                        now - admitted
                    ));
                }
                warned = Some(after);
            }
        }
        if let Err(error) = served {
            let removed = now - stepped;
            let end = error.to_string();
            let warned = warned.ok_or_else(|| {
                format!(
                    "idle-warning: the session ended {removed:?} after the step without it: {end}"
                )
            })?;
            let closed = super::super::full_row_w05a::closed_transport(&error);
            if removed < REMOVAL_AFTER || !closed {
                return Err(format!(
                    "idle-removal: not the removal after 16 minutes: warned={warned:?} ended={removed:?}: {end}"
                ));
            }
            logged_out(&url, session)
                .await
                .map_err(|error| format!("idle-removal: {error}: ended={removed:?}: {end}"))?;
            return Ok(Observed {
                session,
                position,
                warned,
                removed,
                end,
            });
        }
        let idle = now - answered;
        if warned.is_none() && idle > WARNING_AFTER + LATEST {
            return Err(format!(
                "idle-warning: none after {idle:?} without an action"
            ));
        }
        if idle > REMOVAL_AFTER + LATEST {
            return Err(format!(
                "idle-removal: still connected after {idle:?} without an action, warned={warned:?}"
            ));
        }
    }
}

/// The server commits the logout before it closes the connection. A connection that ends in any
/// other way leaves the session to its control-loss grace, so this read tells the two apart.
async fn logged_out(url: &str, session: oteryn_protocol_oteryn::GameSessionId) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
           AND current_transport_ref IS NULL AND control_loss_epoch IS NULL)",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&mut database)
    .await?;
    harness_support::require_logout_commit(Some(released))
}

/// Waits for what is left of the idle time, outside every row's budget. The task ends by itself.
pub(super) async fn settled(
    primary: &mut Option<DevClientSession>,
    previous: &mut Option<oteryn_protocol_oteryn::GameSessionId>,
    idle: TestResult<Idle>,
) -> TestResult<Removal> {
    let Idle { identity, task } = idle?;
    let started = Instant::now();
    let mut acted = started;
    while !task.is_finished() {
        let served: TestResult = async {
            let Some(client) = primary.as_mut() else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                return Ok(());
            };
            client.service_liveness(Duration::from_secs(1)).await?;
            client.take_events();
            // The primary must not become idle itself: clearing the target is an action.
            if acted.elapsed() >= Duration::from_secs(300) {
                client.session_mut().attack_target(None).await?;
                acted = Instant::now();
            }
            Ok(())
        }
        .await;
        if let Err(error) = served {
            evidence(&format!("E2EF4_GAP primary-session {error}"));
            // The next row recovers it.
            if let Some(lost) = primary.take() {
                *previous = Some(lost.join_snapshot().game_session_id);
            }
        }
    }
    evidence(&format!(
        "E2EF4_OBSERVATION S09 waited {}s for the idle character after the other rows",
        started.elapsed().as_secs()
    ));
    let observed = task.await??;
    Ok(Removal { identity, observed })
}

/// The removal is a real logout: a fresh login gets a new session at the saved tile.
pub(super) async fn report(
    row: &mut Row,
    clients: &SeamClients<'_>,
    removal: Removal,
) -> TestResult {
    let Removal { identity, observed } = removal;
    row.pass(
        "gameplay-resets-idle",
        format!("step-restarts-the-idle-time;warned={:?}", observed.warned),
    );
    row.pass(
        "idle-warning",
        format!("server-warning-{:?}-after-the-step", observed.warned),
    );
    let mut fresh =
        with_local_admission(connect_character(&identity.clients(clients), 0x8d, 0)).await?;
    let session = fresh.join_snapshot().game_session_id;
    let position = fresh.world_spatial().actor_position;
    super::super::full_e2ef5::player_logout(&mut fresh).await?;
    if session == observed.session || position != observed.position {
        return Err(format!(
            "idle-removal: fresh login is not a new session at the saved tile: session={:?}->{session:?} position={:?}->{position:?}",
            observed.session, observed.position
        )
        .into());
    }
    row.pass(
        "idle-removal",
        format!(
            "removed-{:?}-after-the-step;fresh-session-at-the-saved-tile;end={}",
            observed.removed, observed.end
        ),
    );
    Ok(())
}
