//! Real admissions and protocol actions. The sole setup writer is root provision.py.
use super::diagnostics::{logout_failure_cause, logout_failure_detail, role_context};
use super::observations::while_servicing_liveness;
use super::*;
use std::collections::BTreeSet;

use oteryn_dev_client::client_runtime::party as party_client;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::{attack, logout::LogoutResult, party, party_skull};

const STEP_BUDGET: Duration = Duration::from_secs(10);
/// How long a bot waits for someone who stands on its next tile.
const BLOCKED_STEP_BUDGET: Duration = Duration::from_secs(15);

pub(super) struct Bot<'p, 'a> {
    pub pair: &'p SeamClients<'a>,
    pub index: usize,
    ordinal: usize,
    profile: Option<String>,
    pub session: Option<DevClientSession>,
    pub character: [u8; 16],
    pub name: String,
}

impl Bot<'_, '_> {
    fn context(&self, stage: &str) -> String {
        let role = role_context(
            self.ordinal,
            self.index,
            self.profile.as_deref(),
            self.pair.address,
            stage,
        );
        let (session, sequence) = self.session.as_ref().map_or_else(
            || ("none".to_owned(), 0),
            |client| {
                (
                    uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                    client.last_server_sequence(),
                )
            },
        );
        format!(
            "{role} character={} session={session} observed_server_sequence={sequence}",
            uuid_text(&self.character)
        )
    }

    fn contextualize<T>(&self, stage: &str, result: TestResult<T>) -> TestResult<T> {
        result.map_err(|error| format!("{} error={error}", self.context(stage)).into())
    }

    fn progress(&self, stage: &str, outcome: &str) -> TestResult {
        let at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis();
        evidence(&format!(
            "MP_BOT MP01 {} outcome={outcome} at_unix_ms={at_unix_ms}",
            self.context(stage)
        ));
        Ok(())
    }

    pub fn client(&mut self) -> TestResult<&mut DevClientSession> {
        self.session
            .as_mut()
            .ok_or_else(|| "bot session closed".into())
    }

    pub fn own(&self) -> TestResult<EntityRef> {
        let entities = self
            .session
            .as_ref()
            .and_then(DevClientSession::world_entities)
            .ok_or("bot entity snapshot absent")?;
        entities
            .iter()
            .find(|entity| &entity.entity.identity == entities.own_identity())
            .map(|entity| entity.entity)
            .ok_or_else(|| "bot own entity absent".into())
    }
}

/// Keep partial admissions in `bots` so the caller can release them even on setup failure.
pub(super) async fn connect_bots<'p, 'a>(
    roles: &[(&'p SeamClients<'a>, usize, Option<&str>)],
) -> (Vec<Bot<'p, 'a>>, TestResult) {
    let mut bots = Vec::new();
    let result = connect_into(roles, &mut bots).await;
    (bots, result)
}

pub(super) async fn connect_into<'p, 'a>(
    roles: &[(&'p SeamClients<'a>, usize, Option<&str>)],
    bots: &mut Vec<Bot<'p, 'a>>,
) -> TestResult {
    for (ordinal, &(pair, index, profile)) in roles.iter().enumerate() {
        if bots.iter().any(|bot| {
            bot.character == pair.characters[index]
                || bot.pair.accounts[bot.index] == pair.accounts[index]
        }) {
            return Err("MP roles must own distinct Accounts and Characters".into());
        }
        bots.push(Bot {
            pair,
            index,
            ordinal,
            profile: profile.map(str::to_owned),
            session: None,
            character: pair.characters[index],
            name: String::new(),
        });
        let (admitted, current) = bots.split_at_mut(ordinal);
        let bot = current.first_mut().ok_or("admitted bot absent")?;
        with_liveness(
            admitted,
            "admissions-pump",
            connect_bot(bot, 0xa0 + u8::try_from(ordinal)?, "connect-initial"),
        )
        .await??;
        let session = bot.client()?.join_snapshot().game_session_id;
        if admitted
            .iter()
            .filter_map(|bot| bot.session.as_ref())
            .any(|old| old.join_snapshot().game_session_id == session)
        {
            return Err(format!(
                "{} error=MP roles reused a GameSession",
                bot.context("connect-initial")
            )
            .into());
        }
        // Provisioning (two relogs and a root subprocess) and the name read run long; the
        // admitted bots keep servicing liveness meanwhile.
        let result = with_liveness(admitted, "admissions-pump", async {
            if let Some(profile) = profile {
                provision_as(bot, profile).await?;
            }
            // Same bounded, read-only PgConnection pattern as qualification/death.rs.
            let result = async {
                let mut database = sqlx::PgConnection::connect(pair.url).await?;
                let name = sqlx::query_scalar("SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND account_id=$2::text::uuid AND world_id=encode($3,'hex')::uuid")
                    .bind(bot.character.as_slice()).bind(&pair.accounts[index]).bind(pair.world.as_slice())
                    .fetch_one(&mut database).await?;
                database.close().await?;
                TestResult::Ok(name)
            }.await;
            bot.name = bot.contextualize("read-character-name", result)?;
            TestResult::Ok(())
        })
        .await?;
        result?;
        pump_at(bots, "admissions-pump")
            .await
            .map_err(|error| format!("while_admitting_bot={ordinal} {error}"))?;
    }
    Ok(())
}

/// Service already-admitted peers throughout a long step, even when either side
/// is still reading a frame.
async fn with_liveness<T>(
    others: &mut [Bot<'_, '_>],
    stage: &str,
    step: impl std::future::Future<Output = T>,
) -> TestResult<T> {
    while_servicing_liveness(step, async || {
        verdict::Harness::global().progress("mp-admissions");
        pump_at(others, stage).await?;
        Ok(())
    })
    .await
}

async fn connect_bot(bot: &mut Bot<'_, '_>, tag: u8, stage: &str) -> TestResult {
    bot.progress(stage, "begin")?;
    let result = connect_character(bot.pair, tag, bot.index).await;
    bot.session = Some(bot.contextualize(stage, result)?);
    bot.progress(stage, "pass")?;
    Ok(())
}

const LOGOUT_BUDGET: Duration = Duration::from_secs(930);

pub(super) async fn logout_at(bot: &mut Bot<'_, '_>, stage: &str) -> TestResult {
    logout_at_before(bot, stage, tokio::time::Instant::now() + LOGOUT_BUDGET).await
}

async fn logout_at_before(
    bot: &mut Bot<'_, '_>,
    stage: &str,
    deadline: tokio::time::Instant,
) -> TestResult {
    bot.progress(stage, "begin")?;
    let begin = bot
        .session
        .as_ref()
        .map_or(0, DevClientSession::last_server_sequence);
    // Drain what the server already sent: a close found here happened before the logout.
    let drained = async {
        let client = bot.client()?;
        client.service_liveness(Duration::from_millis(20)).await?;
        client.take_events();
        TestResult::Ok(())
    }
    .await;
    let (before_send, result) = match drained {
        Err(error) => (true, Err(error)),
        Ok(()) => (false, logout(bot, deadline).await),
    };
    if let Err(error) = result {
        let error = error.to_string();
        let cause = logout_failure_cause(before_send, &error);
        // at_unix_ms and the observed sequence join this line to the server's serve_end.
        bot.progress(stage, &format!("fail cause={cause}"))?;
        let detail = logout_failure_detail(cause, begin, &error);
        let result = bot.contextualize(stage, Err(detail.into()));
        // A failed exchange poisons the protocol session. Drop its transport;
        // release_all still proves durable release for every Character below.
        bot.session = None;
        return result;
    }
    bot.progress(stage, "pass")?;
    Ok(())
}

/// Explicit profile; never mutates NODE_BOOT_PROFILE or provisions the no-vocation victim.
async fn provision_as(bot: &mut Bot<'_, '_>, profile: &str) -> TestResult {
    // Core's E2EF1 wrapper qualifies a reconnection, after a checked first-entry logout.
    // Match that lifecycle for this Character without running the unrelated movement rows.
    logout_at(bot, "logout-before-provision").await?;
    connect_bot(bot, 0xa6, "connect-for-provision").await?;
    bot.progress("provision", "begin")?;
    let result = provision_current(bot, profile).await;
    bot.contextualize("provision", result)?;
    bot.progress("provision", "pass")?;
    logout_at(bot, "logout-after-provision").await?;
    connect_bot(bot, 0xa4, "connect-profiled").await
}

async fn provision_current(bot: &mut Bot<'_, '_>, profile: &str) -> TestResult {
    let socket = client_world::pvp_fixture::control_socket(bot.pair.world)?;
    let session = uuid_text(bot.client()?.join_snapshot().game_session_id.as_bytes());
    let profile = profile.to_owned();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/qualification/node_boot/provision.py");
    let output = tokio::task::spawn_blocking(move || {
        crate::qualification::provision_python()
            .arg(script)
            .args([
                "--socket",
                &socket,
                "--session",
                &session,
                "--profile",
                &profile,
            ])
            .output()
    })
    .await??;
    if !output.status.success() {
        let diagnostic =
            String::from_utf8_lossy(&output.stderr[output.stderr.len().saturating_sub(2048)..]);
        return Err(format!(
            "provision.py status={};diagnostic={diagnostic:?};source:tools/qualification/node_boot/provision.py:32",
            output.status,
        )
        .into());
    }
    Ok(())
}

pub(super) async fn pump(bots: &mut [Bot<'_, '_>]) -> TestResult<Vec<Vec<SessionEvent>>> {
    pump_at(bots, "liveness").await
}

pub(super) async fn with_live_peers<T>(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    step: impl AsyncFnOnce(&mut Bot<'_, '_>) -> TestResult<T>,
) -> TestResult<T> {
    let (before, remaining) = bots.split_at_mut(index);
    let (bot, after) = remaining.split_first_mut().ok_or("MP actor missing")?;
    while_servicing_liveness(step(bot), async || {
        pump(before).await?;
        pump(after).await?;
        Ok(())
    })
    .await?
}

async fn pump_at(bots: &mut [Bot<'_, '_>], stage: &str) -> TestResult<Vec<Vec<SessionEvent>>> {
    let mut events = Vec::with_capacity(bots.len());
    for bot in bots {
        let result = async {
            let client = bot.client()?;
            client.service_liveness(Duration::from_millis(20)).await?;
            TestResult::Ok(client.take_events())
        }
        .await;
        let result = bot.contextualize(stage, result);
        if result.is_err() {
            // Liveness errors poison the session just like failed command exchanges.
            // Preserve the diagnostic before dropping it; cleanup must prove durable release.
            bot.session = None;
        }
        events.push(result?);
    }
    Ok(events)
}

/// Every observation is bounded and services all participants, including idle witnesses.
pub(super) async fn wait_observation(
    bots: &mut [Bot<'_, '_>],
    deadline: tokio::time::Instant,
    detail: &str,
    mut observed: impl FnMut(&[Bot<'_, '_>], &[Vec<SessionEvent>]) -> TestResult<bool>,
) -> TestResult {
    verdict::Harness::global().bounded_wait(deadline, "MP-observation");
    tokio::time::timeout_at(deadline, async {
        loop {
            let events = pump(bots).await?;
            if observed(bots, &events)? {
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| format!("observation deadline:{detail}"))?
}

pub(super) async fn walk_bot(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        step_confirmed(bots, index, world, direction).await?;
        pump(bots).await?;
    }
    Ok(())
}

pub(super) async fn walk_victim_to_logout_rest(
    bots: &mut [Bot<'_, '_>],
    world: &BundleWorld,
) -> TestResult {
    let victim_index = 1;
    let victim = bots
        .get_mut(victim_index)
        .ok_or("PvP victim missing")?
        .client()?;
    let from = tile(victim.world_spatial().actor_position)?;
    let occupied = full_e2ef3::occupied_tiles(victim);
    // Keep the exact-position persistence check clear of Quentin's wander radius.
    let path = route_avoiding(
        world,
        from,
        |at| {
            at.floor == TOWN.floor
                && at.y < TOWN.y
                && at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y)) <= 3
                && is_logout_rest_tile(world, at)
        },
        |at| !occupied.contains(&at),
    )
    .ok_or("MP01 has no free logout cell north of the Thais temple")?;
    walk_bot_to_logout(bots, victim_index, world, &path).await
}

pub(super) async fn walk_bot_to_logout(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let (before, remaining) = bots.split_at_mut(index);
    let (bot, after) = remaining.split_first_mut().ok_or("logout walker missing")?;
    let result = while_servicing_liveness(
        async {
            walk_with_landing_budget(
                bot.client()?,
                path,
                |at, direction| destination(world, at, direction),
                Some(STEP_BUDGET),
                None,
                None,
                |_| {},
            )
            .await
        },
        async || {
            pump_at(before, "walk-to-logout-peer").await?;
            pump_at(after, "walk-to-logout-peer").await?;
            Ok(())
        },
    )
    .await?;
    bot.contextualize("walk-to-logout", result)
}

pub(super) fn positions(bots: &[Bot<'_, '_>]) -> TestResult<Vec<TilePos>> {
    bots.iter()
        .map(|bot| {
            let session = bot.session.as_ref().ok_or("MP route peer closed")?;
            tile(session.world_spatial().actor_position)
        })
        .collect()
}

pub(super) fn route_bot(
    bots: &[Bot<'_, '_>],
    index: usize,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult<Option<Vec<StepDirection>>> {
    let positions = positions(bots)?;
    // Someone else who stands in the way, such as a wandering NPC, is walked around where a way
    // around exists; `step_confirmed` waits for one that is met later.
    let others = bots[index]
        .session
        .as_ref()
        .map(visible_blocking_tiles)
        .unwrap_or_default();
    Ok(route_avoiding(world, positions[index], &goal, |next| {
        tile_available(&positions, index, next) && !others.contains(&next)
    })
    .or_else(|| {
        route_avoiding(world, positions[index], &goal, |next| {
            tile_available(&positions, index, next)
        })
    }))
}

pub(super) fn tile_available(positions: &[TilePos], actor: usize, next: TilePos) -> bool {
    positions
        .iter()
        .enumerate()
        .all(|(index, &at)| index == actor || at != next)
}

#[derive(Clone)]
struct GroupRoute {
    goal: TilePos,
    remaining: VecDeque<StepDirection>,
}

fn plan_round(
    routes: &mut [GroupRoute],
    positions: &[TilePos],
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> Vec<(usize, StepDirection)> {
    let mut planned = routes.to_vec();
    let (steps, yield_to) = plan_round_in_order(&mut planned, positions, &landing, None);
    if let Some(index) = yield_to {
        return plan_round_in_order(routes, positions, &landing, Some(index)).0;
    }
    for (route, next) in routes.iter_mut().zip(planned) {
        *route = next;
    }
    steps
}

fn plan_round_in_order(
    routes: &mut [GroupRoute],
    positions: &[TilePos],
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
    priority: Option<usize>,
) -> (Vec<(usize, StepDirection)>, Option<usize>) {
    let mut reserved = BTreeSet::new();
    let mut steps = Vec::new();
    for index in priority
        .into_iter()
        .chain((0..routes.len()).filter(|&i| Some(i) != priority))
    {
        let route = &mut routes[index];
        let at = positions[index];
        if at == route.goal {
            continue;
        }
        let unoccupied_landing = |at, direction| {
            landing(at, direction).filter(|&next| tile_available(positions, index, next))
        };
        let available_landing = |at, direction| {
            unoccupied_landing(at, direction).filter(|next| !reserved.contains(next))
        };
        if route
            .remaining
            .front()
            .and_then(|&direction| available_landing(at, direction))
            .is_none()
        {
            // A peer can block the original path or reserve its next tile this round.
            // Replan around it, or wait if that peer must move before we can continue.
            let Ok(path) = find_route(at, |at| at == route.goal, available_landing) else {
                // Try the stranded bot first if another bot's reservation cut off its route.
                if priority.is_none()
                    && !reserved.is_empty()
                    && find_route(at, |at| at == route.goal, unoccupied_landing).is_ok()
                {
                    return (steps, Some(index));
                }
                continue;
            };
            route.remaining = path.into();
        }
        if let Some((direction, next)) = route
            .remaining
            .pop_front()
            .and_then(|direction| available_landing(at, direction).map(|next| (direction, next)))
        {
            reserved.insert(next);
            steps.push((index, direction));
        }
    }
    (steps, None)
}

/// One confirmed step per bot per round, with a distinct unoccupied landing for each step.
pub(super) async fn walk_group(
    bots: &mut [Bot<'_, '_>],
    world: &BundleWorld,
    paths: Vec<(TilePos, Vec<StepDirection>)>,
) -> TestResult {
    let round_budget = paths.iter().map(|(_, path)| path.len()).sum::<usize>();
    let mut rounds_left = round_budget;
    let mut routes: Vec<_> = paths
        .into_iter()
        .map(|(goal, path)| GroupRoute {
            goal,
            remaining: path.into(),
        })
        .collect();
    let mut seen = BTreeSet::new();
    loop {
        let positions = positions(bots)?;
        if routes
            .iter()
            .zip(&positions)
            .all(|(route, &at)| route.goal == at)
        {
            return Ok(());
        }
        rounds_left = spend_group_round(rounds_left).ok_or_else(|| {
            format!("MP group route exhausted {round_budget} rounds, positions={positions:?}")
        })?;
        let remaining: Vec<Vec<u8>> = routes
            .iter()
            .map(|route| {
                route
                    .remaining
                    .iter()
                    .map(|direction| *direction as u8)
                    .collect()
            })
            .collect();
        if !seen.insert((positions.clone(), remaining)) {
            return Err(format!("MP group route revisited positions={positions:?}").into());
        }
        let steps = plan_round(&mut routes, &positions, |at, direction| {
            destination(world, at, direction)
        });
        if steps.is_empty() {
            return Err(
                format!("MP group route has no unoccupied step;positions={positions:?}").into(),
            );
        }
        for (index, direction) in steps {
            step_confirmed(bots, index, world, direction).await?;
        }
        pump(bots).await?;
    }
}

async fn step_confirmed(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult {
    // A wandering NPC leaves the tile again. A tile that stays occupied still fails.
    let deadline = tokio::time::Instant::now() + BLOCKED_STEP_BUDGET;
    while !step_unless_blocked(bots, index, world, direction).await? {
        let client = bots[index].client()?;
        let origin = tile(client.world_spatial().actor_position)?;
        let landing = destination(world, origin, direction);
        let occupant: Vec<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entry| tile(entry.position).ok() == landing)
            .map(|entry| (entry.kind, entry.entity))
            .collect();
        let detail = format!(
            "MP movement blocked;bot={index}:{};origin={origin:?};direction={direction:?};landing={landing:?};occupant={occupant:?}",
            bots[index].name,
        );
        evidence(&detail);
        for _ in 0..10 {
            pump(bots).await?;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(detail.into());
        }
    }
    Ok(())
}

/// One confirmed step, or `false` when something stands on the landing tile.
pub(super) async fn step_unless_blocked(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult<bool> {
    let deadline = tokio::time::Instant::now() + STEP_BUDGET;
    let origin = tile(bots[index].client()?.world_spatial().actor_position)?;
    let landing = destination(world, origin, direction);
    let context = format!(
        "bot={index}:{};origin={origin:?};direction={direction:?};landing={landing:?}",
        bots[index].name,
    );
    let expected = landing.ok_or_else(|| format!("MP step has no world destination;{context}"))?;
    let moved = tokio::time::timeout_at(deadline, async {
        loop {
            let outcome = bots[index].client()?.step(direction).await?;
            let after = tile(bots[index].client()?.world_spatial().actor_position)?;
            if outcome.disposition == StepDisposition::Moved && after == expected {
                return TestResult::Ok(true);
            }
            if outcome.disposition == StepDisposition::Blocked && after == origin {
                return Ok(false);
            }
            if outcome.disposition != StepDisposition::Rejected || after != origin {
                return Err(format!("MP movement refused;reply={outcome:?}").into());
            }
            pump(bots).await?;
        }
    })
    .await
    .map_err(|_| format!("MP movement deadline;{context}"))?
    .map_err(|error| format!("{error};{context}"))?;
    // A server-confirmed tile change is real progress of the running row.
    if moved {
        verdict::Harness::global().progress("walk");
    }
    Ok(moved)
}

pub(super) async fn approach(
    bots: &mut [Bot<'_, '_>],
    actor: usize,
    peer: usize,
    world: &BundleWorld,
    outside_pz: bool,
) -> TestResult {
    let other = tile(bots[peer].client()?.world_spatial().actor_position)?;
    let path = route_bot(bots, actor, world, |at| {
        at != other
            && at.floor == other.floor
            && at.x.abs_diff(other.x).max(at.y.abs_diff(other.y)) <= 1
            && (!outside_pz
                || world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|t| !t.protection_zone()))
    })?
    .ok_or("MP peer approach has no reachable tile")?;
    walk_bot(bots, actor, world, &path).await
}

pub(super) async fn party_icons(bot: &mut Bot<'_, '_>) -> TestResult<Vec<party_skull::PartyIcon>> {
    let payload = party_skull_query(bot, &[]).await?;
    party_skull::decode_party_icons(&payload)
        .map_err(|error| format!("shield decode={error:?};payload={payload:?}").into())
}

pub(super) async fn party_skull_query(
    bot: &mut Bot<'_, '_>,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let ordinal = bot.ordinal;
    let client = bot.client()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    tokio::time::timeout_at(deadline, async {
        let mut attempts = 0;
        loop {
            let reply = client
                .session_mut()
                .gated_command(
                    party_skull::CAPABILITY_PARTY_SKULL_V1,
                    party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
                    payload,
                )
                .await?;
            if reply.status == CommandStatus::Accepted {
                return Ok(reply.payload);
            }
            if !character_prep::is_busy_refusal(reply.status, &reply.payload)
            {
                return Err(format!(
                    "party skull query payload={payload:?};reply={reply:?};source:crates/gameplay/dispatch-social/src/gameplay_transport/party_skull.rs:8"
                )
                .into());
            }
            attempts += 1;
            evidence(&format!(
                "mp_party_query_busy bot={ordinal} attempt={attempts} command_id={}",
                reply.command_id,
            ));
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    })
    .await
    .map_err(|_| "party skull query exchange deadline")?
}

pub(super) async fn party(
    bot: &mut Bot<'_, '_>,
    intent: Option<party::PartyIntent>,
) -> TestResult<party::PartyResult> {
    let command = match intent {
        Some(intent) => {
            party_client::PartyCommand::intent(intent).map_err(|e| format!("party input:{e:?}"))?
        }
        None => party_client::PartyCommand::query(),
    };
    let stage = format!("party-command-{}", command.kind);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let (command_id, reply) = loop {
        let result = party_client::send_with_receipt(bot.client()?.session_mut(), &command)
            .await
            .map_err(Into::into);
        let answer = bot.contextualize(&stage, result)?;
        // A typed Busy refusal changed nothing, so the same command is sent again.
        if !character_prep::is_busy_refusal(answer.1.status, &answer.1.operation)
            || tokio::time::Instant::now() >= deadline
        {
            break answer;
        }
        bot.client()?
            .service_liveness(Duration::from_millis(250))
            .await?;
    };
    if reply.status != CommandStatus::Accepted {
        let operation = match intent {
            Some(party::PartyIntent::Invite(_)) => "Invite",
            Some(party::PartyIntent::Accept(_)) => "Accept",
            Some(party::PartyIntent::Leave) => "Leave",
            Some(party::PartyIntent::Kick(_)) => "Kick",
            Some(party::PartyIntent::PassLeadership(_)) => "PassLeadership",
            Some(party::PartyIntent::Revoke(_)) => "Revoke",
            None => "Query",
        };
        return Err(format!(
            "party operation={operation};command_type={};command_id={command_id};status={:?};payload={:?}",
            command.kind, reply.status, reply.operation,
        )
        .into());
    }
    let result = party::decode_party_result(&reply.operation)
        .map_err(|e| format!("party result:{e:?};status={:?}", reply.status))?;
    if result.disposition != party::PartyDisposition::Ok {
        return Err(format!("party status={:?};disposition={:?};source:crates/gameplay/dispatch-social/src/gameplay_transport/party_command.rs:87", reply.status, result.disposition).into());
    }
    // The view is a second read after the committed command, and a busy server can refuse that
    // read alone: ask for the view again, never for the command.
    let mut view = reply.view;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while view.is_none() && tokio::time::Instant::now() < deadline {
        evidence("mp_party_view_refused query repeated");
        bot.client()?
            .service_liveness(Duration::from_millis(250))
            .await?;
        let query = party_client::PartyCommand::query();
        let result = party_client::send_with_receipt(bot.client()?.session_mut(), &query)
            .await
            .map_err(Into::into);
        view = bot.contextualize("party-view-query", result)?.1.view;
    }
    party::decode_party_result(view.as_deref().ok_or("party view absent for 10 s")?)
        .map_err(|e| format!("party view:{e:?}").into())
}

pub(super) async fn invite_accept(
    bots: &mut [Bot<'_, '_>],
    leader: usize,
    peer: usize,
) -> TestResult {
    let target = bots[peer].own()?;
    with_live_peers(bots, leader, async |bot| {
        party(bot, Some(party::PartyIntent::Invite(target))).await
    })
    .await?;
    let invitations = with_live_peers(bots, peer, async |bot| party(bot, None).await).await?;
    let leader_name = bots[leader].name.as_str();
    let handle = invitations
        .invitations
        .iter()
        .find(|invite| invite.name == leader_name)
        .ok_or("invited bot did not observe leader invitation")?
        .handle;
    with_live_peers(bots, peer, async |bot| {
        party(bot, Some(party::PartyIntent::Accept(handle))).await
    })
    .await?;
    Ok(())
}

// Profile provisioning grants the axe to the backpack. Equip it through the
// admitted client and confirm the separately published inventory update.
pub(super) async fn equip_axe(
    bots: &mut [Bot<'_, '_>],
    index: usize,
    axe: std::num::NonZeroU32,
) -> TestResult {
    let wielded = bots[index].client()?.inventory().is_some_and(|inventory| {
        inventory
            .equipment
            .iter()
            .any(|entry| entry.item.item_definition_ref == axe)
    });
    if !wielded {
        let carried = bots[index].client()?.inventory().is_some_and(|inventory| {
            inventory
                .entries
                .iter()
                .any(|entry| entry.item_definition_ref == axe)
        });
        if !carried {
            return Err("provisioning did not publish a carried axe".into());
        }
        let (before, remaining) = bots.split_at_mut(index);
        let (bot, after) = remaining.split_first_mut().ok_or("axe wielder missing")?;
        let equipped = while_servicing_liveness(
            async {
                let result = match bot.client() {
                    Ok(client) => provisioning::equip_prepared(client, axe).await,
                    Err(error) => Err(error),
                };
                bot.contextualize("equip-axe", result)
            },
            async || {
                pump_at(before, "equip-axe-peer").await?;
                pump_at(after, "equip-axe-peer").await?;
                Ok(())
            },
        )
        .await??;
        if equipped.status != CommandStatus::Accepted
            || equipped.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
        {
            let detail = bots[index].client()?.session_mut().last_refusal_detail();
            let observed = bots[index].client()?.inventory().map(|inventory| {
                let carried = inventory
                    .entries
                    .iter()
                    .filter(|entry| entry.item_definition_ref == axe)
                    .map(|entry| entry.count.get())
                    .collect::<Vec<_>>();
                format!(
                    "equipment={:?};backpack={:?};axe_ref={axe};axe_direct_counts={carried:?}",
                    inventory.equipment, inventory.main_backpack,
                )
            });
            return Err(format!(
                "axe equip refused:{equipped:?};refusal_detail={detail:?};observed_inventory={observed:?}"
            )
            .into());
        }
        // The result precedes the inventory StateDelta on the wire.
        wait_observation(
            bots,
            tokio::time::Instant::now() + Duration::from_secs(5),
            &format!("axe command {} publishes equipment", equipped.command_id),
            |bots, _| {
                Ok(bots[index]
                    .session
                    .as_ref()
                    .and_then(|client| client.inventory())
                    .is_some_and(|inventory| {
                        inventory
                            .equipment
                            .iter()
                            .any(|entry| entry.item.item_definition_ref == axe)
                    }))
            },
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn attack_target(bot: &mut Bot<'_, '_>, target: Option<&EntityRef>) -> TestResult {
    let outcome = bot.client()?.session_mut().attack_target(target).await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != attack::AttackIntentDisposition::Ok
    {
        return Err(format!(
            "attack status={:?};disposition={:?};source:crates/gameplay/dispatch/src/gameplay_transport/composed_admission/combat.rs:4;reason-detail=not-carried-by-ATTACK_V1;reply={outcome:?}",
            outcome.status, outcome.disposition
        ).into());
    }
    Ok(())
}

/// Busy uses the shared helper; real combat blocks expire on server time.
async fn logout(bot: &mut Bot<'_, '_>, deadline: tokio::time::Instant) -> TestResult {
    verdict::Harness::global().bounded_wait(deadline, "MP-combat-logout");
    let mut activity_due = tokio::time::Instant::now();
    let context = bot.context("logout-attempt");
    let mut observe = |attempt, detail: &str| {
        evidence(&format!("MP_BOT MP01 {context} attempt={attempt} {detail}"))
    };
    let mut last_refusal = None;
    tokio::time::timeout_at(deadline, async {
        // A failed hunt can exit before its own attack stop. End that intent
        // before waiting for the server's combat lock to expire.
        if bot
            .client()?
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.target.is_some())
        {
            attack_target(bot, None).await?;
        }
        loop {
            let (result, reply, attempts, busy_timed_out) =
                fixture_logout_retrying_busy_observed(bot.client()?, Some(&mut observe)).await?;
            match result {
                Some(LogoutResult::Accepted) => {
                    bot.session = None;
                    return Ok(());
                }
                Some(LogoutResult::InFight { retry_after_ms }) => {
                    evidence("FIXTURE_RETRY step=mp-combat-logout reason=in-fight");
                    last_refusal = Some(reply);
                    let retry_at = combat_logout_retry_at(
                        tokio::time::Instant::now(),
                        deadline,
                        retry_after_ms,
                    );
                    while tokio::time::Instant::now() < retry_at {
                        if tokio::time::Instant::now() >= activity_due {
                            super::super::full_e2ef7::player_turn(bot.client()?).await?;
                            activity_due = tokio::time::Instant::now() + Duration::from_secs(30);
                        }
                        let wait = retry_at.saturating_duration_since(tokio::time::Instant::now());
                        bot.client()?
                            .service_liveness(wait.min(Duration::from_millis(250)))
                            .await?;
                        bot.client()?.take_events();
                    }
                    if tokio::time::Instant::now() >= deadline {
                        break;
                    }
                }
                _ => {
                    return Err(format!(
                        "MP logout refused:{reply};attempts={attempts};busy_timed_out={busy_timed_out}"
                    ).into());
                }
            }
        }
        Err(format!("MP logout combat release deadline;last_refusal={last_refusal:?}").into())
    })
    .await
    .map_err(|_| format!("MP logout combat release deadline;last_refusal={last_refusal:?}"))?
}

fn combat_logout_retry_at(
    now: tokio::time::Instant,
    deadline: tokio::time::Instant,
    retry_after_ms: u32,
) -> tokio::time::Instant {
    (now + Duration::from_millis(u64::from(retry_after_ms).max(100))).min(deadline)
}

async fn logout_all(bots: &mut [Bot<'_, '_>]) -> TestResult {
    let mut failures = Vec::new();
    let mut pending = Vec::new();
    let deadline = tokio::time::Instant::now() + LOGOUT_BUDGET;
    for bot in bots.iter_mut().filter(|bot| bot.session.is_some()) {
        pending.push(Box::pin(logout_at_before(bot, "logout-all", deadline)));
    }
    while !pending.is_empty() {
        let result = std::future::poll_fn(|cx| {
            for index in 0..pending.len() {
                if let std::task::Poll::Ready(result) = pending[index].as_mut().poll(cx) {
                    drop(pending.remove(index));
                    return std::task::Poll::Ready(result);
                }
            }
            std::task::Poll::Pending
        })
        .await;
        if let Err(error) = result {
            failures.push(error.to_string());
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}

pub(super) async fn relog_all(bots: &mut [Bot<'_, '_>]) -> TestResult {
    logout_all(bots).await?;
    // A logout reply only closes the client exchange. Complete every prior holder's
    // durable release before starting any new session's liveness clock.
    for bot in bots.iter() {
        let released = wait_character_released(bot.pair, bot.index).await;
        bot.contextualize("relog-terminal-release", released)?;
    }
    for index in 0..bots.len() {
        let (readmitted, current) = bots.split_at_mut(index);
        let bot = current.first_mut().ok_or("relog bot absent")?;
        with_liveness(
            readmitted,
            "relog-pump",
            connect_bot(bot, 0xa5, "connect-relog"),
        )
        .await??;
        // Service only the already re-admitted sessions; the rest are intentionally closed.
        pump_at(&mut bots[..=index], "relog-pump").await?;
    }
    Ok(())
}

pub(super) async fn release_all(
    bots: &mut [Bot<'_, '_>],
    core: &SeamClients<'_>,
    packets: &SeamClients<'_>,
) -> TestResult {
    let mut failures = Vec::new();
    if let Err(error) = logout_all(bots).await {
        failures.push(error.to_string());
    }
    for bot in bots {
        bot.session = None;
    }
    for pair in [core, packets] {
        for index in 0..pair.accounts.len() {
            if let Err(error) = wait_character_released(pair, index).await {
                failures.push(error.to_string());
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; ").into())
    }
}

#[cfg(test)]
mod movement_tests {
    use super::*;

    #[test]
    fn combat_logout_wait_uses_client_retry_hint_within_deadline() {
        let now = tokio::time::Instant::now();
        let deadline = now + Duration::from_secs(15);
        assert_eq!(
            combat_logout_retry_at(now, deadline, 1_000),
            now + Duration::from_secs(1)
        );
        assert_eq!(combat_logout_retry_at(now, deadline, 60_000), deadline);
        assert_eq!(
            combat_logout_retry_at(now, deadline, 0),
            now + Duration::from_millis(100)
        );
    }

    #[test]
    fn group_planner_yields_the_junction_to_the_bot_that_must_cross() -> TestResult {
        let cell = |x, y| TilePos { x, y, floor: 7 };
        let junction = cell(1, 1);
        let left = cell(0, 1);
        let right = cell(2, 1);
        let stem = cell(1, 2);
        let landing = |at: TilePos, direction: StepDirection| {
            let (dx, dy) = direction.delta();
            let next = cell(
                u16::try_from(i32::from(at.x) + dx).ok()?,
                u16::try_from(i32::from(at.y) + dy).ok()?,
            );
            [junction, left, right, stem]
                .contains(&next)
                .then_some(next)
        };
        let mut positions = [stem, right];
        let mut routes = [
            GroupRoute {
                goal: junction,
                remaining: VecDeque::from([StepDirection::North]),
            },
            GroupRoute {
                goal: left,
                remaining: VecDeque::from([StepDirection::West; 2]),
            },
        ];
        for expected in [
            (1, StepDirection::West),
            (1, StepDirection::West),
            (0, StepDirection::North),
        ] {
            assert_eq!(plan_round(&mut routes, &positions, landing), [expected]);
            positions[expected.0] =
                landing(positions[expected.0], expected.1).ok_or("missing landing")?;
        }
        assert_eq!(positions, [junction, left]);
        Ok(())
    }

    #[test]
    fn group_planner_routes_both_bots_around_occupied_and_reserved_landings() -> TestResult {
        let cell = |x, y| TilePos { x, y, floor: 7 };
        let landing = |at: TilePos, direction| {
            let (x, y) = match direction {
                StepDirection::North => (at.x, at.y.checked_sub(1)?),
                StepDirection::East => (at.x.checked_add(1)?, at.y),
                StepDirection::South => (at.x, at.y.checked_add(1)?),
                StepDirection::West => (at.x.checked_sub(1)?, at.y),
                _ => return None,
            };
            (x <= 3 && y <= 2).then(|| cell(x, y))
        };
        let mut positions = [cell(0, 1), cell(1, 1)];
        let goals = [cell(3, 1), cell(0, 2)];
        let mut routes = [
            GroupRoute {
                goal: goals[0],
                remaining: VecDeque::from([StepDirection::East; 3]),
            },
            GroupRoute {
                goal: goals[1],
                remaining: VecDeque::from([StepDirection::South, StepDirection::West]),
            },
        ];
        // The old first step went east onto the second bot. The replanned steps must
        // leave both bots on distinct tiles all the way to their goals.
        for round in 0..8 {
            if positions == goals {
                break;
            }
            let mut next = positions;
            let mut reserved = BTreeSet::new();
            let steps = plan_round(&mut routes, &positions, landing);
            assert!(!steps.is_empty(), "stuck in round {round}: {positions:?}");
            for (actor, direction) in steps {
                let at = landing(positions[actor], direction).ok_or("missing landing")?;
                assert!(tile_available(&positions, actor, at), "occupied {at:?}");
                assert!(reserved.insert(at), "already reserved {at:?}");
                next[actor] = at;
            }
            positions = next;
        }
        assert_eq!(positions, goals);

        let positions = [cell(0, 0), cell(2, 0)];
        let mut routes = [
            GroupRoute {
                goal: cell(1, 0),
                remaining: VecDeque::from([StepDirection::East]),
            },
            GroupRoute {
                goal: cell(0, 1),
                remaining: VecDeque::from([
                    StepDirection::West,
                    StepDirection::West,
                    StepDirection::South,
                ]),
            },
        ];
        assert_eq!(
            plan_round(&mut routes, &positions, landing),
            [(0, StepDirection::East), (1, StepDirection::South)],
            "the second bot must route around the first bot's reserved landing"
        );
        Ok(())
    }
}

fn spend_group_round(remaining: usize) -> Option<usize> {
    remaining.checked_sub(1)
}

#[test]
fn group_replans_exhaust_the_original_budget() {
    assert_eq!(spend_group_round(1), Some(0));
    assert_eq!(spend_group_round(0), None);
}
