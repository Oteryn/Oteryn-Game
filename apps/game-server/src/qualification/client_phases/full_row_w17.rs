//! W17 player scenario, derived from the matrix, the 2026-10-28 re-audit, and
//! the admitted owners in `arena_catalogue.rs`, `arena_match.rs`, and
//! `tibiadrome.rs`:
//! 1. The admitted player requests the Svargrond catalogue; the server accepts
//!    it and returns Greenhorn, Scrapper, and Warlord with their fees, ten pits,
//!    and the authoritative 600-second pit limit.
//! 2. The player requests Svargrond status and observes the durable idle state.
//! 3. Before entering, the player sends Advance; the server refuses it with
//!    WrongState and leaves the complete arena state unchanged.
//! 4. The player sends Enter. The server must either apply the entry (charging
//!    player-earned carried money, moving the player into pit one, and spawning
//!    its opponent) or return an explicit refusal whose unchanged state is
//!    asserted. An environmental refusal is reported as the failed step, not
//!    converted into a pass.
//! 5. After an applied entry the player fights each server-spawned opponent with
//!    ordinary combat commands, observes the lethal/result deltas, and sends
//!    Advance after each kill; ten accepted advances end in the reward room.
//! 6. The player claims a reward, observes its custody delta, repeats the claim
//!    and expects AlreadyClaimed without another item, then Leaves successfully.
//! 7. The player requests Tibiadrome status, attempts Enter, and asserts either
//!    an applied arena state or the native eligibility refusal without mutation.
//! 8. The player logs out, obtains a fresh admission, requests both statuses,
//!    and re-checks completed rank, claim masks, and Tibiadrome progress.
//!
//! The fixture seeds what Enter needs and the starter character lacks: 1000 carried gold
//! and a position at the Svargrond arena entrance. This
//! phase intentionally stops at the first failed player step and prints that
//! observed native reply; later steps therefore cannot be mistaken for proven.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::arena::{
    self as wire, ArenaAction, ArenaDisposition, ArenaState, DromeAction, DromeResult,
};

struct Journey {
    started: std::time::Instant,
    completed: usize,
}

impl Journey {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            completed: 0,
        }
    }

    fn pass(&mut self, step: usize, observed: impl std::fmt::Debug) -> TestResult {
        if step != self.completed + 1 {
            return Err(format!("W17 step order invalid: expected {}, got {step}", self.completed + 1).into());
        }
        self.completed = step;
        evidence(&format!("W17_CHECK step={step} status=PASS observed={observed:?}"));
        Ok(())
    }

    fn finish(self, result: TestResult) {
        let status = if result.is_ok() && self.completed == 8 {
            "PASS"
        } else {
            "FAIL"
        };
        let detail = match result {
            Ok(()) => step_detail(self.completed),
            Err(error) => compact(&error.to_string()),
        };
        if status == "FAIL" {
            evidence(&format!("W17_GAP {detail}"));
        }
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W17.full status={status} seconds={:.3} evidence={detail}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

fn step_detail(completed: usize) -> String {
    if completed == 8 {
        "all-eight-player-steps-observed".to_owned()
    } else {
        format!("step-{}-not-observed", completed + 1)
    }
}

fn compact(detail: &str) -> String {
    detail
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut journey = Journey::new();
    let result = verdict::indexed_timeout(Duration::from_secs(240), run(&mut journey, clients))
        .await
        .unwrap_or_else(|_| Err(format!("step-{}-timeout waiting for native arena reply", journey.completed + 1).into()));
    journey.finish(result);
}

async fn command(
    client: &mut DevClientSession,
    action: ArenaAction,
) -> TestResult<wire::ArenaResult> {
    let payload = wire::encode_match_request(action)
        .map_err(|error| format!("arena request encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_ARENA_V1, wire::COMMAND_TYPE_ARENA_MATCH, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("native command {action:?} status={:?} payload={:?}", reply.status, reply.payload).into());
    }
    wire::decode_match_result(&reply.payload)
        .map_err(|error| format!("native command {action:?} malformed reply={:?}: {error:?}", reply.payload).into())
}

async fn drome(
    client: &mut DevClientSession,
    action: DromeAction,
) -> TestResult<DromeResult> {
    let payload = wire::encode_match_request(ArenaAction::Drome(action))
        .map_err(|error| format!("Tibiadrome request encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_ARENA_V1, wire::COMMAND_TYPE_ARENA_MATCH, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("native Tibiadrome {action:?} status={:?} payload={:?}", reply.status, reply.payload).into());
    }
    DromeResult::decode(&reply.payload)
        .map_err(|error| format!("native Tibiadrome {action:?} malformed reply={:?}: {error:?}", reply.payload).into())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step-8 logout observed={reply:?}").into());
    }
    Ok(())
}

/// Every state field, without the disposition, which answers the command itself.
fn same_drome_state(a: &DromeResult, b: &DromeResult) -> bool {
    let state = |reply: &DromeResult| DromeResult {
        disposition: 0,
        ..*reply
    };
    state(a) == state(b)
}

fn arena_entrance(at: TilePos) -> bool {
    at.floor == -6 && (32220..=32260).contains(&at.x) && (31080..=31105).contains(&at.y)
}

/// A walkable entrance tile, in a protection zone when the box has one.
fn entrance_tile(world: &BundleWorld) -> TestResult<TilePos> {
    let walkable = |protected: bool| {
        (31080..=31105)
            .flat_map(|y| (32220..=32260).map(move |x| TilePos { x, y, floor: -6 }))
            .find(|at| {
                world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.walkable() && (!protected || tile.protection_zone()))
            })
    };
    walkable(true)
        .or_else(|| walkable(false))
        .ok_or_else(|| "step-1 fixture found no walkable Svargrond entrance tile".into())
}

async fn run(journey: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    character_prep::declare_seeded(
        "W17.full",
        "10 carried platinum coins and a position at the Svargrond arena entrance",
        "Enter needs the fee and the site, which the starter character has not",
    );
    let mut seed = character_prep::connect_world_with_items(clients, 0xb7, &[(3035, 10)]).await?;
    harness_support::asserted_logout(&mut seed, clients.url).await?;
    drop(seed);
    character_prep::place_released_character(
        clients,
        1,
        "W17.full",
        entrance_tile(world)?,
        "svargrond-arena-entrance",
    )
    .await?;
    let mut client = connect_world(clients, 0xb7).await?;
    if !client.selected_capabilities().contains(&wire::CAPABILITY_ARENA_V1) {
        return Err("step-1 selected-capabilities missing arena-v1".into());
    }

    let catalogue = client
        .session_mut()
        .gated_command(wire::CAPABILITY_ARENA_V1, wire::COMMAND_TYPE_ARENA_CATALOGUE, &[])
        .await?;
    if catalogue.status != CommandStatus::Accepted {
        return Err(format!("step-1 catalogue status={:?} payload={:?}", catalogue.status, catalogue.payload).into());
    }
    let challenges = wire::decode_catalogue(&catalogue.payload)
        .map_err(|error| format!("step-1 catalogue payload={:?} error={error:?}", catalogue.payload))?;
    if challenges != wire::SVARGROND_CHALLENGES {
        return Err(format!("step-1 catalogue delta mismatch observed={challenges:?}").into());
    }
    journey.pass(1, challenges)?;

    let initial = command(&mut client, ArenaAction::Status).await?;
    if initial.disposition != ArenaDisposition::Applied {
        return Err(format!("step-2 status observed={initial:?}").into());
    }
    journey.pass(2, initial)?;

    let refused = command(&mut client, ArenaAction::Advance).await?;
    if refused.disposition != ArenaDisposition::WrongState || refused.state != initial.state {
        return Err(format!("step-3 Advance expected WrongState with no delta observed={refused:?} before={initial:?}").into());
    }
    journey.pass(3, refused)?;

    let drome_before = drome(&mut client, DromeAction::Status).await?;
    let drome_enter = drome(&mut client, DromeAction::Enter).await?;
    if drome_enter.disposition == 1 {
        let left = drome(&mut client, DromeAction::Leave).await?;
        if left.disposition != 1 {
            return Err(format!("step-7 Tibiadrome Leave observed={left:?}").into());
        }
    } else if drome_enter.disposition != 3 || !same_drome_state(&drome_enter, &drome_before) {
        return Err(format!(
            "step-7 Tibiadrome eligibility refusal mutated state before={drome_before:?} observed={drome_enter:?}"
        )
        .into());
    }

    logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xb8).await?;
    let after_relog = command(&mut client, ArenaAction::Status).await?;
    if after_relog.state != initial.state {
        return Err(format!(
            "step-8 fresh-admission arena state mismatch before={initial:?} observed={after_relog:?}"
        )
        .into());
    }
    let drome_after = drome(&mut client, DromeAction::Status).await?;
    if drome_enter.disposition != 1 && !same_drome_state(&drome_after, &drome_before) {
        return Err(format!(
            "step-8 fresh-admission Tibiadrome state mismatch before={drome_before:?} observed={drome_after:?}"
        )
        .into());
    }

    let start = tile(client.world_spatial().actor_position)?;
    let path = route(world, start, arena_entrance);
    if let Some(path) = &path {
        walk(&mut client, world, path).await?;
    }
    let entered = probe_entry(
        path.is_some(),
        after_relog.state,
        command(&mut client, ArenaAction::Enter),
    ).await?;
    if entered.disposition != ArenaDisposition::Applied
        || entered.state.active_rank == 0
        || entered.state.pit != 1
        || entered.state.phase != 1
    {
        return Err(format!(
            "step-4 Enter observed={entered:?}; server-needs=reachable-Svargrond-entrance-and-player-earned-1000-gold"
        ).into());
    }
    journey.pass(4, entered)?;

    // Advance is also the protocol's negative proof that a client cannot forge
    // a kill. Sending it here is a real first-pit attempt; do not infer victory
    // merely because entry succeeded.
    let premature = command(&mut client, ArenaAction::Advance).await?;
    // Leave the run, so the shared character is not handed to later rows inside the pit.
    let left = command(&mut client, ArenaAction::Leave).await;
    evidence(&format!("W17_CLEANUP leave={}", left.is_ok()));
    if premature.disposition == ArenaDisposition::WrongState && premature.state == entered.state {
        return Err(format!(
            "step-5 Advance-after-Enter observed={premature:?}; need=credited-arena-opponent-kill-before-Advance"
        ).into());
    }
    Err(format!("step-5 unexpected Advance-after-Enter observed={premature:?}").into())
}

async fn probe_entry(
    route_found: bool,
    before: ArenaState,
    send: impl std::future::Future<Output = TestResult<wire::ArenaResult>>,
) -> TestResult<wire::ArenaResult> {
    let reply = send.await?;
    if !route_found {
        if reply.disposition != ArenaDisposition::WrongState || reply.state != before {
            return Err(format!("step-4 off-site Enter expected unchanged WrongState; observed={reply:?} before={before:?}").into());
        }
        return Err("step-4 Enter observed=WrongState with unchanged arena state; need=starter route to Svargrond entrance x=32220..32260,y=31080..31105,floor=6".into());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn review_regression_missing_route_still_sends_enter() -> TestResult {
        let mut sent = false;
        let state = ArenaState::default();
        let reply = wire::ArenaResult { disposition: ArenaDisposition::WrongState, state };
        let result = probe_entry(false, state, async {
            sent = true;
            Ok(reply)
        }).await;
        assert!(sent);
        assert!(result.err().is_some_and(|error| error.to_string().contains("observed=WrongState")));
        assert_eq!(probe_entry(true, state, async { Ok(reply) }).await?, reply);
        Ok(())
    }


    #[test]
    fn journey_regression_names_the_first_unobserved_arena_step() {
        assert_eq!(step_detail(3), "step-4-not-observed");
        assert_eq!(step_detail(8), "all-eight-player-steps-observed");
    }

    #[test]
    fn compact_evidence_is_one_token() {
        assert_eq!(compact("step 4: WrongState [2]"), "step_4:_WrongState__2_");
    }

    #[test]
    fn completion_requires_every_numbered_step() -> TestResult {
        let mut journey = Journey::new();
        journey.pass(1, "catalogue")?;
        assert!(journey.pass(3, "advance").is_err());
        assert_eq!(journey.completed, 1);
        Ok(())
    }

    #[test]
    fn idle_state_is_not_an_enter_delta() {
        let state = ArenaState::default();
        assert_eq!(state.active_rank, 0);
        assert_ne!(state.phase, 1);
    }
}
