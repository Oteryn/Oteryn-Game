//! C04 full-row journey, derived from the matrix, re-audit, and the cast gate owner.
//!
//! 1. Admit the provisioned Character in the temple PZ; send an aggressive indexed CAST and
//!    require a rejected command and cast disposition, no vitals delta, and no mana change.
//! 2. Walk out of the PZ using native STEP commands; send the same CAST and require `Cast`, an
//!    authoritative vitals delta, and the exact mana debit.
//! 3. Probe the primary group with a distinct spell, then retry the original spell after all
//!    its group timers expire and before its individual timer expires. Require both refusals
//!    to report `CoolingDown` without spending mana.
//! 4. Isolate the secondary group on a declared level-100 premium Sorcerer: cast exori gran flam,
//!    wait until its two second attack group is over, and require exori gran vis to be refused by
//!    the shared eight second special group alone, without spending mana; then require it to cast
//!    once that group is over. The ordinary Character has no spell with a second group. The leg
//!    runs before the journey, so both Characters never share the protection zone boundary.
//! 5. Declared fixture: no creature that casts fear has an authored spawn within a player's
//!    walk, so the qualification control socket places up to eight devoted radiant paragons on open
//!    ground. Send ATTACK, wait for the server's feared condition status from the creatures' own
//!    spell, then send the ordinary spell CAST; require `Rejected`, no delta, and no debit.
//!    Leave their sight afterwards, so that they cannot cast fear again in steps 6 and 7.
//! 6. After fear expires, send CAST again and require a normal cast and debit.
//! 7. Walk into the protection zone, where a fight does not hold a LOGOUT. LOGOUT, obtain a fresh admission, and re-query vitals/conditions; require the paid mana to
//!    remain paid, fear to be absent, and, outside the zone again, a post-cooldown cast to work.
//!    Cooldowns and conditions
//!    are temporal rather than durable; the durable re-check is the committed mana state.

use super::full_row_c01::admission_error;
use super::*;
use oteryn_dev_client::{CastOutcome, DevClientSession};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::condition_status::{
    CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatus,
};
use std::num::NonZeroU32;
use tokio::time::Instant;

struct Row {
    started: std::time::Instant,
    completed: usize,
    failure: Option<String>,
}

impl Row {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            completed: 0,
            failure: None,
        }
    }

    fn pass(&mut self, step: usize, observed: impl std::fmt::Debug) {
        self.completed = step;
        evidence(&format!("C04_CHECK step={step} PASS observed={observed:?}"));
    }

    fn finish(mut self, result: TestResult) {
        if let Err(error) = result {
            let detail = error.to_string();
            self.failure = Some(if detail.starts_with("step=") {
                detail
            } else {
                format!("step={} observed={detail}", self.completed + 1)
            });
        }
        if let Some(failure) = &self.failure {
            evidence(&format!(
                "C04_GAP {failure}"
            ));
        }
        evidence(&format!(
            "e2e_all scenario=C04.full status={} seconds={:.3}{}",
            if self.failure.is_none() && self.completed == 7 {
                "PASS"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64(),
            self.failure.as_ref().map_or(String::new(), |value| format!(
                " evidence={}",
                evidence_token(value)
            )),
        ));
    }
}

pub(super) fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._:-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn refused_without_cost(
    status: CommandStatus,
    disposition: SpellCastDisposition,
    has_vitals_delta: bool,
    mana_before: u32,
    mana_after: u32,
) -> bool {
    status == CommandStatus::Rejected
        && disposition == SpellCastDisposition::Rejected
        && !has_vitals_delta
        && mana_before == mana_after
}

fn spell_book() -> TestResult<crate::spell::SpellBook> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(
        &root.join("content/spells.manifest.json"),
    )?;
    let catalog =
        crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)?;
    let selections = crate::spell::executable_catalog::compile_source_selection(
        &input.source_selection.bytes,
        &input.source_selection.sha256,
        &catalog,
    )?;
    Ok(catalog.into_spell_book_with_selections(&selections)?)
}

fn index(book: &crate::spell::SpellBook, words: &str) -> TestResult<std::num::NonZeroU32> {
    let wanted = &book
        .spoken(words)
        .ok_or_else(|| format!("served spell absent: {words}"))?
        .spell
        .key;
    (1..=book.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .find(|i| book.indexed(*i).is_some_and(|spell| &spell.key == wanted))
        .ok_or_else(|| format!("served spell has no index: {words}").into())
}

async fn conditions(client: &mut DevClientSession) -> TestResult<ConditionStatus> {
    let reply = client
        .session_mut()
        .settled_reply(
            CAPABILITY_CONDITION_STATUS_V1,
            COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("CONDITION_STATUS query reply={reply:?}").into());
    }
    ConditionStatus::decode(&reply.payload).ok_or_else(|| "malformed CONDITION_STATUS reply".into())
}

fn mana(client: &DevClientSession) -> TestResult<u32> {
    Ok(client.actor_vitals().ok_or("actor vitals absent")?.mana)
}

async fn cast(
    client: &mut DevClientSession,
    spell: std::num::NonZeroU32,
) -> TestResult<oteryn_dev_client::CastOutcome> {
    Ok(client.cast_spell(spell, SpellTarget::None, false).await?)
}

async fn wait_ready(
    client: &mut DevClientSession,
    spell: std::num::NonZeroU32,
) -> TestResult<oteryn_dev_client::CastOutcome> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let outcome = cast(client, spell).await?;
        if outcome.disposition != SpellCastDisposition::CoolingDown {
            return Ok(outcome);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("CAST cooldown did not expire reply={outcome:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn indexed_cooldown_probes<C>(
    client: &mut C,
    ordinary: NonZeroU32,
    primary_peer: NonZeroU32,
    group_deadline: Instant,
    individual_window: std::ops::Range<Instant>,
    service_until: impl AsyncFnOnce(&mut C, Instant) -> TestResult,
    mut probe: impl AsyncFnMut(&mut C, NonZeroU32) -> TestResult<CastOutcome>,
) -> TestResult<(CastOutcome, CastOutcome)> {
    if individual_window.is_empty() {
        return Err("same-spell cooldown has no window after group expiry".into());
    }
    if Instant::now() >= group_deadline {
        return Err("primary-group cooldown expired before the probe".into());
    }
    let group = probe(client, primary_peer)
        .await
        .and_then(require_cooldown_refusal)?;
    if Instant::now() >= group_deadline {
        return Err("primary-group cooldown probe exceeded its deadline".into());
    }
    service_until(client, individual_window.start).await?;
    if !individual_window.contains(&Instant::now()) {
        return Err("same-spell cooldown probe missed the individual window".into());
    }
    let retry = probe(client, ordinary)
        .await
        .and_then(require_cooldown_refusal)?;
    if Instant::now() >= individual_window.end {
        return Err("same-spell cooldown reply exceeded the individual deadline".into());
    }
    Ok((retry, group))
}

fn require_cooldown_refusal(outcome: CastOutcome) -> TestResult<CastOutcome> {
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != SpellCastDisposition::CoolingDown
        || outcome.actor_vitals_delta.is_some()
    {
        return Err(format!("expected a cooldown refusal without vitals delta: {outcome:?}").into());
    }
    Ok(outcome)
}

const SECONDARY_TRIGGER: &str = "exori gran flam";
const SECONDARY_PEER: &str = "exori gran vis";

/// The attack and shared special group cooldowns of the step 4 pair, as content authors them.
fn secondary_pair_cooldowns(book: &crate::spell::SpellBook) -> TestResult<(Duration, Duration)> {
    let trigger = book
        .indexed(index(book, SECONDARY_TRIGGER)?)
        .ok_or("secondary-group: trigger definition missing")?;
    let peer = book
        .indexed(index(book, SECONDARY_PEER)?)
        .ok_or("secondary-group: peer definition missing")?;
    let ([attack, special], [peer_attack, peer_special]) =
        (trigger.groups.as_slice(), peer.groups.as_slice())
    else {
        return Err("secondary-group: the pair no longer has exactly two groups each".into());
    };
    if trigger.key == peer.key
        || attack.key != peer_attack.key
        || special.key != peer_special.key
        || attack.key == special.key
        || special.cooldown_micros <= attack.cooldown_micros
    {
        return Err("secondary-group: the pair no longer shares a longer second group".into());
    }
    Ok((
        Duration::from_micros(attack.cooldown_micros),
        Duration::from_micros(special.cooldown_micros),
    ))
}

async fn serve_until(client: &mut DevClientSession, until: Instant) -> TestResult {
    client
        .service_liveness(until.saturating_duration_since(Instant::now()))
        .await?;
    client.take_events();
    Ok(())
}

/// Cast one strike of the pair and require an accepted cast that debits its exact mana cost. The
/// debit is read against the last vitals frame before the cast, because natural regeneration
/// raises the same pool while the command is in flight.
async fn paid_strike(
    client: &mut DevClientSession,
    spell: NonZeroU32,
    cost: u32,
) -> TestResult<CastOutcome> {
    client.take_events();
    let start = mana(client)?;
    let outcome = cast(client, spell).await?;
    let events = client.take_events();
    let update = outcome
        .actor_vitals_delta
        .as_ref()
        .filter(|_| {
            outcome.status == CommandStatus::Accepted
                && outcome.disposition == SpellCastDisposition::Cast
        })
        .ok_or_else(|| {
            format!("secondary-group: strike {spell} expected Cast, reply={outcome:?}")
        })?;
    let mut before = start;
    for event in &events {
        if let oteryn_dev_client::SessionEvent::ActorVitals(frame) = event
            && frame.server_sequence < update.server_sequence
        {
            if frame.value.mana < before {
                return Err(
                    format!("secondary-group: mana fell before the strike {frame:?}").into(),
                );
            }
            before = frame.value.mana;
        }
    }
    if before.checked_sub(cost) != Some(update.value.mana) {
        return Err(format!(
            "secondary-group: strike {spell} expected a {cost} mana debit, mana={start}->{before}->{}",
            update.value.mana
        )
        .into());
    }
    Ok(outcome)
}

/// Release the prepared Character for the next row. A combat lock names its remaining time, at
/// most 60 s.
async fn release_after_fight(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    let deadline = Instant::now() + Duration::from_secs(65);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        let wait = match client.session_mut().logout().await?.result {
            Some(LogoutResult::Accepted) => return Ok(()),
            Some(LogoutResult::InFight { retry_after_ms }) => u64::from(retry_after_ms),
            Some(LogoutResult::Busy) => 250,
            None => return Err("LOGOUT refused after the fight".into()),
        };
        let retry = Instant::now() + Duration::from_millis(wait);
        if retry >= deadline {
            return Err("LOGOUT refused for longer than a combat lock".into());
        }
        serve_until(client, retry).await?;
    }
}

/// Step 4. Returns the refusal by the shared second group and the cast after it.
async fn secondary_group(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult<(CastOutcome, CastOutcome)> {
    use oteryn_protocol_oteryn::actor_spell_catalog as wire;
    let book = spell_book()?;
    let trigger = index(&book, SECONDARY_TRIGGER)?;
    let peer = index(&book, SECONDARY_PEER)?;
    let (attack, special) = secondary_pair_cooldowns(&book)?;
    character_prep::declare_seeded(
        "C04.full",
        "level-100-premium-sorcerer",
        "every spell with a second cooldown group needs a level that the row cannot earn",
    );
    let sorcerer =
        character_prep::dedicated_character(clients, "NODE_BOOT_C02_SORCERER_ACCOUNT").await?;
    let (accounts, characters) = sorcerer.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(clients, 1, 100, "sorcerer").await?;
    let mut client = connect_character(clients, 0xc6, 1)
        .await
        .map_err(|error| admission_error("secondary-group-admission", error))?;
    let snapshot = client
        .session_mut()
        .gated_snapshot(wire::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("secondary-group: no served actor spell catalogue")?;
    let catalogue = wire::decode_catalog(&snapshot.payload)
        .map_err(|error| format!("secondary-group: malformed actor spell catalogue {error:?}"))?;
    let cost = |spell: NonZeroU32| {
        catalogue
            .iter()
            .find(|entry| {
                entry.cast_index == spell.get()
                    && entry.available
                    && !entry.mana_percent
                    && entry.mana > 0
            })
            .map(|entry| entry.mana)
            .ok_or_else(|| {
                format!("secondary-group: the premium level-100 Sorcerer is not offered {spell}")
            })
    };
    let (trigger_cost, peer_cost) = (cost(trigger)?, cost(peer)?);

    // Both strikes are aggressive, so they need a tile outside the protection zone.
    let from = tile(client.world_spatial().actor_position)?;
    if world
        .base()
        .tile(from.x, from.y, from.floor)
        .is_some_and(|tile| tile.protection_zone())
    {
        let path = pz_boundary_route(world, from)
            .ok_or_else(|| format!("secondary-group: no reachable PZ boundary from {from:?}"))?;
        walk_town_actions(&mut client, world, &path).await?;
        let from = tile(client.world_spatial().actor_position)?;
        let exit = pz_exit(world, from).ok_or("secondary-group: boundary exit disappeared")?;
        let stepped = client.step_retrying(exit).await?;
        if stepped.disposition != StepDisposition::Moved {
            return Err(format!("secondary-group: zone exit failed {stepped:?}").into());
        }
    }
    // Leaving the zone starts an exhaust of its own.
    let zone_exit = Duration::from_micros(crate::spell::STAIRHOP_MICROS);
    serve_until(&mut client, Instant::now() + zone_exit).await?;

    let sent = Instant::now();
    paid_strike(&mut client, trigger, trigger_cost).await?;
    let received = Instant::now();
    // The server cast between send and receipt: use the latest end of the attack group and the
    // earliest end of the special group. The peer's own cooldown has not started.
    serve_until(&mut client, received + attack).await?;
    if Instant::now() < received + attack {
        return Err("secondary-group: the attack group may still refuse the peer".into());
    }
    let before = mana(&client)?;
    let refused = cast(&mut client, peer)
        .await
        .and_then(require_cooldown_refusal)?;
    if Instant::now() >= sent + special {
        return Err("secondary-group: the refusal came after the special group could end".into());
    }
    let after = mana(&client)?;
    // Regeneration may raise the pool during the refusal; only a debit lowers it.
    if after < before {
        return Err(format!("secondary-group: refused cast spent mana {before}->{after}").into());
    }
    serve_until(&mut client, received + special).await?;
    let cast_again = paid_strike(&mut client, peer, peer_cost).await?;
    release_after_fight(&mut client).await?;
    Ok((refused, cast_again))
}

/// The fixture creature of step 5. Each one casts fear with 12 % every 3 s at any distance in sight, its
/// only other attack is melee, and it never moves: from a distance it cannot hurt the Character.
const FEAR_SOURCE: &str = "oteryn:creature.devoted_radiant_paragon";

/// How many of them step 5 places: the largest group that fits on some ground near the zone exit.
/// In a 20 s wait each one gets six casts, so four of them all stay silent in 1 run of 20
/// (0.88^24) and eight in 1 run of 460 (0.88^48).
const FEAR_SOURCES: [usize; 3] = [8, 6, 4];

/// Every creature of the content that casts fear.
const FEAR_CASTERS: [&str; 7] = [
    "oteryn:creature.fungosaurus",
    "oteryn:creature.shrieking_cry_stal",
    "oteryn:creature.devoted_radiant_inquisitor",
    FEAR_SOURCE,
    "oteryn:creature.devoted_radiant_templar",
    "oteryn:creature.devoted_radiant_zealot",
    "oteryn:creature.doctor_marrow",
];

/// A creature perceives a player up to this many tiles away on either axis.
const CREATURE_SIGHT: u16 = 11;

/// How far from the zone exit the fixture ground may be.
const FEAR_GROUND_RADIUS: u16 = 30;

fn tiles_apart(a: TilePos, b: TilePos) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn protected(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.protection_zone())
}

/// Plain ground outside the protection zone: no floor change, no teleport, nothing in the way.
fn open_ground(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.walkable() && !tile.protection_zone())
        && world.enterable(at)
        && !world.floors().contains(at)
        && world.floors().teleport(at).is_none()
}

fn out_of_sight(at: TilePos, sources: &[TilePos]) -> bool {
    sources
        .iter()
        .all(|source| at.floor != source.floor || tiles_apart(at, *source) > CREATURE_SIGHT)
}

/// The way over open ground from `from` to the nearest tile that no creature on `sources` sees.
fn way_out_of_sight(
    world: &BundleWorld,
    from: TilePos,
    sources: &[TilePos],
    occupied: &std::collections::BTreeSet<TilePos>,
) -> Option<Vec<StepDirection>> {
    route_avoiding(
        world,
        from,
        |at| out_of_sight(at, sources),
        |at| {
            at.floor == from.floor
                && tiles_apart(at, from) <= CREATURE_SIGHT
                && sources.iter().all(|source| tiles_apart(at, *source) > 1)
                && open_ground(world, at)
                && !occupied.contains(&at)
        },
    )
}

/// Whether the server's own sight line between the two tiles crosses open ground only.
fn clear_sight(world: &BundleWorld, a: TilePos, b: TilePos) -> bool {
    let native = |at: TilePos| crate::foundation::MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    };
    crate::durability::native_world_read::source_sight_steps(native(a), native(b)).is_ok_and(
        |steps| {
            steps.into_iter().all(|(step, _)| {
                let (Ok(x), Ok(y)) = (u16::try_from(step.x), u16::try_from(step.y)) else {
                    return false;
                };
                open_ground(
                    world,
                    TilePos {
                        x,
                        y,
                        floor: a.floor,
                    },
                )
            })
        },
    )
}

/// The tiles for the fear sources of a Character on `stand`: separate, on one side, 6 or 7 tiles
/// away inside the client view, in clear sight, with a short way out of their sight. None of them
/// sees `from`, the zone exit. `None` when fewer than `count` tiles are usable.
fn fear_source_tiles(
    world: &BundleWorld,
    from: TilePos,
    stand: TilePos,
    count: usize,
) -> Option<Vec<TilePos>> {
    if !open_ground(world, stand) {
        return None;
    }
    let offsets = |(dx, dy, lengths): (i16, i16, &'static [i16])| {
        lengths.iter().flat_map(move |length| {
            [0, 1, -1, 2, -2, 3, -3]
                .into_iter()
                .map(move |side: i16| (dx * length + dy * side, dy * length + dx * side))
        })
    };
    // The client sees fewer tiles to the north than to the sides.
    let sides: [(i16, i16, &'static [i16]); 4] = [
        (1, 0, &[7, 6]),
        (-1, 0, &[7, 6]),
        (0, 1, &[6]),
        (0, -1, &[6]),
    ];
    sides.into_iter().find_map(|side| {
        let tiles: Vec<TilePos> = offsets(side)
            .filter_map(|(x, y)| {
                Some(TilePos {
                    x: stand.x.checked_add_signed(x)?,
                    y: stand.y.checked_add_signed(y)?,
                    floor: stand.floor,
                })
            })
            .filter(|at| {
                open_ground(world, *at)
                    && out_of_sight(from, &[*at])
                    && clear_sight(world, *at, stand)
            })
            .take(count)
            .collect();
        (tiles.len() == count
            && way_out_of_sight(world, stand, &tiles, &std::collections::BTreeSet::new())
                .is_some_and(|path| path.len() <= 10))
        .then_some(tiles)
    })
}

/// Whether a creature on `source` sees no protection zone, whose edge other rows walk.
fn sees_no_protection_zone(world: &BundleWorld, source: TilePos) -> bool {
    let around =
        |center: u16| center.saturating_sub(CREATURE_SIGHT)..=center.saturating_add(CREATURE_SIGHT);
    around(source.x).all(|x| {
        around(source.y).all(|y| {
            !protected(
                world,
                TilePos {
                    x,
                    y,
                    floor: source.floor,
                },
            )
        })
    })
}

/// The way to the nearest ground for the largest group that fits, and the size of that group.
/// The ground is away from a protection zone if there is any.
fn fear_ground_route(world: &BundleWorld, from: TilePos) -> Option<(Vec<StepDirection>, usize)> {
    FEAR_SOURCES
        .into_iter()
        .find_map(|count| Some((fear_ground_route_for(world, from, count)?, count)))
}

fn fear_ground_route_for(
    world: &BundleWorld,
    from: TilePos,
    count: usize,
) -> Option<Vec<StepDirection>> {
    let near = |at: TilePos| at.floor == from.floor && tiles_apart(at, from) <= FEAR_GROUND_RADIUS;
    route_avoiding(
        world,
        from,
        |at| {
            fear_source_tiles(world, from, at, count).is_some_and(|sources| {
                sources
                    .iter()
                    .all(|source| sees_no_protection_zone(world, *source))
            })
        },
        near,
    )
    .or_else(|| {
        route_avoiding(
            world,
            from,
            |at| fear_source_tiles(world, from, at, count).is_some(),
            near,
        )
    })
}

async fn feared(client: &mut DevClientSession) -> TestResult<bool> {
    Ok(conditions(client)
        .await?
        .conditions
        .iter()
        .any(|condition| condition.icon == 12))
}

/// Walk to open ground and place the declared fear sources there, in view but out of melee reach.
async fn place_fear_sources(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<Vec<(oteryn_dev_client::EntityRef, TilePos)>> {
    let from = tile(client.world_spatial().actor_position)?;
    let (path, count) = fear_ground_route(world, from).ok_or_else(|| {
        format!(
            "no ground within {FEAR_GROUND_RADIUS} tiles of {from:?} has enough usable tiles for the fear fixture, tried {FEAR_SOURCES:?}"
        )
    })?;
    walk(client, world, &path).await?;
    let stand = tile(client.world_spatial().actor_position)?;
    let tiles = fear_source_tiles(world, from, stand, count).ok_or_else(|| {
        format!("fewer than {count} usable tiles for the fear fixture around {stand:?}")
    })?;
    if feared(client).await? {
        return Err("feared before the fear fixture was placed".into());
    }
    character_prep::declare_seeded(
        "C04.full",
        "placed-devoted-radiant-paragons",
        "no creature that casts fear has an authored spawn within a player's walk",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut sources = Vec::new();
    for at in tiles {
        let answer = loop {
            let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
            // Only `--spawn-forge` names an exact tile. The paragon has no Forge difficulty, so
            // it is placed as the ordinary creature it is.
            let placement = format!(
                "{FEAR_SOURCE} {} {} {} ordinary",
                at.x,
                at.y,
                -i16::from(at.floor)
            );
            match request_fixture_control(session, "--spawn-forge", placement).await {
                Ok(answer) => break answer,
                // A busy holder changed nothing, and idle creatures walk about, so one can stand
                // on the tile for a moment. Every other refusal is final.
                Err(error)
                    if (error == "holder_busy" || error.contains("no_free_tile"))
                        && Instant::now() < deadline =>
                {
                    serve_until(client, Instant::now() + Duration::from_millis(500)).await?;
                }
                Err(error) => {
                    return Err(format!(
                        "{FEAR_SOURCE} fixture {} of {count} at {at:?}: {error}",
                        sources.len() + 1
                    )
                    .into());
                }
            }
        };
        let source = parse_spawned_entity(&answer)?;
        evidence(&format!(
            "FIXTURE_PLACEMENT row=C04.full declared fixture creature={FEAR_SOURCE} tile={at:?} player={stand:?} entity={source:?}"
        ));
        let seen = character_prep::await_state(client, "placed C04 fear source", |client, _| {
            let view = client.world_entities()?;
            view.get(&source).map(|entry| entry.position)
        })
        .await?;
        // It can take its first step before the player sees it.
        let seen_at = tile(seen)?;
        if seen_at.floor != at.floor || tiles_apart(seen_at, at) > 1 {
            return Err(format!("{FEAR_SOURCE} stands at {seen:?}; needed={at:?}").into());
        }
        sources.push((source, at));
    }
    Ok(sources)
}

/// The fear must come from a placed creature, so no other creature that casts it may be in view.
fn require_placed_fear_source(
    client: &DevClientSession,
    sources: &[(oteryn_dev_client::EntityRef, TilePos)],
) -> TestResult {
    for creature in FEAR_CASTERS {
        let name = creature_sweep::display_name(creature)?;
        let other = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entry| {
                    creature_sweep::creature_named(entry, name)
                        && sources.iter().all(|(source, _)| entry.entity != *source)
                })
                .map(|entry| entry.position)
        });
        if let Some(position) = other {
            return Err(format!(
                "a fear source not placed here, {creature}, is in view at {position:?}"
            )
            .into());
        }
    }
    Ok(())
}

/// Walk out of the fear sources' sight. Fear refuses every step, so each one waits for its end.
async fn leave_sight(
    client: &mut DevClientSession,
    world: &BundleWorld,
    sources: &[TilePos],
) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let at = tile(client.world_spatial().actor_position)?;
        if out_of_sight(at, sources) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("still in sight of {FEAR_SOURCE} at {at:?} after 30s").into());
        }
        if !feared(client).await? {
            let step = way_out_of_sight(world, at, sources, &visible_blocking_tiles(client))
                .and_then(|path| path.first().copied());
            if let Some(step) = step
                && client.step_retrying(step).await?.disposition == StepDisposition::Moved
            {
                continue;
            }
        }
        serve_until(client, Instant::now() + Duration::from_millis(100)).await?;
    }
}

/// Walk to the nearest protection zone tile, around the fear sources' sight where a way exists.
async fn enter_protection_zone(
    client: &mut DevClientSession,
    world: &BundleWorld,
    sources: &[TilePos],
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let edge = |at| protected(world, at) && pz_exit(world, at).is_some();
    let path = route_avoiding(world, from, edge, |at| out_of_sight(at, sources))
        .or_else(|| route(world, from, edge))
        .ok_or_else(|| format!("no way into a protection zone from {from:?}"))?;
    walk(client, world, &path).await?;
    let at = tile(client.world_spatial().actor_position)?;
    if !protected(world, at) {
        return Err(format!("the walk into the protection zone ended at {at:?}").into());
    }
    Ok(())
}

async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    secondary: TestResult<(CastOutcome, CastOutcome)>,
) -> TestResult<DevClientSession> {
    let book = spell_book()?;
    let ordinary = index(&book, "exevo infir flam hur")?;
    let primary_peer = index(&book, "exori infir vis")?;
    let mut client = connect_world(clients, 0xc4)
        .await
        .map_err(|error| admission_error("initial-admission", error))?;

    let ordinary_definition = book.indexed(ordinary).ok_or("Scorch definition missing")?;
    // Leaving the zone starts the same 2 s exhaust as a floor change, so only a spell cooldown
    // longer than that can still show that the refused cast started one.
    let zone_exit = Duration::from_micros(crate::spell::STAIRHOP_MICROS);
    let evidence_window = Duration::from_micros(ordinary_definition.cooldown_micros);
    if evidence_window <= zone_exit {
        return Err("protection-zone-control: no Scorch cooldown outlasts the zone exit".into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let pz_path = pz_boundary_route(world, from).ok_or_else(|| {
        format!("protection-zone-refusal: no reachable PZ boundary from {from:?} with an adjacent non-PZ tile")
    })?;
    walk_town_actions(&mut client, world, &pz_path).await?;
    let exit = pz_exit(world, tile(client.world_spatial().actor_position)?)
        .ok_or("protection-zone-control: boundary exit disappeared")?;
    let before = mana(&client)?;
    client.take_events();
    let started = tokio::time::Instant::now();
    let pz = cast(&mut client, ordinary).await?;
    if !refused_without_cost(
        pz.status, pz.disposition, pz.actor_vitals_delta.is_some(), before, mana(&client)?,
    ) {
        return Err(format!("PZ CAST expected rejected/rejected/no-delta reply={pz:?}").into());
    }
    assert_no_pz_cooldown(&mut client)?;
    let from = tile(client.world_spatial().actor_position)?;
    let stepped = client.step_retrying(exit).await?;
    if stepped.disposition != StepDisposition::Moved
        || stepped.world_spatial_delta.is_none()
        || Some(tile(client.world_spatial().actor_position)?) != destination(world, from, exit)
    {
        return Err(format!("protection-zone-control: immediate exit failed {stepped:?}").into());
    }
    assert_no_pz_cooldown(&mut client)?;
    client.service_liveness(zone_exit).await?;
    let before = mana(&client)?;
    let outside_sent = Instant::now();
    let outside = cast(&mut client, ordinary).await?;
    let outside_received = Instant::now();
    if !pz_control_in_window(started.elapsed(), evidence_window) {
        return Err(format!("protection-zone-control: first outside cast exceeded refusal evidence window {evidence_window:?}").into());
    }
    if outside.status != CommandStatus::Accepted
        || outside.disposition != SpellCastDisposition::Cast
        || outside.actor_vitals_delta.is_none()
        || before.checked_sub(8) != Some(mana(&client)?)
    {
        return Err(format!(
            "protection-zone-control: starter Scorch outside PZ expected Cast and 8 mana debit, reply={outside:?} mana={before}->{}",
            mana(&client)?
        )
        .into());
    }
    row.pass(1, &pz);
    row.pass(2, &outside);

    let group = ordinary_definition
        .groups
        .first()
        .filter(|group| group.cooldown_micros > 0)
        .ok_or("Scorch has no positive primary-group cooldown")?;
    let longest_group = Duration::from_micros(
        ordinary_definition
            .groups
            .iter()
            .map(|group| group.cooldown_micros)
            .max()
            .unwrap_or(0),
    );
    let individual = Duration::from_micros(ordinary_definition.cooldown_micros);
    // The owner processed the seed between send and receipt. Use the latest
    // possible group expiry and the earliest possible individual expiry.
    let (retry, group) = indexed_cooldown_probes(
        &mut client,
        ordinary,
        primary_peer,
        outside_sent + Duration::from_micros(group.cooldown_micros),
        (outside_received + longest_group)..(outside_sent + individual),
        async |client, until| {
            client
                .service_liveness(until.saturating_duration_since(Instant::now()))
                .await?;
            client.take_events();
            Ok(())
        },
        async |client, spell| {
            let before = mana(client)?;
            let outcome = cast(client, spell).await?;
            let after = mana(client)?;
            if before != after {
                return Err(format!("cooldown changed mana {before}->{after}: {outcome:?}").into());
            }
            Ok(outcome)
        },
    )
    .await?;
    row.pass(3, &retry);

    row.pass(4, (&group, secondary?));

    // The only earlier successful cast here was the ordinary spell. Wait out
    // its spell and every group timer before the feared cast, so only fear can refuse it.
    let required = longest_group.max(individual);
    while !cooldowns_elapsed(outside_received.elapsed(), required) {
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }

    let sources = place_fear_sources(&mut client, world).await?;
    let source_tiles: Vec<TilePos> = sources.iter().map(|(_, at)| *at).collect();
    let (target, _) = sources.first().ok_or("no fear source was placed")?;
    let attack = client.session_mut().attack_target(Some(target)).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let status = conditions(&mut client).await?;
        if status
            .conditions
            .iter()
            .any(|condition| condition.icon == 12)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("fear_source={FEAR_SOURCE} sources={source_tiles:?} ATTACK reply={attack:?}; CONDITION_STATUS timeout without feared icon=12 last={status:?}").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    require_placed_fear_source(&client, &sources)?;
    client.session_mut().attack_target(None).await?;
    let fear_mana = mana(&client)?;
    let feared = cast(&mut client, ordinary).await?;
    if !refused_without_cost(
        feared.status, feared.disposition, feared.actor_vitals_delta.is_some(), fear_mana, mana(&client)?,
    ) {
        return Err(format!("feared CAST expected rejected/no debit reply={feared:?}").into());
    }
    row.pass(5, &feared);
    leave_sight(&mut client, world, &source_tiles).await?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while conditions(&mut client)
        .await?
        .conditions
        .iter()
        .any(|condition| condition.icon == 12)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("feared condition did not expire within 15s".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    let recovered = wait_ready(&mut client, ordinary).await?;
    if recovered.disposition != SpellCastDisposition::Cast || recovered.actor_vitals_delta.is_none()
    {
        return Err(format!("post-fear CAST reply={recovered:?}").into());
    }
    row.pass(6, &recovered);

    // Step 6 cast an aggressive spell. The fight it started holds a LOGOUT outside the zone only.
    enter_protection_zone(&mut client, world, &source_tiles).await?;
    let durable_mana = mana(&client)?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("LOGOUT refused after cast lifecycle".into());
    }
    let mut fresh = connect_world(clients, 0xc5)
        .await
        .map_err(|error| admission_error("fresh-admission", error))?;
    if mana(&fresh)? != durable_mana
        || conditions(&mut fresh)
            .await?
            .conditions
            .iter()
            .any(|condition| condition.icon == 12)
    {
        return Err(format!(
            "fresh admission durable state mismatch expected_mana={durable_mana} observed_mana={}",
            mana(&fresh)?
        )
        .into());
    }
    // The Character logged out inside the zone, which refuses the aggressive cast.
    let here = tile(fresh.world_spatial().actor_position)?;
    if protected(world, here) {
        let exit = pz_exit(world, here)
            .ok_or_else(|| format!("fresh admission: no way out of the zone at {here:?}"))?;
        let stepped = fresh.step_retrying(exit).await?;
        if stepped.disposition != StepDisposition::Moved {
            return Err(format!("fresh admission: zone exit failed {stepped:?}").into());
        }
        fresh.service_liveness(zone_exit).await?;
    }
    let post = wait_ready(&mut fresh, ordinary).await?;
    if post.disposition != SpellCastDisposition::Cast || post.actor_vitals_delta.is_none() {
        return Err(format!("fresh admission CAST reply={post:?}").into());
    }
    row.pass(7, (&post, durable_mana));
    Ok(fresh)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result: TestResult = verdict::observe(async {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let world = load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        // A failure of this leg is reported at step 4, after the steps that do not need it.
        let secondary = match verdict::indexed_timeout(
            Duration::from_secs(180),
            secondary_group(clients, world),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err("secondary-group: deadline after real player commands".into()),
        };
        let mut fresh = verdict::indexed_timeout(
            Duration::from_secs(120),
            journey(&mut row, clients, world, secondary),
        )
        .await
        .map_err(|_| "C04 journey deadline after real player commands")??;
        // The last cast started a fight. Without a LOGOUT the next row would wait for the grace to
        // expire.
        release_after_fight(&mut fresh).await
    })
    .await;
    row.finish(result);
}

fn cooldowns_elapsed(elapsed: Duration, required: Duration) -> bool { elapsed >= required }

fn assert_no_pz_cooldown(client: &mut DevClientSession) -> TestResult {
    if client.take_events().into_iter().any(|event| matches!(event,
        oteryn_dev_client::SessionEvent::ActorCooldowns(delta)
            if delta.value.entries.iter().any(|entry| entry.expires_at_ms > delta.value.server_now_ms)
    )) {
        return Err("protection-zone-refusal: refused cast published an active cooldown".into());
    }
    Ok(())
}

fn pz_boundary_route(world: &BundleWorld, from: TilePos) -> Option<Vec<TownAction>> {
    town_action_route(
        world,
        from,
        |at| {
            world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| tile.protection_zone())
                && pz_exit(world, at).is_some()
        },
        true,
    )
}

fn pz_exit(world: &BundleWorld, from: TilePos) -> Option<StepDirection> {
    [StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West]
        .into_iter().find(|&direction| destination(world, from, direction).is_some_and(|at| {
            at.floor == from.floor
                && world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| !tile.protection_zone())
        }))
}

fn pz_control_in_window(elapsed: Duration, shortest: Duration) -> bool { elapsed < shortest }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c04_finds_a_pz_boundary_after_the_previous_journey_walk() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let (world, _, _) = compiled_town_bundle().map_err(|error| error.to_string())?;
                let from = TilePos { x: 32444, y: 32180, floor: -7 };
                pz_boundary_route(&world, from).ok_or("no reachable PZ boundary from the previous journey")?;
                // The same search again, to learn where it ends: step 5 starts one step outside.
                let edge = std::cell::Cell::new(None);
                town_action_route(
                    &world,
                    from,
                    |at| {
                        let found = protected(&world, at) && pz_exit(&world, at).is_some();
                        if found {
                            edge.set(Some(at));
                        }
                        found
                    },
                    true,
                );
                let edge = edge.get().ok_or("no PZ boundary tile")?;
                let outside = pz_exit(&world, edge)
                    .and_then(|exit| destination(&world, edge, exit))
                    .ok_or("no tile outside the PZ boundary")?;
                let (path, count) = fear_ground_route(&world, outside)
                    .ok_or_else(|| format!("no ground for the fear fixture near {outside:?}"))?;
                println!(
                    "C04 fear ground: from={outside:?} steps={} sources={count}",
                    path.len()
                );
                Ok(())
            })?
            .join()
            .map_err(|_| "C04 route check panicked")??;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn indexed_cooldown_probes_isolate_the_individual_timer() -> TestResult {
        let book = spell_book()?;
        let ordinary = index(&book, "exevo infir flam hur")?;
        let primary_peer = index(&book, "exori infir vis")?;
        let scorch = book.indexed(ordinary).ok_or("Scorch missing")?;
        let group = scorch.groups.first().ok_or("Scorch group missing")?;
        let group_duration = Duration::from_micros(group.cooldown_micros);
        let individual_duration = Duration::from_micros(scorch.cooldown_micros);
        for has_individual_timer in [false, true] {
            let seed = Instant::now();
            let group_deadline = seed + group_duration;
            let individual_deadline = seed + individual_duration;
            let mut commands = Vec::new();
            let result = indexed_cooldown_probes(
                &mut commands,
                ordinary,
                primary_peer,
                group_deadline,
                group_deadline..individual_deadline,
                async |_, until| {
                    tokio::time::sleep_until(until).await;
                    Ok(())
                },
                async |commands, spell| {
                    let sent = Instant::now();
                    commands.push(spell);
                    let disposition = if sent < group_deadline
                        || (has_individual_timer && spell == ordinary && sent < individual_deadline)
                    {
                        SpellCastDisposition::CoolingDown
                    } else {
                        SpellCastDisposition::Cast
                    };
                    Ok(CastOutcome {
                        refusal_detail: None,
                        command_id: commands.len() as u64,
                        status: CommandStatus::Accepted,
                        disposition,
                        result_server_sequence: commands.len() as u64,
                        actor_vitals_delta: None,
                    })
                },
            )
            .await;
            assert_eq!(
                result.is_ok(),
                has_individual_timer,
                "a group-only timer must never pass the individual cooldown check"
            );
            assert_eq!(commands, [primary_peer, ordinary]);
        }
        Ok(())
    }

    #[test]
    fn secondary_pair_leaves_a_window_only_the_shared_group_can_refuse() -> TestResult {
        let (attack, special) = secondary_pair_cooldowns(&spell_book()?)?;
        assert_eq!(attack, Duration::from_secs(2));
        assert_eq!(special, Duration::from_secs(8));
        Ok(())
    }

    #[test]
    fn second_review_c04_rejects_false_evidence() {
        assert!(pz_control_in_window(Duration::from_millis(199), Duration::from_millis(200)));
        assert!(!pz_control_in_window(Duration::from_millis(200), Duration::from_millis(200)));
    }

    #[test]
    fn independent_review_c04_rejects_unproven_evidence() {
        assert!(!cooldowns_elapsed(Duration::from_millis(1), Duration::from_secs(2)));
        assert!(cooldowns_elapsed(Duration::from_secs(2), Duration::from_secs(2)));
    }

    #[test]
    fn refusal_requires_rejected_status_and_no_debit() {
        let denied = SpellCastDisposition::Rejected;
        assert!(refused_without_cost(CommandStatus::Rejected, denied, false, 55, 55));
        assert!(!refused_without_cost(CommandStatus::Accepted, denied, false, 55, 55));
        assert!(!refused_without_cost(CommandStatus::Rejected, denied, true, 55, 55));
        assert!(!refused_without_cost(CommandStatus::Rejected, denied, false, 55, 54));
    }

    #[test]
    fn evidence_tokens_are_report_safe() {
        assert_eq!(
            evidence_token("step 5: timeout (icon=12)"),
            "step-5:-timeout--icon-12-"
        );
    }
}
