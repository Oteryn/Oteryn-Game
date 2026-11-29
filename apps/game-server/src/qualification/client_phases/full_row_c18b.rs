//! C18b full-row journey, derived from the matrix/audit and the native-combat owner.
//!
//! Player scenario:
//! 1. Admit the ordinary node-boot character, walk from town to a non-protection-zone tile, and
//!    obtain the five crosshair spell indices from the catalogue served by this world.
//! 2. Send a native POSITION cast for Death Echo, Divine Grenade, Divine Barrage, Ethereal
//!    Barrage, and Thousand Fist Blows.  For every command assert an accepted command frame; a
//!    successful cast must also debit the exact mana/soul cost and advance server sequence.
//! 3. Send one more real POSITION cast beyond that spell's range.  Assert TargetIllegal and no
//!    actor-vitals delta (the refusal path must not charge the player).
//! 4. Logout, obtain a fresh admission, and assert a new game session retains position and the
//!    last server-acknowledged vitals.  Spell aiming itself creates no additional durable state.

use super::*;
use oteryn_dev_client::{CastOutcome, DevClientSession};
use oteryn_protocol_oteryn::actor_spell::{
    ActorVitals, SpellCastDisposition, SpellTarget, SpellTargetPosition,
};

const SPELLS: [&str; 5] = [
    "exevo mort ora",
    "exevo tempo mas san",
    "exori dir san",
    "exori dir moe",
    "exori mas amp pug",
];

// TibiaWiki on Fandom: Death Echo, Divine Grenade, Divine Barrage,
// Ethereal Barrage and Thousand Fist Blows (base spell stage).
fn global_mana(words: &str) -> TestResult<u32> {
    Ok(match words {
        "exevo mort ora" => 150,
        "exevo tempo mas san" => 160,
        "exori dir san" => 175,
        "exori dir moe" => 135,
        "exori mas amp pug" => 145,
        _ => return Err(format!("no Global mana reference for {words}").into()),
    })
}

pub(super) async fn walk_cast_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let to = destination(world, from, direction).ok_or("invalid planned C18b step")?;
        let outcome = client.step(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != to
        {
            return Err(format!("C18b step {direction:?} {from:?} -> {to:?}: {outcome:?}").into());
        }
        verdict::Harness::global().progress("C18b route step");
        if outcome.step_wait_ms != 0 {
            tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
        }
    }
    Ok(())
}

struct Attempt {
    started: std::time::Instant,
    step: &'static str,
    observed: String,
}

impl Attempt {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            step: "admission",
            observed: "not-reached".into(),
        }
    }

    fn at(&mut self, step: &'static str) {
        self.step = step;
        self.observed = "pending".into();
    }

    fn observed(&mut self, value: impl std::fmt::Debug) {
        self.observed = format!("{value:?}")
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || "_-.,:=[]".contains(character) {
                    character
                } else {
                    '-'
                }
            })
            .collect();
    }

    fn finish(self, result: TestResult) {
        let (status, evidence_value) = match result {
            Ok(()) => ("PASS", "position-casts-refusal-fresh-admission".into()),
            Err(error) => {
                let error = error.to_string().replace(['\n', '\r'], " ");
                evidence(&format!(
                    "C18B_GAP step={} observed={} need={error}",
                    self.step, self.observed
                ));
                let error: String = error
                    .chars()
                    .map(|character| {
                        if character.is_ascii_alphanumeric() || "_-.,:=[]/".contains(character) {
                            character
                        } else {
                            '-'
                        }
                    })
                    .collect();
                (
                    "FAIL",
                    format!("step={};observed={};need={error}", self.step, self.observed),
                )
            }
        };
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C18b.full status={status} seconds={:.3} evidence={evidence_value}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut attempt = Attempt::new();
    let result = verdict::indexed_timeout(Duration::from_secs(180), journey(&mut attempt, clients))
        .await
        .map_err(|_| "journey-timeout-needs-server-reply".into())
        .and_then(|result| result);
    attempt.finish(result);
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

fn spell_index(book: &crate::spell::SpellBook, words: &str) -> TestResult<std::num::NonZeroU32> {
    let key = &book
        .spoken(words)
        .ok_or_else(|| format!("served-catalogue-missing-{words}"))?
        .spell
        .key;
    (1..=book.source_len())
        .filter_map(|index| {
            u32::try_from(index)
                .ok()
                .and_then(std::num::NonZeroU32::new)
        })
        .find(|index| book.indexed(*index).is_some_and(|spell| &spell.key == key))
        .ok_or_else(|| format!("served-catalogue-has-no-index-for-{words}").into())
}

async fn ready(client: &mut DevClientSession, micros: u64) -> TestResult {
    let deadline =
        tokio::time::Instant::now() + Duration::from_micros(micros.saturating_add(200_000));
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(25)).await?;
        reject_collateral(&client.take_events(), None)?;
    }
    Ok(())
}

fn cast_payment(outcome: &CastOutcome, before: ActorVitals, mana: u32, soul: u32) -> bool {
    let (Some(mana), Some(soul)) = (before.mana.checked_sub(mana), before.soul.checked_sub(soul))
    else {
        return false;
    };
    outcome.actor_vitals_delta.as_ref().is_some_and(|delta| {
        delta.server_sequence > outcome.result_server_sequence
            && delta.value
                == (ActorVitals {
                    mana,
                    soul,
                    ..before
                })
    })
}

fn crosshair_plan(
    book: &crate::spell::SpellBook,
    vocation: crate::spell::Vocation,
) -> TestResult<Vec<&'static str>> {
    let mut plan = Vec::new();
    for words in SPELLS {
        let spell = book
            .spoken(words)
            .ok_or_else(|| format!("served-catalogue-missing-{words}"))?
            .spell;
        if spell.vocations.contains(&vocation) {
            plan.push(words);
        }
    }
    Ok(plan)
}

fn require_crosshair_casts(successful: usize, refusals: &[String]) -> TestResult {
    if successful != SPELLS.len() || !refusals.is_empty() {
        return Err(format!(
            "POSITION cast coverage {successful}/{}; missing={}; source:crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:282",
            SPELLS.len(),
            refusals.join(", ")
        ).into());
    }
    Ok(())
}

fn outside_protection_zone(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| !tile.protection_zone())
}

fn crosshair_tile(world: &BundleWorld, from: TilePos) -> Option<TilePos> {
    [
        StepDirection::East,
        StepDirection::North,
        StepDirection::West,
        StepDirection::South,
    ]
    .into_iter()
    .filter_map(|direction| destination(world, from, direction))
    .find(|at| at.floor == from.floor && outside_protection_zone(world, *at))
}

async fn journey(attempt: &mut Attempt, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let book = spell_book()?;
    let configured = required("NODE_BOOT_C18B_FULL_ACCOUNTS")?;
    let accounts: Vec<_> = configured.split(',').map(str::to_owned).collect();
    let profiles = [
        (crate::spell::Vocation::Sorcerer, 120, "sorcerer-120"),
        (crate::spell::Vocation::Paladin, 100, "paladin"),
        (crate::spell::Vocation::Monk, 120, "monk-120"),
    ];
    if accounts.len() != profiles.len()
        || accounts
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != profiles.len()
    {
        return Err("C18b.full needs three distinct caster accounts".into());
    }
    let mut total = 0;
    for (account, (vocation, level, profile)) in accounts.into_iter().zip(profiles) {
        let characters = [full_row_g01::fixture_character(clients, &account).await?];
        let accounts = [account];
        let scope = SeamClients {
            accounts: &accounts,
            characters: &characters,
            ..*clients
        };
        let client = connect_character(&scope, 0xc8, 0).await?;
        evidence(&format!(
            "FIXTURE scenario=C18b.full account={} profile={profile} level={level}",
            accounts[0]
        ));
        let mut client = provisioning::provision_profile(client, &scope, 0, level, profile).await?;
        if full_e2ef5::current_vocation(&mut client).await? != vocation {
            return Err(format!("C18b expected admitted vocation {vocation:?}").into());
        }
        total += caster_journey(attempt, &scope, world, &book, client, vocation).await?;
    }
    require_crosshair_casts(total, &[])
}

async fn caster_journey(
    attempt: &mut Attempt,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    book: &crate::spell::SpellBook,
    mut client: DevClientSession,
    vocation: crate::spell::Vocation,
) -> TestResult<usize> {
    let eligible = crosshair_plan(book, vocation)?;
    for &words in &eligible {
        let spell = book.spoken(words).ok_or("crosshair spell absent")?.spell;
        full_e2ef5::prepare_spell_access(&mut client, spell).await?;
    }
    attempt.at("walk-out-of-pz");
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        outside_protection_zone(world, at) && crosshair_tile(world, at).is_some()
    })
    .ok_or("needs-reachable-non-pz-tile-with-adjacent-position-target")?;
    walk_cast_route(&mut client, world, &path).await?;
    let here = client.world_spatial().actor_position;
    attempt.observed(here);
    let target_tile = crosshair_tile(world, tile(here)?)
        .ok_or("adjacent-position-target-absent-at-acknowledged-caster-position")?;
    let target = SpellTarget::Position(SpellTargetPosition {
        x: i32::from(target_tile.x),
        y: i32::from(target_tile.y),
        floor: here.floor,
    });
    client.take_events();
    let mut successful = None;
    let mut successful_count = 0;
    for words in eligible {
        attempt.at("crosshair-position-casts");
        let spell = book
            .spoken(words)
            .ok_or_else(|| format!("served-catalogue-missing-{words}"))?
            .spell;
        ready(
            &mut client,
            spell
                .groups
                .iter()
                .map(|group| group.cooldown_micros)
                .max()
                .unwrap_or(0)
                .max(spell.cooldown_micros),
        )
        .await?;
        let before = client
            .actor_vitals()
            .copied()
            .ok_or("actor-vitals-absent")?;
        let outcome = client
            .cast_spell(spell_index(book, words)?, target, false)
            .await?;
        attempt.observed((words, &outcome));
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != SpellCastDisposition::Cast
        {
            return Err(format!("C18b {words} first position cast refused: {outcome:?}").into());
        }
        if !cast_payment(&outcome, before, global_mana(words)?, 0) {
            return Err(format!("needs-exact-vitals-delta-for-{words}").into());
        }
        reject_collateral(
            &client.take_events(),
            outcome
                .actor_vitals_delta
                .as_ref()
                .map(|delta| delta.server_sequence),
        )?;
        successful.get_or_insert((spell, spell_index(book, words)?));
        successful_count += 1;
        evidence(&format!(
            "C18B_CHECK C18b POSITION PASS words={words:?} vocation={vocation:?} command={} server_sequence={}",
            outcome.command_id, outcome.result_server_sequence
        ));
    }
    let (spell, index) = successful.ok_or("C18b vocation had no eligible position spell")?;
    attempt.at("out-of-range-refusal");
    ready(
        &mut client,
        spell
            .groups
            .iter()
            .map(|group| group.cooldown_micros)
            .max()
            .unwrap_or(0)
            .max(spell.cooldown_micros),
    )
    .await?;
    let before_refusal = client.actor_vitals().copied();
    let refused = client
        .cast_spell(
            index,
            SpellTarget::Position(SpellTargetPosition {
                x: here.x.saturating_add(100),
                y: here.y,
                floor: here.floor,
            }),
            false,
        )
        .await?;
    attempt.observed(&refused);
    if refused.status != CommandStatus::Accepted
        || refused.disposition != SpellCastDisposition::TargetIllegal
        || refused.actor_vitals_delta.is_some()
        || client.actor_vitals().copied() != before_refusal
    {
        return Err("needs-target-illegal-without-vitals-delta".into());
    }

    reject_collateral(&client.take_events(), None)?;
    attempt.at("fresh-admission");
    let retained_position = client.world_spatial().actor_position;
    let retained_vitals = client
        .actor_vitals()
        .copied()
        .ok_or("actor-vitals-absent")?;
    let old_session = client.join_snapshot().game_session_id;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while client
        .session_mut()
        .combat_state()
        .ok_or("C18b combat state absent")?
        .in_fight
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("C18b combat lock did not clear".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        reject_collateral(&client.take_events(), None)?;
    }
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("C18b asserted logout refused: {logout:?}").into());
    }
    reject_collateral(&client.take_events(), None)?;
    assert_release(clients, old_session.as_bytes()).await?;
    client.session_mut().drain_through_logout(logout).await?;
    drop(client);
    let client = connect_character(clients, 0xc9, 0).await?;
    attempt.observed(client.join_snapshot().game_session_id);
    if client.join_snapshot().game_session_id == old_session
        || client.world_spatial().actor_position != retained_position
        || client.actor_vitals().copied() != Some(retained_vitals)
    {
        return Err("needs-new-session-with-retained-position-and-vitals".into());
    }
    assert_committed_vitals(clients, retained_position, retained_vitals).await?;
    Ok(successful_count)
}

pub(super) async fn assert_release(clients: &SeamClients<'_>, session: &[u8]) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
           AND current_transport_ref IS NULL)",
    )
    .bind(session)
    .fetch_one(&mut database)
    .await?;
    if !released {
        return Err("C18b logout reply was received without a committed release".into());
    }
    Ok(())
}

fn reject_collateral(
    events: &[oteryn_dev_client::SessionEvent],
    vitals_sequence: Option<u64>,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in events {
        match event {
            SessionEvent::ActorVitals(delta) if Some(delta.server_sequence) != vitals_sequence => {
                return Err(format!("C18b unexpected vitals delta: {delta:?}").into());
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::InventoryCapacity(_) => {
                return Err(format!("C18b unexpected item or capacity change: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) async fn assert_committed_vitals(
    clients: &SeamClients<'_>,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    vitals: ActorVitals,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored: (i32, i32, i16, Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor, health, mana FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let expected = (
        position.x,
        position.y,
        position.floor,
        Some(i32::try_from(vitals.health)?),
        Some(i32::try_from(vitals.mana)?),
    );
    if stored != expected {
        return Err(
            format!("C18b durable position and vitals {stored:?}, expected {expected:?}").into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crosshair_plan_only_attempts_spells_for_the_admitted_vocation() -> TestResult {
        use crate::spell::Vocation;
        let book = spell_book()?;
        assert_eq!(
            crosshair_plan(&book, Vocation::Sorcerer)?,
            ["exevo mort ora"]
        );
        assert_eq!(
            crosshair_plan(&book, Vocation::Paladin)?,
            ["exevo tempo mas san", "exori dir san", "exori dir moe"]
        );
        assert_eq!(
            crosshair_plan(&book, Vocation::Monk)?,
            ["exori mas amp pug"]
        );
        assert!(crosshair_plan(&book, Vocation::Knight)?.is_empty());
        Ok(())
    }

    #[test]
    fn partial_crosshair_casts_leave_a_named_gap() {
        let refused = "exori mas amp pug:LevelTooLow".to_owned();
        let result = require_crosshair_casts(SPELLS.len() - 1, std::slice::from_ref(&refused));
        assert!(result.is_err_and(|error| error.to_string().contains(&refused)));
        assert!(require_crosshair_casts(SPELLS.len() - 1, &[]).is_err());
        assert!(require_crosshair_casts(SPELLS.len(), &[]).is_ok());
    }

    #[test]
    fn required_crosshair_spells_are_indexed() -> TestResult {
        let book = spell_book()?;
        for words in SPELLS {
            let spell = book.spoken(words).ok_or("crosshair spell absent")?.spell;
            spell_index(&book, words)?;
            assert!(spell.range_tiles.is_some());
        }
        Ok(())
    }
}
