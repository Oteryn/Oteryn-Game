//! W17 player scenario, derived from the matrix, the 2026-10-28 re-audit, and
//! the admitted owners in `arena_catalogue.rs`, `arena_match.rs`, and
//! `tibiadrome.rs`:
//! 1. The admitted player requests the Svargrond catalogue; the server accepts
//!    it and returns Greenhorn, Scrapper, and Warlord with their fees, ten pits,
//!    and the authoritative 600-second pit limit.
//! 2. The player requests Svargrond status and observes the durable idle state.
//! 3. Away from Svargrond the player sends Advance and Enter; both are refused
//!    with WrongState and the arena state stays unchanged.
//! 4. A strong Knight (declared fixture) stands at the arena entrance and sends
//!    Enter: ten platinum pay the 1,000 gold fee, the player stands in pit one and
//!    Advance is refused while the opponent lives.
//! 5. The Knight kills the authored opponent of each of the ten pits. Advance moves
//!    to the next pit and after the tenth to the reward room.
//! 6. The player claims the backpack and the trophy, sees both items, and gets
//!    AlreadyClaimed without another item for a repeat and for a second chest
//!    prize. Leave puts the player back at the entrance.
//! 7. The Tibiadrome Enter is applied and left again, or refused by the native
//!    eligibility rule without mutation.
//! 8. A fresh admission shows the completed rank, the claims, the items and the
//!    Tibiadrome state again.

use super::*;
use full_row_w07::{FIGHTER, fighter_slots, prepare_fighter};
use full_row_w19b::{await_carried, carried, changed};
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_gameplay_durability::durability::arena_match::donor;
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::arena::{
    self as wire, ArenaAction, ArenaDisposition, ArenaState, DromeAction, DromeResult,
};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};

struct Journey {
    started: std::time::Instant,
    completed: std::collections::BTreeSet<usize>,
}

impl Journey {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            completed: std::collections::BTreeSet::new(),
        }
    }

    fn pass(&mut self, step: usize, observed: impl std::fmt::Debug) -> TestResult {
        if !self.completed.insert(step) {
            return Err(format!("W17 step {step} passed twice").into());
        }
        evidence(&format!(
            "W17_CHECK step={step} status=PASS observed={observed:?}"
        ));
        Ok(())
    }

    fn finish(self, result: TestResult) {
        let status = if result.is_ok() && self.completed.len() == 8 {
            "PASS"
        } else {
            "FAIL"
        };
        let detail = match result {
            Ok(()) => step_detail(self.completed.len()),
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
    let result = verdict::indexed_timeout(Duration::from_secs(1100), run(&mut journey, clients))
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "step-{}-timeout waiting for native arena reply",
                journey.completed.len() + 1
            )
            .into())
        });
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
        .settled_reply(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native command {action:?} status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    wire::decode_match_result(&reply.payload).map_err(|error| {
        format!(
            "native command {action:?} malformed reply={:?}: {error:?}",
            reply.payload
        )
        .into()
    })
}

async fn drome(client: &mut DevClientSession, action: DromeAction) -> TestResult<DromeResult> {
    let payload = wire::encode_match_request(ArenaAction::Drome(action))
        .map_err(|error| format!("Tibiadrome request encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native Tibiadrome {action:?} status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    DromeResult::decode(&reply.payload).map_err(|error| {
        format!(
            "native Tibiadrome {action:?} malformed reply={:?}: {error:?}",
            reply.payload
        )
        .into()
    })
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step-8 logout observed={reply:?}").into());
    }
    Ok(())
}

/// The pits need nothing from the visit that asks and is refused, so they run after its failure.
async fn run(journey: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    let visit = character_prep::part("W17", "visit", 180, visit(journey, clients)).await;
    let (accounts, characters) = fighter_slots(clients).await?;
    let fighter = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    svargrond(journey, &fighter).await?;
    let (drome_enter, drome_after) = visit.ok_or("the first visit failed, see W17_GAP visit")?;
    journey.pass(7, (drome_enter, drome_after))
}

async fn visit(
    journey: &mut Journey,
    clients: &SeamClients<'_>,
) -> TestResult<(DromeResult, DromeResult)> {
    let mut client = connect_world(clients, 0xb7).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_ARENA_V1)
    {
        return Err("step-1 selected-capabilities missing arena-v1".into());
    }

    let catalogue = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_CATALOGUE,
            &[],
        )
        .await?;
    if catalogue.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 catalogue status={:?} payload={:?}",
            catalogue.status, catalogue.payload
        )
        .into());
    }
    let challenges = wire::decode_catalogue(&catalogue.payload).map_err(|error| {
        format!(
            "step-1 catalogue payload={:?} error={error:?}",
            catalogue.payload
        )
    })?;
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
    let away = command(&mut client, ArenaAction::Enter).await?;
    require_refused("step-3 off-site Enter", initial.state, away)?;
    journey.pass(3, (refused, away))?;

    let drome_before = drome(&mut client, DromeAction::Status).await?;
    let drome_enter = drome(&mut client, DromeAction::Enter).await?;
    if drome_enter.disposition == 1 {
        let left = drome(&mut client, DromeAction::Leave).await?;
        if left.disposition != 1 {
            return Err(format!("step-7 Tibiadrome Leave observed={left:?}").into());
        }
    } else if drome_enter.disposition != 3
        || (DromeResult {
            disposition: drome_before.disposition,
            ..drome_enter
        }) != drome_before
    {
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
    if drome_enter.disposition != 1 && drome_after != drome_before {
        return Err(format!(
            "step-8 fresh-admission Tibiadrome state mismatch before={drome_before:?} observed={drome_after:?}"
        )
        .into());
    }

    logout(&mut client).await?;
    Ok((drome_enter, drome_after))
}

const PLATINUM: u32 = 3035;
const FEE_IN_PLATINUM: u32 = 10;
const BACKPACK: ArenaAction = claim(2);
const TROPHY: ArenaAction = claim(4);

const fn claim(category: u8) -> ArenaAction {
    ArenaAction::ClaimReward {
        rank: 1,
        category,
        choice: 1,
    }
}

fn arena_tile((x, y, z): (i32, i32, i16)) -> TestResult<TilePos> {
    Ok(TilePos {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: i8::try_from(-z)?,
    })
}

/// The same run state; the pit clock may have moved on.
fn same_run(left: ArenaState, right: ArenaState) -> bool {
    ArenaState {
        remaining_seconds: right.remaining_seconds,
        ..left
    } == right
}

fn require_refused(step: &str, before: ArenaState, reply: wire::ArenaResult) -> TestResult {
    if reply.disposition != ArenaDisposition::WrongState || !same_run(reply.state, before) {
        return Err(format!(
            "{step} expected unchanged WrongState; observed={reply:?} before={before:?}"
        )
        .into());
    }
    Ok(())
}

/// Ask again while the server says Busy.
async fn settled(
    client: &mut DevClientSession,
    action: ArenaAction,
) -> TestResult<wire::ArenaResult> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let reply = command(client, action).await?;
        if reply.disposition != ArenaDisposition::Busy || tokio::time::Instant::now() >= deadline {
            return Ok(reply);
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

/// Wait until the player stands within `reach` tiles of `goal`.
async fn await_near(
    client: &mut DevClientSession,
    step: &str,
    goal: TilePos,
    reach: u16,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let at = tile(client.world_spatial().actor_position)?;
        if at.floor == goal.floor && at.x.abs_diff(goal.x).max(at.y.abs_diff(goal.y)) <= reach {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{step} observed=player-at-{at:?} need={goal:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Kill the opponent of this pit; the server alone credits the victory.
async fn win_pit(client: &mut DevClientSession, pit: u8) -> TestResult<ArenaState> {
    let key = format!(
        "oteryn:creature.{}",
        donor::OPPONENTS[0][usize::from(pit) - 1]
    );
    let name = creature_sweep::display_name(&key)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    verdict::Harness::global().bounded_wait(deadline, "arena-opponent");
    let (mut target, mut kills) = (None, 0_usize);
    let mut lowest_health = u64::MAX;
    let mut next_heal = tokio::time::Instant::now();
    let mana = provisioning::item_reference(&provisioning::item_index()?, 237)?;
    let mut next_drink = next_heal;
    let mut next_spell = next_heal;
    // A player follows the opponent, and clicks it again when no hit has shown for a while.
    let modes = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    };
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step-5 pit={pit} chase refused: {reply:?}").into());
    }
    let (mut attacked_at, mut clicks) = (tokio::time::Instant::now(), 0_usize);
    let mut last_seen = None;
    loop {
        // Ten fights in a row wound even a strong Knight, so they heal as a player does.
        if let Some(vitals) = client.actor_vitals().copied() {
            let health = u64::from(vitals.health);
            lowest_health = lowest_health.min(health);
            if vitals.mana < vitals.max_mana / 2
                && tokio::time::Instant::now() >= next_drink
                && let Some(handle) = client.inventory().and_then(|inventory| {
                    inventory
                        .entries
                        .iter()
                        .find(|entry| entry.item_definition_ref == mana)
                        .map(|entry| entry.handle)
                })
            {
                character_prep::use_item_unless_busy(client, handle, Duration::from_secs(2))
                    .await?;
                next_drink = tokio::time::Instant::now() + Duration::from_secs(1);
            }
            if health * 10 < u64::from(vitals.max_health) * 7
                && tokio::time::Instant::now() >= next_heal
            {
                next_heal = tokio::time::Instant::now() + Duration::from_millis(1_200);
                client
                    .chat(&oteryn_protocol_oteryn::chat::ChatIntent::Say {
                        mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                        text: "exura ico".into(),
                    })
                    .await?;
            }
        }
        // Armour, defence and healing of the later opponents outlast plain axe swings.
        if target.is_some() && tokio::time::Instant::now() >= next_spell {
            next_spell = tokio::time::Instant::now() + Duration::from_millis(6_200);
            client
                .chat(&oteryn_protocol_oteryn::chat::ChatIntent::Say {
                    mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                    text: "exori ico".into(),
                })
                .await?;
        }
        let next = client.world_entities().and_then(|entities| {
            // The animals of the snow around the pits are in view too.
            entities
                .iter()
                .find(|entity| {
                    entity.kind == EntityKind::Creature
                        && entity
                            .display_name
                            .as_ref()
                            .and_then(|label| label.as_str().ok())
                            .is_some_and(|shown| shown.eq_ignore_ascii_case(name))
                })
                .copied()
        });
        if let Some(next) = next {
            last_seen = Some((next.position, next.detail));
        }
        match next {
            Some(next)
                if target != Some(next.entity)
                    || attacked_at.elapsed() >= Duration::from_secs(10) =>
            {
                let attack = client
                    .session_mut()
                    .attack_target(Some(&next.entity))
                    .await?;
                clicks += 1;
                attacked_at = tokio::time::Instant::now();
                if attack.disposition == AttackIntentDisposition::Ok {
                    target = Some(next.entity);
                }
            }
            _ => {}
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        for event in client.take_events() {
            let facts = match event {
                SessionEvent::AnalyserFacts(delta) => delta.value,
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    delta.value.into_iter().map(|fact| fact.fact).collect()
                }
                _ => continue,
            };
            kills += facts
                .iter()
                .filter(|fact| matches!(fact, AnalyserFact::Kill { .. }))
                .count();
        }
        if kills > 0 {
            let won = settled(client, ArenaAction::Status).await?;
            if won.state.phase == 2 && won.state.pit == pit {
                evidence(&format!("W17_PIT pit={pit} opponent={key} kills={kills}"));
                return Ok(won.state);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step-5 pit={pit} opponent={key} observed=no-victory kills={kills} lowest-health={lowest_health} clicks={clicks} opponent-last={last_seen:?} at={:?} vitals={:?}",
                client.world_spatial().actor_position,
                client.actor_vitals()
            )
            .into());
        }
    }
}

async fn svargrond(journey: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    prepare_fighter(clients, "W17.full").await?;
    character_prep::declare_seeded(
        "W17.full",
        "body armour, legs, boots, helmet, physical royal axe and 90 strong mana potions",
        "nobody enters the last pit without armour; every fight is played",
    );
    let mut seed = connect_character(clients, 0xb9, FIGHTER).await?;
    // The set carries its own weapon, so the build's axe leaves the hands first.
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    full_e2ef5::unequip(
        &mut seed,
        &[EquipmentSlot::RightHand, EquipmentSlot::LeftHand],
    )
    .await?;
    // Pieces a level 250 knight may wear, with the grants in ascending order.
    let armour = [
        (3366, EquipmentSlot::Armor),
        (4033, EquipmentSlot::Feet),
        // Orcus is immune to the fire component of a phantasmal axe.
        (7434, EquipmentSlot::RightHand),
        (13999, EquipmentSlot::Legs),
        (31577, EquipmentSlot::Head),
    ];
    // One admission takes one grant.
    let kit: Vec<_> = std::iter::once((237, 90))
        .chain(armour.iter().map(|&(id, _)| (id, 1)))
        .collect();
    character_prep::grant_items(&seed, &kit).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let mut seed = connect_character(clients, 0xb9, FIGHTER).await?;
    full_row_w02::wear_armour(&mut seed, &armour).await?;
    let earlier = carried(&seed)?;
    character_prep::grant_items(&seed, &[(PLATINUM, FEE_IN_PLATINUM)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let entrance = arena_tile(donor::KICK)?;
    character_prep::place_released_character(
        clients,
        FIGHTER,
        "W17.full",
        entrance,
        "svargrond-arena-entrance",
    )
    .await?;
    let mut client = connect_character(clients, 0xb9, FIGHTER).await?;
    let paid = changed(&earlier, &[(PLATINUM, i64::from(FEE_IN_PLATINUM))])?;
    await_carried(&mut client, "step-4-seed", &paid).await?;

    let entered = settled(&mut client, ArenaAction::Enter).await?;
    let state = entered.state;
    if entered.disposition != ArenaDisposition::Applied
        || (state.active_rank, state.pit, state.phase) != (1, 1, 1)
        || !(1..=u32::from(wire::SVARGROND_PIT_SECONDS)).contains(&state.remaining_seconds)
    {
        return Err(format!("step-4 Enter observed={entered:?}").into());
    }
    await_carried(&mut client, "step-4-fee", &earlier).await?;
    let pit_center = |pit: u8| {
        let (x, y) = donor::CENTERS[usize::from(pit) - 1];
        arena_tile((x, y, 7))
    };
    await_near(&mut client, "step-4 pit=1", pit_center(1)?, 1).await?;
    let premature = command(&mut client, ArenaAction::Advance).await?;
    require_refused("step-4 Advance before the kill", state, premature)?;
    journey.pass(4, entered)?;

    let modes = oteryn_protocol_oteryn::attack::FightModes {
        chase: oteryn_protocol_oteryn::attack::ChaseMode::Chase,
        ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
    };
    client.session_mut().set_fight_modes(&modes).await?;
    for pit in 1..=10_u8 {
        win_pit(&mut client, pit).await?;
        let next = settled(&mut client, ArenaAction::Advance).await?;
        let state = next.state;
        let expected = if pit == 10 {
            (1, 0, 3)
        } else {
            (0, pit + 1, 1)
        };
        if next.disposition != ArenaDisposition::Applied
            || (state.completed_rank, state.pit, state.phase) != expected
        {
            return Err(format!("step-5 Advance pit={pit} observed={next:?}").into());
        }
        let goal = if pit == 10 {
            arena_tile(donor::REWARD_ROOM)?
        } else {
            pit_center(pit + 1)?
        };
        await_near(&mut client, &format!("step-5 after-pit={pit}"), goal, 1).await?;
    }
    journey.pass(5, "ten-pits-won")?;

    let prize = |category| -> TestResult<u32> {
        let reward = donor::reward(1, category, 1).ok_or("step-6 need=authored-reward")?;
        Ok(u32::from(reward.root))
    };
    let mut items = carried(&client)?;
    for (action, category) in [(BACKPACK, 2), (TROPHY, 4)] {
        let claimed = settled(&mut client, action).await?;
        if claimed.disposition != ArenaDisposition::Applied {
            return Err(format!("step-6 claim category={category} observed={claimed:?}").into());
        }
        items = changed(&items, &[(prize(category)?, 1)])?;
        await_carried(&mut client, "step-6-claim", &items).await?;
    }
    for action in [BACKPACK, claim(3), TROPHY] {
        let repeat = settled(&mut client, action).await?;
        if repeat.disposition != ArenaDisposition::AlreadyClaimed {
            return Err(format!("step-6 repeat {action:?} observed={repeat:?}").into());
        }
        client.service_liveness(Duration::from_millis(300)).await?;
        await_carried(&mut client, "step-6-repeat", &items).await?;
    }
    let left = settled(&mut client, ArenaAction::Leave).await?;
    if left.disposition != ArenaDisposition::Applied || left.state.active_rank != 0 {
        return Err(format!("step-6 Leave observed={left:?}").into());
    }
    await_near(&mut client, "step-6 Leave", entrance, 1).await?;
    journey.pass(6, left)?;

    full_row_p05::logout_after_combat(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb9, FIGHTER).await?;
    let kept = command(&mut fresh, ArenaAction::Status).await?;
    if kept.state != left.state
        || kept.state.completed_rank != 1
        || kept.state.claimed_masks != [0b1010, 0, 0]
    {
        return Err(format!("step-8 arena state observed={kept:?} need={left:?}").into());
    }
    await_carried(&mut fresh, "step-8-items", &items).await?;
    journey.pass(8, kept)?;
    harness_support::seed_logout(&mut fresh).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_unchanged_wrong_state_counts_as_a_refusal() {
        let state = ArenaState {
            pit: 1,
            remaining_seconds: 300,
            ..ArenaState::default()
        };
        let reply = |disposition, state| wire::ArenaResult { disposition, state };
        let later = ArenaState {
            remaining_seconds: 299,
            ..state
        };
        let moved = ArenaState { pit: 2, ..state };
        assert!(require_refused("t", state, reply(ArenaDisposition::WrongState, later)).is_ok());
        assert!(require_refused("t", state, reply(ArenaDisposition::WrongState, moved)).is_err());
        assert!(require_refused("t", state, reply(ArenaDisposition::Applied, state)).is_err());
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
        assert!(journey.pass(1, "again").is_err());
        assert_eq!(journey.completed.len(), 1);
        Ok(())
    }

    #[test]
    fn idle_state_is_not_an_enter_delta() {
        let state = ArenaState::default();
        assert_eq!(state.active_rank, 0);
        assert_ne!(state.phase, 1);
    }
}
