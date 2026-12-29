//! Starter-backpack, temple-respawn and first-vocation journeys on the ordinary Character.
//! Level, vocation, opening gold and placement can be declared fixtures (`declare_seeded`,
//! `FIXTURE_PLACEMENT`); all assertions consume native admission, command or delta frames.
use super::client_row_c20b::custody;
use super::starter_inventory::{check_starter, newhaven_loadout};
use super::*;
use oteryn_dev_client::client_runtime::inventory;
#[cfg(test)]
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::{CharacterInventory, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::cyclopedia_character::GeneralStats;
use oteryn_protocol_oteryn::{item_view as items, logout::LogoutResult};
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const STARTER: &[&str] = &[
    "first-entry-backpack",
    "invalid-equip-refused",
    "relog-custody-no-second-grant",
    "second-relog-no-second-grant",
];
const TEMPLE: &[&str] = &[
    "away-from-temple",
    "incoming-damage",
    "in-fight-logout-refused",
    "lethal-damage-receipt",
    "exact-temple-full-health",
    "relog-saved-temple-full-health",
];
const VOCATION: &[&str] = &[
    "oressa-reachable",
    "unquoted-confirmation-refused",
    "underlevel-choice-refused",
    "earned-level-eight",
    "declined-choice-unchanged",
    "tutorial-choice-refused",
    "level-eight-choice-refused",
    "relog-vocation-xp-level",
];

struct Row(verdict::Row);

impl Row {
    fn new(id: &'static str, required: &'static [&'static str]) -> Self {
        Self(verdict::Row::new("E2EF6", id, required))
    }

    // Rows on the shared slot wait for its release; a prepared row waits in its preparation.
    fn needs(self, needs: &[verdict::Need]) -> Self {
        Self(self.0.needs(needs))
    }

    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        self.0.pass(action, format_args!("observed={observed:?}"));
    }

    fn complete(&self) -> bool {
        self.0.complete()
    }

    fn finish(self, result: TestResult) {
        self.0.finish(&result);
    }
}

pub(super) async fn run_starter(clients: &SeamClients<'_>) {
    let mut starter = Row::new("C19a", STARTER).needs(&[fixture_need(clients, 1).await]);
    let watch = starter.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(100),
            "starter journey deadline; remaining actions unproven",
            starter_backpack(&mut starter, clients),
        )
        .await;
    starter.finish(result);
}

pub(super) async fn run(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> (bool, bool) {
    // Own a connection per row: an error/timeout cannot prevent the next row's verdict.
    let mut temple = Row::new("C20d", TEMPLE).needs(&[fixture_need(clients, 1).await]);
    let watch = temple.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(330),
            "temple journey deadline; remaining actions unproven",
            temple_respawn(&mut temple, clients, world, spawns),
        )
        .await;
    temple.finish(result);

    let mut vocation = Row::new("S16a", VOCATION);
    let watch = vocation.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(420),
            "Oressa journey deadline; remaining actions unproven",
            first_vocation(&mut vocation, clients, world, spawns, npcs),
        )
        .await;
    vocation.finish(result);

    run_experience_loss(clients, world, spawns, npcs).await;
    let loss_verified = run_dedicated_item_loss(clients, world, spawns, npcs)
        .await
        .unwrap_or(false);
    run_blessing_services(clients, world, spawns, npcs).await;
    let death_verified = run_blessing_death(clients, world, spawns, npcs).await;

    run_resting_bonuses(clients, world, spawns).await;
    (loss_verified, death_verified)
}

/// The mana and soul deficits need spells of the character's own vocation: a knight, like the
/// shared character, has neither exura nor a spell that costs soul without a reagent.
async fn run_resting_bonuses(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) {
    character_prep::declare_seeded(
        "P10",
        "level-100-paladin,premium-account",
        "the deficits come from casting exura and exevo con, which a knight cannot learn",
    );
    let mut resting = Row::new("P10", RESTING_BONUSES);
    let prepared: TestResult<_> = async {
        // An unused Premium account, so its daily wall is unclaimed on this fresh stack.
        let (accounts, characters) =
            character_prep::dedicated_character(clients, "NODE_BOOT_P06_ACCOUNT")
                .await?
                .replace_slot(clients, 1)?;
        let scoped = SeamClients {
            accounts: &accounts,
            characters: &characters,
            ..*clients
        };
        character_prep::prepare_build(&scoped, 1, 100, "paladin").await?;
        Ok((accounts, characters))
    }
    .await;
    let (accounts, characters) = match prepared {
        Ok(slot) => slot,
        Err(error) => {
            resting.finish(Err(verdict::not_started("fixture-prepared", &*error)));
            return;
        }
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let watch = resting.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(1800),
            "P10 resting journey deadline; remaining actions unproven",
            resting_bonuses(&mut resting, clients, world, spawns),
        )
        .await;
    resting.finish(result);
}

/// Level 25 needs no hunting for the level 20 promotion and stays above it after two deaths.
const DEATH_LEVEL: u32 = 25;

async fn run_experience_loss(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    character_prep::declare_seeded(
        "C20a",
        "level-25-sorcerer,bank-gold,placement",
        "three deaths, a blessing and a promotion need a level and fees that rats cannot earn in the row",
    );
    let mut loss = Row::new("C20a", EXPERIENCE_LOSS);
    let (accounts, characters) = match dedicated_slot(
        clients,
        "C20a",
        "NODE_BOOT_C20A_ACCOUNT",
        (DEATH_LEVEL, "death-sorcerer"),
        60_000,
    )
    .await
    {
        Ok(slot) => slot,
        Err(error) => {
            loss.finish(Err(verdict::not_started("fixture-prepared", &*error)));
            return;
        }
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let watch = loss.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(1100),
            "experience-loss journey deadline; remaining actions unproven",
            experience_loss(&mut loss, clients, world, spawns, npcs),
        )
        .await;
    loss.finish(result);
}

/// Slot 1 replaced by one row's own character, with its level, vocation and bank gold.
async fn dedicated_slot(
    clients: &SeamClients<'_>,
    row: &str,
    account_env: &str,
    (level, profile): (u32, &'static str),
    gold: i64,
) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
    let (accounts, characters) = character_prep::dedicated_character(clients, account_env)
        .await?
        .replace_slot(clients, 1)?;
    let scoped = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(&scoped, 1, level, profile).await?;
    full_row_e06::deposit_bank_gold(&scoped, 1, row, gold).await?;
    Ok((accounts, characters))
}

pub(super) async fn run_dedicated_item_loss(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<bool> {
    // The unprotected death leaves slot 1 without a backpack, so the shared slot is not used.
    // The bank holds exactly the amulet's price: the coin carried later comes from a real kill.
    character_prep::declare_seeded(
        "C20b",
        "level-12-sorcerer,amulet-price-in-bank,placement",
        "the amulet costs 50000 gold, which rats cannot earn in the row",
    );
    let prepared = dedicated_slot(
        clients,
        "C20b",
        "NODE_BOOT_C20B_ACCOUNT",
        (12, "levitate"),
        i64::from(super::client_row_c20b::AMULET_PRICE),
    )
    .await;
    let (accounts, characters) = match prepared {
        Ok(pair) => pair,
        Err(error) => {
            Row::new("C20b", ITEM_LOSS)
                .finish(Err(verdict::not_started("fixture-prepared", &*error)));
            return Err(error);
        }
    };
    let clients = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let verified = run_item_loss(&clients, world, spawns, npcs).await;
    wait_character_released(&clients, 1).await?;
    Ok(verified)
}

async fn run_item_loss(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> bool {
    let mut custody = Row::new("C20b", ITEM_LOSS).needs(&[fixture_need(clients, 1).await]);
    let watch = custody.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(850),
            "item-loss journey deadline; remaining actions unproven",
            item_loss(&mut custody, clients, world, spawns, npcs),
        )
        .await;
    let verified = result.is_ok() && custody.complete();
    custody.finish(result);
    verified
}

fn declare_pvp_fixtures(row: &str) {
    character_prep::declare_seeded(
        row,
        "open-pvp-world,levels,bank-gold,placement",
        "the baseline World refuses player fights; every purchase, death and refusal is played",
    );
}

pub(super) async fn run_blessing_death(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> bool {
    use pvp_fixture::{ADVENTURER, CONSUMPTION_KILLER, CONSUMPTION_VICTIM, PvpWorld, TWIST_KILLER};
    declare_pvp_fixtures("C20c");
    let mut consumption = Row::new("C20c", BLESSING_DEATH);
    let prepared = async {
        TestResult::Ok((
            PvpWorld::prepared(clients, "C20c", &[ADVENTURER, CONSUMPTION_KILLER]).await?,
            PvpWorld::prepared(clients, "C20c", &[TWIST_KILLER, CONSUMPTION_VICTIM]).await?,
        ))
    }
    .await;
    let (adventurers, victims) = match prepared {
        Ok(worlds) => worlds,
        Err(error) => {
            consumption.finish(Err(verdict::not_started("fixture-prepared", &*error)));
            return false;
        }
    };
    let (adventurers, victims) = (adventurers.clients(clients), victims.clients(clients));
    let watch = consumption.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(1500),
            "blessing consumption journey deadline; remaining actions unproven",
            blessing_death(
                &mut consumption,
                &adventurers,
                &victims,
                world,
                spawns,
                npcs,
            ),
        )
        .await;
    let verified = result.is_ok() && consumption.complete();
    consumption.finish(result);
    verified
}

pub(super) async fn run_blessing_services(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    use pvp_fixture::{ADVENTURER, PvpWorld, SERVICES_KILLER, SERVICES_VICTIM};
    // This row leaves Twist of Fate held, so its victim is not the consumption row's.
    declare_pvp_fixtures("P16");
    let mut services = Row::new("P16", BLESSING_SERVICES);
    let prepared = async {
        TestResult::Ok((
            PvpWorld::prepared(clients, "P16", &[ADVENTURER, SERVICES_KILLER]).await?,
            PvpWorld::prepared(clients, "P16", &[ADVENTURER, SERVICES_VICTIM]).await?,
        ))
    }
    .await;
    let (adventurers, buyers) = match prepared {
        Ok(worlds) => worlds,
        Err(error) => {
            services.finish(Err(verdict::not_started("fixture-prepared", &*error)));
            return;
        }
    };
    let (adventurers, buyers) = (adventurers.clients(clients), buyers.clients(clients));
    let watch = services.0.watch();
    let result = watch
        .bound(
            Duration::from_secs(1800),
            "blessing services journey deadline; remaining actions unproven",
            blessing_services(&mut services, &adventurers, &buyers, world, spawns, npcs),
        )
        .await;
    services.finish(result);
}

// P10 owns its connection and its character; see `run_resting_bonuses`.
const RESTING_BONUSES: &[&str] = &[
    "unopened-claim-refused",
    "shrine-open-and-claim",
    "duplicate-claim-refused",
    "relog-daily-streak",
    "bonuses-without-streak",
    "player-earned-deficits",
    "resting-double-health-mana",
    "resting-soul-and-stamina",
    "relog-bonus-state",
    "outside-bonuses-stop",
    "reentry-restarts-cadence",
    "resting-area-classification",
];

fn bounded_stamina(minutes: u16) -> TestResult<u16> {
    if minutes > 2520 {
        return Err(format!("native stamina exceeds 2520: {minutes}").into());
    }
    Ok(minutes)
}

async fn resting_stamina(client: &mut DevClientSession) -> TestResult<u16> {
    bounded_stamina(current_stats(client, 50).await?.stamina_minutes)
}

// Independent integer oracle for the row's paladin build; see `resting_units`.
// Carries are private: one completed period can credit floor or ceil of the
// percentage/legacy floor. Doubling applies to that integer credit, before cap.
fn resting_credit(before: u32, after: u32, maximum: u32, units: u64, multiplier: u64) -> bool {
    if after <= before || after >= maximum {
        return false; // A capped or unchanged frame cannot prove the multiplier.
    }
    let gain = u64::from(after - before);
    gain == multiplier * (units / 10_000) || gain == multiplier * units.div_ceil(10_000)
}

/// Regeneration units (1/10_000 point) per completed period as (health, mana). Paladin: 0.08 %
/// health and 0.10 % mana of the maximum, at least 1 health per 8 s and 2 mana per 4 s scaled to
/// 3 s. Royal paladin: 0.10 % and 0.15 %, at least 1 health per 6 s and 2 mana per 3 s.
fn resting_units(max_health: u32, max_mana: u32, promoted: bool) -> (u64, u64) {
    let (health, mana) = (u64::from(max_health), u64::from(max_mana));
    if promoted {
        ((health * 10).max(5_000), (mana * 15).max(20_000))
    } else {
        ((health * 8).max(3_750), (mana * 10).max(15_000))
    }
}

async fn daily_wall(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::daily_reward::DailyRewardWall> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply,
    };
    use oteryn_protocol_oteryn::daily_reward as wire;
    // Unlike the UI convenience Query, this raw Query does not implicitly USE.
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_DAILY_REWARD_V2,
            wire::COMMAND_TYPE_DAILY_REWARD_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P10 daily wall query refused: {reply:?}").into());
    }
    match decode_reply(DailyRewardCommand::Query, &reply.payload)? {
        DailyRewardReply::Wall(wall) => Ok(wall),
        other => Err(format!("P10 expected native daily wall: {other:?}").into()),
    }
}

async fn daily_claim(client: &mut DevClientSession, disposition: u8) -> TestResult {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, send,
    };
    // Five is "try again": the durable holder was busy and the claim wrote nothing.
    const TRY_AGAIN: u8 = 5;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let reply = loop {
        let reply = send(client.session_mut(), &DailyRewardCommand::Claim).await?;
        if !matches!(reply.reply,
            Some(DailyRewardReply::Result(result)) if result.disposition == TRY_AGAIN)
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    let expected_status = if disposition <= 2 {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    if reply.status != expected_status
        || !matches!(reply.reply,
        Some(DailyRewardReply::Result(result)) if result.disposition == disposition
            && result.transaction_id.is_some() == (disposition == 1))
    {
        return Err(format!(
            "P10 daily claim expected disposition={disposition}, observed={reply:?}"
        )
        .into());
    }
    Ok(())
}

fn resting_tiles(world: &BundleWorld, start: TilePos) -> TestResult<(TilePos, TilePos)> {
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let content = crate::content::daily_reward::DailyRewardContent::catalogue()
        .ok_or("P10 production daily reward catalogue unavailable")?;
    let index = provisioning::item_index()?;
    let references = content
        .shrine_source_ids
        .iter()
        .map(|id| provisioning::item_reference(&index, *id))
        .collect::<TestResult<Vec<_>>>()?;
    let facts = world.facts().pinned();
    let mut shrines = Vec::new();
    for (floor, x, y, tile) in world.base().tiles() {
        if start.x.abs_diff(x) > 160 || start.y.abs_diff(y) > 160 {
            continue;
        }
        let at = TilePos { floor, x, y };
        if tile.ids().iter().zip(tile.depths()).filter(|(_, depth)| **depth == 0)
            .enumerate().any(|(ordinal, (id, _))| {
                u8::try_from(ordinal).ok().and_then(|ordinal| facts.base_entry(at, ordinal, *id))
                    .is_some_and(|entry| matches!(entry.definition, MapDefinition::Item(reference) if references.contains(&reference)))
            }) {
            shrines.push(at);
        }
    }
    shrines.sort_by_key(|at| (start.x.abs_diff(at.x).max(start.y.abs_diff(at.y)), *at));
    for shrine in shrines {
        let Some(path) = route(world, start, |at| {
            at.floor == shrine.floor
                && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.protection_zone())
        }) else {
            continue;
        };
        // Resolve the exact endpoint through the same bundle movement oracle.
        let mut inside = start;
        for direction in path {
            inside = destination(world, inside, direction)
                .ok_or("P10 shrine path endpoint unavailable")?;
        }
        let outside_path = route(world, inside, |at| {
            at.floor == inside.floor
                && at.x.abs_diff(inside.x).max(at.y.abs_diff(inside.y)) >= 4
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        });
        if let Some(path) = outside_path {
            let mut outside = inside;
            for direction in path {
                outside = destination(world, outside, direction)
                    .ok_or("P10 outside path endpoint unavailable")?;
            }
            return Ok((inside, outside));
        }
    }
    Err("P10 player route blocked: no reachable production reward shrine with a PZ approach and outside return route in the 160-tile town window".into())
}

async fn resting_walk(
    client: &mut DevClientSession,
    world: &BundleWorld,
    to: TilePos,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    if let Some(path) = route(world, from, |at| at == to) {
        walk(client, world, &path).await?;
    } else {
        // Only a ladder leaves the rat sewer.
        let path = rat_followup_route(world, from, |at| at == to)
            .ok_or_else(|| format!("P10 player walking route blocked: {from:?}->{to:?}"))?;
        walk_town_actions(client, world, &path).await?;
    }
    if tile(client.world_spatial().actor_position)? != to {
        return Err(format!("P10 server STEP did not reach {to:?}").into());
    }
    Ok(())
}

// Time the observed outside->PZ STEP, rather than the final shrine approach.
async fn resting_reentry(
    client: &mut DevClientSession,
    world: &BundleWorld,
    inside: TilePos,
) -> TestResult<tokio::time::Instant> {
    let mut at = tile(client.world_spatial().actor_position)?;
    let path = route(world, at, |at| at == inside).ok_or("P10 reentry walking route blocked")?;
    let mut entered = None;
    for direction in path {
        let to = destination(world, at, direction).ok_or("P10 reentry destination absent")?;
        let is_pz = |at: TilePos| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| tile.protection_zone())
        };
        if is_pz(to) && !is_pz(at) {
            entered = Some(tokio::time::Instant::now());
        } else if !is_pz(to) {
            entered = None;
        }
        walk(client, world, std::slice::from_ref(&direction)).await?;
        at = tile(client.world_spatial().actor_position)?;
        if at != to {
            return Err("P10 reentry STEP did not reach the native bundle destination".into());
        }
    }
    entered.ok_or_else(|| "P10 reentry did not observe an outside-to-PZ boundary crossing".into())
}

async fn resting_spend(client: &mut DevClientSession, soul: bool) -> TestResult {
    use oteryn_protocol_oteryn::{
        actor_spell::{SpellCastDisposition, SpellTarget},
        actor_spell_catalog as wire,
    };
    let snapshot = client
        .session_mut()
        .gated_snapshot(wire::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("P10 player spell prerequisite blocked: native own-actor spell catalogue absent")?;
    let entries = wire::decode_catalog(&snapshot.payload)
        .map_err(|error| format!("P10 served spell catalogue: {error:?}"))?;
    let spell = entries.iter().find(|entry| entry.available && entry.rune_item.is_none()
        && if soul { entry.soul > 0 && entry.words == "exevo con" } else { entry.words == "exura" })
        .ok_or_else(|| format!("P10 player {} deficit blocked: the declared level 100 paladin has no available {} in the admitted native catalogue", if soul { "soul" } else { "mana" }, if soul { "exevo con" } else { "exura" }))?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("P10 pre-cast vitals absent")?;
    let result = client
        .cast_spell(
            NonZeroU32::new(spell.cast_index).ok_or("P10 served spell index zero")?,
            SpellTarget::None,
            false,
        )
        .await?;
    if result.disposition != SpellCastDisposition::Cast {
        return Err(format!(
            "P10 real player {} deficit cast {} refused: {result:?}; ordinary items={:?}",
            if soul { "soul" } else { "mana" },
            spell.words,
            client.inventory()
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let after = client
            .actor_vitals()
            .copied()
            .ok_or("P10 post-cast vitals absent")?;
        if if soul {
            after.soul < before.soul
        } else {
            after.mana < before.mana
        } {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "P10 accepted cast supplied no {} debit frame: {before:?}->{after:?}",
                if soul { "soul" } else { "mana" }
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn resting_deficits(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    outside: TilePos,
) -> TestResult {
    // A real credited kill debits stamina. No combat/minute override is used.
    let before = progress(client).await?;
    client_hunt::hunt_rat(client, world, spawns)
        .await
        .map_err(|error| {
            format!("P10 earned stamina/HP deficit prerequisite: real rat hunt: {error}")
        })?;
    if progress(client).await?.0 <= before.0 {
        return Err("P10 stamina prerequisite blocked: real rat hunt produced no earned XP".into());
    }
    resting_walk(client, world, outside).await?;
    relog(client, clients, 0xf3).await?; // Clears the unrelated kill-triggered soul window.
    let stamina = resting_stamina(client).await?;
    if stamina >= 2520 {
        return Err(format!("P10 stamina deficit blocked after earned kill and fresh admission: observed={stamina}, need <2520").into());
    }
    resting_spend(client, false).await?;
    resting_spend(client, true).await?;
    // Exura can heal: obtain HP loss after resource spending, without another
    // kill that could reopen the unrelated soul window.
    // Hunt closes its target; return to an actual spawn for nonlethal damage.
    travel_to_spawn(client, world, spawns, "oteryn:creature.rat").await?;
    // Wait for nonlethal native damage, then physically retreat. A death fails this setup.
    // The walk back regenerates health, so stay for 24 missing HP while the time allows it;
    // eight are the minimum.
    let health = client
        .actor_vitals()
        .ok_or("P10 hunt vitals missing")?
        .health;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    while client
        .actor_vitals()
        .is_none_or(|v| v.health >= health || v.max_health - v.health < 24)
    {
        if tokio::time::Instant::now() >= deadline {
            if client
                .actor_vitals()
                .is_some_and(|v| v.health < health && v.max_health - v.health >= 8)
            {
                break;
            }
            return Err("P10 HP deficit prerequisite blocked: no nonlethal native rat damage with at least eight missing HP".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    if client.actor_vitals().is_none_or(|v| v.health == 0) {
        return Err("P10 deficit setup died instead of retaining nonlethal HP loss".into());
    }
    resting_walk(client, world, outside).await?;
    let vitals = client
        .actor_vitals()
        .ok_or("P10 final deficit vitals absent")?;
    if vitals.health == 0
        || vitals.max_health - vitals.health < 8
        || vitals.max_mana - vitals.mana < 2
    {
        return Err(format!("P10 actual travel/regeneration exhausted the earned HP/mana deficits before resting: {vitals:?}").into());
    }
    Ok(())
}

async fn rest_status(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::rest_status::RestStatus> {
    use oteryn_protocol_oteryn::rest_status as wire;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_REST_STATUS_V1,
            wire::COMMAND_TYPE_REST_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P10 rest status refused: {reply:?}").into());
    }
    wire::RestStatus::decode(&reply.payload)
        .ok_or_else(|| "P10 rest status reply is malformed".into())
}

async fn resting_bonuses(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let mut client = connect_world(clients, 0xf2).await?;
    let result: TestResult = async {
        let initial = daily_wall(&mut client).await?;
        if initial.claimed || initial.claim_enabled {
            return Err(format!("P10 fresh-day prerequisite blocked: expected an unclaimed, unopened wall on this fresh GameSession; observed={initial:?}").into());
        }
        let held = custody(client.inventory().ok_or("P10 initial custody missing")?);
        daily_claim(&mut client, 4).await?;
        if daily_wall(&mut client).await? != initial || custody(client.inventory().ok_or("P10 refused-claim custody missing")?) != held {
            return Err("P10 unopened refusal changed daily state or item custody".into());
        }
        row.pass("unopened-claim-refused", initial);
        let (inside, outside) = resting_tiles(world, tile(client.world_spatial().actor_position)?)?;
        resting_walk(&mut client, world, inside).await?;
        let opened = client.session_mut().use_object(b"oteryn:placement/daily-reward-shrine", 0).await?;
        if opened.disposition != UseDisposition::Committed {
            return Err(format!("P10 real shrine USE refused at {inside:?}: {opened:?}").into());
        }
        let ready = daily_wall(&mut client).await?;
        if !ready.claim_enabled || ready.claimed || ready.streak != initial.streak || ready.lane_day != initial.lane_day {
            return Err(format!("P10 shrine USE failed to open current daily claim: {ready:?}").into());
        }
        daily_claim(&mut client, 1).await?;
        let claimed = daily_wall(&mut client).await?;
        if !claimed.claimed || claimed.claim_enabled || claimed.streak != initial.streak.saturating_add(1).min(100_000) {
            return Err(format!("P10 real daily claim did not advance consecutive streak once: {initial:?}->{claimed:?}").into());
        }
        row.pass("shrine-open-and-claim", claimed);
        let awarded = custody(client.inventory().ok_or("P10 reward custody missing")?);
        daily_claim(&mut client, 2).await?;
        if daily_wall(&mut client).await? != claimed || custody(client.inventory().ok_or("P10 duplicate custody missing")?) != awarded {
            return Err("P10 duplicate claim changed daily state or item custody".into());
        }
        row.pass("duplicate-claim-refused", claimed);
        relog(&mut client, clients, 0xf3).await?;
        if daily_wall(&mut client).await? != claimed || custody(client.inventory().ok_or("P10 saved reward custody missing")?) != awarded {
            return Err("P10 daily claim/streak/custody did not persist through fresh admission".into());
        }
        row.pass("relog-daily-streak", claimed);
        // Winter Update 2026: the bonuses follow the account, not the daily streak, so one claim is
        // enough and a Premium character gets every tier. docs/contracts/protocol-oteryn/v1/rest-status-v1.md
        let full = rest_status(&mut client).await?;
        if !full.inside_resting_area || full.streak != claimed.streak || (full.health_multiplier, full.mana_multiplier) != (2, 2) || !full.stamina || !full.soul {
            return Err(format!("P10 Premium resting tier differs inside the shrine zone: streak={} status={full:?}", claimed.streak).into());
        }
        row.pass("bonuses-without-streak", full);
        resting_deficits(&mut client, clients, world, spawns, outside).await?;
        let look = self_look(&mut client).await?;
        let promoted = look.ends_with(", royal paladin).");
        if !promoted && !look.ends_with(", paladin).") {
            return Err(format!("P10 declared paladin prerequisite blocked: native build={look}").into());
        }
        let initial_vitals = client.actor_vitals().copied().ok_or("P10 deficit vitals missing")?;
        row.pass("player-earned-deficits", (initial_vitals, resting_stamina(&mut client).await?));
        let started = resting_reentry(&mut client, world, inside).await?;
        daily_wall(&mut client).await?; // Install the saved streak; do not reset cadence during observation.
        client.take_events();
        let mut previous = client.actor_vitals().copied().ok_or("P10 resting vitals missing")?;
        let stamina_before = resting_stamina(&mut client).await?;
        let soul_before = previous.soul;
        let mut health = false;
        let mut mana = false;
        let mut soul = false;
        // The server counts whole seconds from the step into the protection zone.
        let mut next_stamina_read = tokio::time::Instant::now();
        let deadline = next_stamina_read + Duration::from_secs(390);
        let mut stamina = stamina_before;
        let stamina_after = loop {
            verdict::Harness::global().bounded_wait(deadline, "p10-resting-bonus");
            client.service_liveness(Duration::from_millis(50)).await?;
            for event in client.take_events() {
                if let SessionEvent::ActorVitals(delta) = event {
                    let v = delta.value;
                    if v.health == 0 || v.health < previous.health || v.mana < previous.mana || v.soul < previous.soul
                        || v.health > v.max_health || v.mana > v.max_mana {
                        return Err(format!("P10 unrelated damage/debit/death or cap violation during resting: {previous:?}->{v:?}").into());
                    }
                    if v.health > previous.health && v.health < v.max_health {
                        let (units, _) = resting_units(v.max_health, v.max_mana, promoted);
                        if !resting_credit(previous.health, v.health, v.max_health, units, 2) {
                            return Err(format!("P10 resting HP gain is not the doubled integer credit: {previous:?}->{v:?}").into());
                        }
                        // Where base/double floor/ceil sets overlap, wait for a credit
                        // that actually distinguishes the multiplier from a base tick.
                        health |= u64::from(v.health - previous.health) > units.div_ceil(10_000);
                    }
                    if v.mana > previous.mana && v.mana < v.max_mana {
                        let (_, units) = resting_units(v.max_health, v.max_mana, promoted);
                        if !resting_credit(previous.mana, v.mana, v.max_mana, units, 2) {
                            return Err(format!("P10 resting mana gain is not the doubled integer credit: {previous:?}->{v:?}").into());
                        }
                        mana |= u64::from(v.mana - previous.mana) > units.div_ceil(10_000);
                    }
                    if v.soul > previous.soul {
                        if v.soul != previous.soul + 1 || started.elapsed() < Duration::from_secs(if promoted { 14 } else { 119 }) {
                            return Err(format!("P10 soul cadence/credit differs: {previous:?}->{v:?} elapsed={:?}", started.elapsed()).into());
                        }
                        soul = true;
                    }
                    previous = v;
                }
            }
            if tokio::time::Instant::now() >= next_stamina_read {
                stamina = resting_stamina(&mut client).await?;
                next_stamina_read = tokio::time::Instant::now() + Duration::from_secs(1);
            }
            if stamina < stamina_before {
                return Err(format!("P10 stamina unexpectedly debited while resting: {stamina_before}->{stamina}").into());
            }
            if stamina > stamina_before {
                let interval = if stamina_before >= 2340 { 360 } else { 180 };
                if stamina != stamina_before + 1 || started.elapsed() < Duration::from_secs(interval - 1) {
                    return Err(format!("P10 stamina cadence/credit differs: {stamina_before}->{stamina} elapsed={:?}", started.elapsed()).into());
                }
                break stamina;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("P10 actual resting bonus deadline: doubled_hp={health} doubled_mana={mana} soul={soul} soul_before={soul_before} observed={previous:?} stamina={stamina_before}->{stamina}; Premium tiers require current membership and real deficits; no membership grant permitted").into());
            }
        };
        if !health || !mana || !soul {
            return Err(format!("P10 real resting observations incomplete: doubled_hp={health} doubled_mana={mana} soul={soul}, last={previous:?}").into());
        }
        row.pass("resting-double-health-mana", previous);
        row.pass("resting-soul-and-stamina", (soul_before, previous.soul, stamina_before, stamina_after));
        relog(&mut client, clients, 0xf3).await?;
        if daily_wall(&mut client).await? != claimed || resting_stamina(&mut client).await? != stamina_after
            || client.actor_vitals().is_none_or(|v| v.soul != previous.soul || v.health < previous.health || v.mana < previous.mana) {
            return Err("P10 earned bonuses/streak did not persist through fresh admission".into());
        }
        row.pass("relog-bonus-state", (client.actor_vitals(), stamina_after));
        resting_deficits(&mut client, clients, world, spawns, outside).await?;
        let mut previous_outside = client.actor_vitals().copied().ok_or("P10 outside vitals absent")?;
        let mut base_health = false;
        let mut base_mana = false;
        let outside_soul = client.actor_vitals().ok_or("P10 outside vitals absent")?.soul;
        let outside_stamina = resting_stamina(&mut client).await?;
        if outside_stamina >= 2520 {
            return Err("P10 outside negative-path stamina prerequisite capped; absence of a gain would be vacuous".into());
        }
        let mut next_stamina_read = tokio::time::Instant::now();
        let mut observed_stamina = outside_stamina;
        let until = tokio::time::Instant::now() + Duration::from_secs(370);
        while tokio::time::Instant::now() < until {
            verdict::Harness::global().bounded_wait(until, "p10-outside-sample");
            client.service_liveness(Duration::from_millis(100)).await?;
            for event in client.take_events() {
                if let SessionEvent::ActorVitals(delta) = event {
                    let v = delta.value;
                    if v.health < previous_outside.health || v.mana < previous_outside.mana {
                        return Err(format!("P10 outside sample invalidated by damage/debit: {previous_outside:?}->{v:?}").into());
                    }
                    if v.health > previous_outside.health && v.health < v.max_health {
                        if !resting_credit(previous_outside.health, v.health, v.max_health,
                            resting_units(v.max_health, v.max_mana, promoted).0, 1) {
                            return Err(format!("P10 resting HP multiplier leaked outside: {previous_outside:?}->{v:?}").into());
                        }
                        base_health = true;
                    }
                    if v.mana > previous_outside.mana && v.mana < v.max_mana {
                        if !resting_credit(previous_outside.mana, v.mana, v.max_mana,
                            resting_units(v.max_health, v.max_mana, promoted).1, 1) {
                            return Err(format!("P10 resting mana multiplier leaked outside: {previous_outside:?}->{v:?}").into());
                        }
                        base_mana = true;
                    }
                    previous_outside = v;
                }
            }
            if tokio::time::Instant::now() >= next_stamina_read {
                observed_stamina = resting_stamina(&mut client).await?;
                next_stamina_read = tokio::time::Instant::now() + Duration::from_secs(1);
            }
            if tile(client.world_spatial().actor_position)? != outside
                || client.actor_vitals().is_none_or(|v| v.soul != outside_soul || v.health == 0)
                || observed_stamina != outside_stamina {
                return Err("P10 resting soul/stamina leaked outside PZ, or outside encounter invalidated isolation".into());
            }
        }
        if !base_health || !base_mana {
            return Err(format!("P10 outside base regeneration unproven: HP={base_health} mana={base_mana}; cap observations do not prove absence of a multiplier").into());
        }
        let status_outside = rest_status(&mut client).await?;
        if status_outside.inside_resting_area || status_outside.streak != claimed.streak {
            return Err(format!("P10 server reports a resting area outside the protection zone: {status_outside:?}").into());
        }
        row.pass("outside-bonuses-stop", (outside, outside_soul, outside_stamina));
        let started = resting_reentry(&mut client, world, inside).await?;
        let interval = if promoted { 15 } else { 120 };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(interval + 10);
        loop {
            verdict::Harness::global().bounded_wait(deadline, "p10-reentry-soul");
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            let soul = client.actor_vitals().ok_or("P10 reentry soul frame missing")?.soul;
            if soul != outside_soul {
                if soul != outside_soul + 1 || started.elapsed() < Duration::from_secs(interval - 1) {
                    return Err(format!("P10 reentry credited old/outside cadence: soul {outside_soul}->{soul}, elapsed={:?}", started.elapsed()).into());
                }
                row.pass("reentry-restarts-cadence", (soul, started.elapsed()));
                break;
            }
            if tokio::time::Instant::now() > deadline {
                return Err(format!("P10 no renewed resting soul credit after reentry: soul={outside_soul} interval={interval}").into());
            }
        }
        // The accepted contract classifies every protection zone as a resting area.
        let status_inside = rest_status(&mut client).await?;
        if !status_inside.inside_resting_area {
            return Err(format!("P10 server reports no resting area in the shrine zone: {status_inside:?}").into());
        }
        row.pass("resting-area-classification", (status_outside, status_inside));
        Ok(())
    }.await;
    let cleanup = return_and_release(&mut client, Slot::shared(clients, "P10"), world).await;
    result.and(cleanup)
}

#[cfg(test)]
mod resting_tests {
    use super::*;

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn resting_credit_distinguishes_multipliers_and_rejects_caps() {
        assert!(resting_credit(10, 12, 100, 5000, 2));
        assert!(!resting_credit(10, 11, 100, 5000, 2));
        assert!(resting_credit(10, 11, 100, 5000, 1));
        assert!(!resting_credit(10, 12, 100, 5000, 1));
        assert!(resting_credit(10, 12, 100, 15_001, 2));
        assert!(resting_credit(10, 14, 100, 15_001, 2));
        assert!(!resting_credit(10, 13, 100, 15_001, 2));
        assert!(!resting_credit(98, 100, 100, 10_000, 2));
        assert!(!resting_credit(100, 100, 100, 10_000, 2));
        assert!(!resting_credit(10, 9, 100, 10_000, 2));
    }

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn resting_stamina_requires_current_layout_and_bounded_minutes() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::{GeneralStats, TabView};
        for minutes in [0, 2339, 2340, 2519, 2520, 2521] {
            let payload = TabView::GeneralStats(GeneralStats {
                level: 8,
                stamina_minutes: minutes,
                ..Default::default()
            })
            .encode()
            .map_err(|error| format!("stats encode: {error:?}"))?;
            let mut reply = GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload,
            };
            let stamina = bounded_stamina(stats_frame(&reply, &[])?.stamina_minutes);
            if minutes == 2521 {
                assert!(stamina.is_err());
            } else {
                assert_eq!(stamina?, minutes);
            }
            reply.payload.pop();
            assert!(stats_frame(&reply, &[]).is_err());
        }
        Ok(())
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let logout = client.session_mut().logout().await?;
        match logout.result {
            Some(LogoutResult::Accepted) => return Ok(()),
            Some(LogoutResult::Busy | LogoutResult::InFight { .. })
                if tokio::time::Instant::now() < deadline => {}
            _ => return Err(format!("E2EF6 logout did not settle: {logout:?}").into()),
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

async fn relog(client: &mut DevClientSession, clients: &SeamClients<'_>, tag: u8) -> TestResult {
    let previous = client.join_snapshot().game_session_id;
    logout(client).await?;
    *client = connect_world(clients, tag).await?;
    if client.join_snapshot().game_session_id == previous {
        return Err("fresh admission reused the preceding GameSession".into());
    }
    Ok(())
}

async fn starter_backpack(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_world(clients, 0xe0).await?;
    let result: TestResult = async {
        let index = provisioning::item_index()?;
        // run.sh bootstraps the ordinary Character with the profile's vocation under
        // `newhaven-starter-r1`; the explorer profile is a Knight.
        let profile = std::env::var("NODE_BOOT_PROFILE").unwrap_or_else(|_| "sorcerer".into());
        let vocation = if profile == "explorer" {
            "knight"
        } else {
            profile.as_str()
        };
        let expected = newhaven_loadout(vocation, |id| provisioning::item_reference(&index, id))?;
        check_starter(
            client
                .inventory()
                .ok_or("starter inventory snapshot missing")?,
            &expected,
        )?;
        row.pass("first-entry-backpack", client.inventory());

        // A container cannot be worn as an amulet (the kit occupies both hands). Require the
        // native refusal, then re-admit to check both rollback and the first-entry grant's
        // occupied-slot replay path.
        let source = client
            .inventory()
            .and_then(|inventory| inventory.main_backpack)
            .ok_or("starter main backpack missing")?
            .handle;
        let reply = inventory::send(
            client.session_mut(),
            inventory::MoveRequest {
                source,
                destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Necklace),
                count: None,
            },
        )
        .await?
        .ok_or("starter equipment move capabilities are not selected")?;
        if reply.outcome != items::ItemMoveOutcome::SlotMismatch {
            return Err(format!(
                "starter invalid equip was not refused as SlotMismatch: {reply:?}"
            )
            .into());
        }
        row.pass("invalid-equip-refused", reply);

        relog(&mut client, clients, 0xe1).await?;
        check_starter(
            client
                .inventory()
                .ok_or("starter relog inventory missing")?,
            &expected,
        )?;
        row.pass("relog-custody-no-second-grant", client.inventory());
        relog(&mut client, clients, 0xe2).await?;
        check_starter(
            client
                .inventory()
                .ok_or("second starter relog inventory missing")?,
            &expected,
        )?;
        row.pass("second-relog-no-second-grant", client.inventory());
        Ok(())
    }
    .await;
    // Release this row's session even on an assertion failure; still run the next row.
    let released = logout(&mut client).await;
    result.and(released)
}

async fn temple_respawn(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let mut client = connect_world(clients, 0xe3).await?;
    let result: TestResult = async {
        // death() has a route-less no-op path; that path cannot qualify this row.
        if !client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1)
        {
            return Err("temple journey requires the native bundle map capability".into());
        }
        // This unprovisioned Character has made no citizenship change. The bundle's
        // configured hometown fixes the expected temple BEFORE observing the death.
        let towns = &world.base().subareas;
        let home = towns
            .default_town
            .and_then(|id| towns.town(id))
            .and_then(|town| town.temple)
            .ok_or("compiled world has no default home temple")?;
        let basis = spatial_basis::current(&mut client)?;
        let temple = ActorPosition {
            x: i32::from(home.x),
            y: i32::from(home.y),
            floor: basis.floor(home.floor),
        };
        approach_spawn(
            &mut client,
            Slot::shared(clients, "C20d"),
            world,
            spawns,
            "oteryn:creature.poison_spider",
        )
        .await?;
        let encounter = client.world_spatial().actor_position;
        if encounter.floor == temple.floor
            && encounter
                .x
                .abs_diff(temple.x)
                .max(encounter.y.abs_diff(temple.y))
                <= 8
        {
            return Err("lethal encounter is not away from the configured temple".into());
        }
        row.pass("away-from-temple", (encounter, temple));
        client.session_mut().attack_target(None).await?;
        client.take_events();
        let before = client
            .actor_vitals()
            .ok_or("pre-death vitals absent")?
            .health;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
        loop {
            client.service_liveness(Duration::from_millis(50)).await?;
            let damage = client
                .take_events()
                .into_iter()
                .find_map(|event| match event {
                    SessionEvent::ActorVitals(delta)
                        if delta.value.health > 0 && delta.value.health < before =>
                    {
                        Some(delta.value)
                    }
                    _ => None,
                });
            if let Some(vitals) = damage {
                row.pass("incoming-damage", vitals);
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("no native incoming damage frame before death deadline".into());
            }
        }
        let refused = client.session_mut().logout().await?;
        if !matches!(refused.result, Some(LogoutResult::InFight { .. })) {
            return Err(format!("in-fight logout did not refuse: {refused:?}").into());
        }
        row.pass("in-fight-logout-refused", refused);

        // The existing helper observes further damage, full-health spatial respawn and
        // a new committed server death receipt. It never issues a debug kill.
        client_death::death(&mut client, clients).await?;
        row.pass(
            "lethal-damage-receipt",
            client.world_spatial().actor_position,
        );
        let vitals = *client.actor_vitals().ok_or("respawn vitals absent")?;
        if client.world_spatial().actor_position != temple
            || vitals.health == 0
            || vitals.health != vitals.max_health
        {
            return Err(format!(
                "death did not restore exact home temple and full HP: {:?} {vitals:?}",
                client.world_spatial()
            )
            .into());
        }
        row.pass("exact-temple-full-health", (temple, vitals));
        relog(&mut client, clients, 0xe4).await?;
        let saved = client.actor_vitals().ok_or("respawn relog vitals absent")?;
        if client.world_spatial().actor_position != temple
            || saved.health != vitals.max_health
            || saved.max_health != vitals.max_health
        {
            return Err("fresh admission did not retain the saved temple and full HP".into());
        }
        row.pass(
            "relog-saved-temple-full-health",
            (client.world_spatial(), saved),
        );
        Ok(())
    }
    .await;
    // Preserve the entry position required by the pre-existing phases, even on failure.
    let cleanup = return_and_release(&mut client, Slot::shared(clients, "C20d"), world).await;
    result.and(cleanup)
}

/// Observe live progression through the GeneralStats tab and its negotiated extensions.
#[cfg(test)]
fn stats_frame(
    reply: &GatedCommandResult,
    selected_capabilities: &[u32],
) -> TestResult<GeneralStats> {
    let (stats, _) = general_stats::decode_live(reply, selected_capabilities)
        .ok_or("malformed native GeneralStats frame")?;
    require_level(stats)
}

fn require_level(stats: GeneralStats) -> TestResult<GeneralStats> {
    if stats.level == 0 {
        return Err("native GeneralStats returned level zero".into());
    }
    Ok(stats)
}

async fn current_stats(client: &mut DevClientSession, limit: u8) -> TestResult<GeneralStats> {
    require_level(general_stats::query(client, limit).await?.0)
}

async fn progress(client: &mut DevClientSession) -> TestResult<(u64, u32)> {
    let stats = current_stats(client, 1).await?;
    Ok((stats.experience, stats.level))
}

async fn self_look(client: &mut DevClientSession) -> TestResult<String> {
    use oteryn_protocol_oteryn::item_look as wire;
    let entities = client
        .world_entities()
        .ok_or("native own actor view absent")?;
    let own = entities
        .iter()
        .find(|entry| &entry.entity.identity == entities.own_identity())
        .ok_or("native own actor identity absent")?
        .entity;
    let selection = wire::ItemLookSelection { extended: true };
    let payload = wire::encode_item_look_intent_for(
        wire::ItemLookIntent {
            target: wire::ItemLookTarget::Creature(own),
        },
        selection,
    )
    .map_err(|error| format!("self look intent: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::ITEM_LOOK_CAPABILITY_ID.ok_or("native look capability unallocated")?,
            wire::ITEM_LOOK_COMMAND_ID.ok_or("native look command unallocated")?,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("native self look refused: {reply:?}").into());
    }
    match wire::decode_item_look_result_for(&reply.payload, selection)
        .map_err(|error| format!("self look result: {error:?}"))?
    {
        wire::ItemLookResult::Text(text) => Ok(text),
        result => Err(format!("native self look unavailable: {result:?}").into()),
    }
}

async fn assert_build(
    client: &mut DevClientSession,
    expected: (u64, u32),
    vocation: &str,
) -> TestResult {
    let observed = progress(client).await?;
    let look = self_look(client).await?;
    if observed != expected
        || look != format!("You see yourself (Level {}, {vocation}).", expected.1)
    {
        return Err(format!(
            "native build differs: expected={expected:?}/{vocation} observed={observed:?}/{look}"
        )
        .into());
    }
    Ok(())
}

/// Consume a new conversation frame after this particular command result. A
/// greeting cached before the confirmation cannot prove a successful choice.
/// Oressa walks about, so she can leave the talk range after the player's last step. Only that
/// refusal makes the player step after her and greet again, for at most ten seconds.
async fn greet_oressa(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: oteryn_dev_client::EntityRef,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let greeted = oressa_talk(
            client,
            npc,
            "hi",
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
            "Welcome. Ask about a vocation when you are ready to choose.",
        )
        .await;
        match greeted {
            Err(error)
                if error.to_string().contains("observed NotInRange")
                    && tokio::time::Instant::now() < deadline =>
            {
                evidence(&format!(
                    "E2EF6_SERVICE Oressa out of range own={:?} npc={:?}",
                    client.world_spatial().actor_position,
                    client
                        .world_entities()
                        .and_then(|entities| entities.get(&npc))
                        .map(|entry| entry.position)
                ));
                client.service_liveness(Duration::from_millis(250)).await?;
                step_into_talk_range(client, world, npc).await?;
            }
            greeted => return greeted,
        }
    }
}

async fn oressa_talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
    expected: oteryn_protocol_oteryn::npc_service::NpcIntentDisposition,
    expected_line: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service as wire;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("Oressa talk intent: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let reply = loop {
        let reply = character_prep::command_unless_busy(
            client,
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
        let disposition = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("Oressa talk result: {error:?} {reply:?}"))?;
        // The server sends the disposition Rejected with the command status Rejected.
        let status = if disposition == wire::NpcIntentDisposition::Rejected {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        if reply.status != status {
            return Err(format!("Oressa {text} status and disposition differ: {reply:?}").into());
        }
        if disposition == wire::NpcIntentDisposition::RateLimited
            && tokio::time::Instant::now() < deadline
        {
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
            continue;
        }
        if disposition != expected {
            return Err(format!("Oressa {text}: expected {expected:?}, observed {disposition:?}; required reply={expected_line}").into());
        }
        break reply;
    };
    loop {
        let delta = client
            .session_mut()
            .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        // Walk-away farewells can have been queued before this command.
        if delta.server_sequence <= reply.server_sequence {
            continue;
        }
        let conversation = wire::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("Oressa conversation frame: {error:?}"))?;
        if conversation.open.map(|(actor, _)| actor) != Some(npc)
            || conversation.lines != [expected_line]
        {
            return Err(format!(
                "Oressa {text} returned a different conversation: {conversation:?}"
            )
            .into());
        }
        return Ok(());
    }
}

fn corpse_refs(client: &DevClientSession) -> Vec<oteryn_dev_client::EntityRef> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entry| entry.kind == oteryn_dev_client::EntityKind::Corpse)
        .map(|entry| entry.entity)
        .collect()
}

/// Only ATTACK against an actual adjacent creature can earn the prerequisite.
/// The Character starts one experience point short of the level; the kill that reaches it is
/// its own.
pub(super) async fn earn_level_eight(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(u64, u32)> {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    let mut before = progress(client).await?;
    while before.1 < 8 {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("level-8 prerequisite blocked: real rat hunting budget exhausted at XP={} level={}; no player progression override allowed", before.0, before.1).into());
        }
        travel_to_spawn(client, world, spawns, "oteryn:creature.rat")
            .await
            .map_err(|error| {
                format!(
                    "level-8 prerequisite blocked at XP={} level={}: rat player route: {error}",
                    before.0, before.1
                )
            })?;
        let here = client.world_spatial().actor_position;
        let target = client
            .world_entities()
            .and_then(|entities| {
                entities.iter().find(|entry| {
                    entry.kind == oteryn_dev_client::EntityKind::Creature
                        && entry.position.floor == here.floor
                        && entry
                            .position
                            .x
                            .abs_diff(here.x)
                            .max(entry.position.y.abs_diff(here.y))
                            <= 1
                })
            })
            .copied()
            .ok_or("level-8 prerequisite blocked: no adjacent creature after real rat route")?;
        client.take_events();
        let old_corpses = corpse_refs(client);
        let mut last_seen = target.position;
        let attack = client
            .session_mut()
            .attack_target(Some(&target.entity))
            .await?;
        if attack.disposition != AttackIntentDisposition::Ok {
            return Err(format!("level-8 prerequisite blocked at XP={} level={}: native ATTACK refused {attack:?}; ordinary inventory={:?}", before.0, before.1, client.inventory()).into());
        }
        let kill_deadline = (tokio::time::Instant::now() + Duration::from_secs(60)).min(deadline);
        let mut damaged = false;
        let mut next_step = tokio::time::Instant::now();
        loop {
            client.service_liveness(Duration::from_millis(50)).await?;
            // The attack reaches only a neighbour, and a hurt rat flees.
            client_hunt::chase(client, &target.entity, &mut next_step).await;
            for event in client.take_events() {
                if let SessionEvent::WorldSpatialEntities(delta) = event {
                    damaged |= delta.value.update.iter().any(|entry| entry.entity == target.entity && matches!(entry.detail,
                        oteryn_dev_client::EntityDetail::Actor { health_percent, .. } if health_percent < 100));
                }
            }
            let shown = client
                .world_entities()
                .map(|entities| entities.get(&target.entity).map(|entry| entry.position));
            if let Some(Some(position)) = shown {
                last_seen = position;
            }
            if shown == Some(None) {
                let settled = tokio::time::Instant::now() + Duration::from_secs(5);
                let after = loop {
                    let after = progress(client).await?;
                    if after.0 > before.0 || tokio::time::Instant::now() >= settled {
                        break after;
                    }
                    client.service_liveness(Duration::from_millis(50)).await?;
                    client.take_events();
                };
                // A single lethal hit can remove the target without an intermediate
                // health-percent frame. Credit requires the server's actual XP increase.
                let killed = client.world_entities().is_some_and(|entities| {
                    entities.iter().any(|entry| {
                        entry.kind == oteryn_dev_client::EntityKind::Corpse
                            && !old_corpses.contains(&entry.entity)
                            && entry.position.floor == last_seen.floor
                            && entry
                                .position
                                .x
                                .abs_diff(last_seen.x)
                                .max(entry.position.y.abs_diff(last_seen.y))
                                <= 1
                    })
                });
                if after == before && !killed {
                    // A hurt rat flees. Without a corpse it only left the view: hunt the next one.
                    client.session_mut().attack_target(None).await?;
                    evidence(&format!(
                        "E2EF6_OBSERVATION level-8 target left the view alive last-seen={last_seen:?} XP-level={before:?}"
                    ));
                    break;
                }
                if after.0 <= before.0 || after.1 < before.1 {
                    return Err(format!("level-8 prerequisite blocked: attacked target removed without earned XP; before={before:?} after={after:?} damaged={damaged}").into());
                }
                evidence(&format!(
                    "E2EF6_OBSERVATION level-8 player-kill XP-level {before:?}->{after:?} intermediate-damage={damaged}"
                ));
                before = after;
                break;
            }
            if tokio::time::Instant::now() >= kill_deadline {
                client.session_mut().attack_target(None).await?;
                return Err(format!("level-8 prerequisite blocked: native ATTACK produced no credited kill within budget at XP={} level={} damaged={damaged}; ordinary inventory={:?}", before.0, before.1, client.inventory()).into());
            }
        }
    }
    client.session_mut().attack_target(None).await?;
    if before.1 != 8 {
        return Err(format!(
            "level-8 prerequisite blocked: observed level {} instead of exactly 8",
            before.1
        )
        .into());
    }
    Ok(before)
}

/// Outside the Newhaven tutorial the vocation cards are not offered and a card is refused.
async fn tutorial_choice_refused(client: &mut DevClientSession, card: u8) -> TestResult {
    use oteryn_protocol_oteryn::tutorial_vocation as wire;
    let offer = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_TUTORIAL_VOCATION_V1,
        wire::COMMAND_TYPE_TUTORIAL_VOCATION,
        &[],
    )
    .await?;
    if offer.status != CommandStatus::Accepted
        || wire::Observation::decode(&offer.payload) != Some(wire::Observation::default())
    {
        return Err(format!("vocation cards offered outside the tutorial: {offer:?}").into());
    }
    let choice = character_prep::command_unless_busy(
        client,
        wire::CAPABILITY_TUTORIAL_VOCATION_V1,
        wire::COMMAND_TYPE_TUTORIAL_VOCATION,
        &[card],
    )
    .await?;
    if choice.status != CommandStatus::Rejected
        || character_prep::is_busy_refusal(choice.status, &choice.payload)
    {
        return Err(format!("vocation card {card} not refused by its rule: {choice:?}").into());
    }
    Ok(())
}

/// The vocation is a required input of character creation (`docs/contracts/
/// CHARACTER_AUTHORITY_PLATFORM_BOUNDARY.md`), so an admitted character always has one and no
/// later choice may replace it, below level 8 or at it. The accepted first choice of a character
/// without a vocation has no client path; the PostgreSQL case
/// `oressa_confirmed_choice_relog_postgres` covers it.
async fn first_vocation(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
    use oteryn_protocol_oteryn::tutorial_vocation::VOCATIONS;
    character_prep::declare_seeded(
        "S16a",
        "knight-near-level8,placement",
        "a rat gives 15 of the 4200 experience points of level 8, and Oressa stands on Dawnport, where no walking route leads from the town",
    );
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_S16A_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::prepare_build(clients, 1, 7, "knight-near-level8").await?;
    let slot = Slot::shared(clients, "S16a");
    let mut client = connect_world(clients, 0xe5).await?;
    let result: TestResult = async {
        let initial = progress(&mut client).await?;
        if initial.1 >= 8 {
            return Err(format!("underlevel refusal prerequisite blocked: ordinary character already level {}; no level reset permitted", initial.1).into());
        }
        let look = self_look(&mut client).await?;
        let vocation = VOCATIONS
            .into_iter()
            .find(|name| look == format!("You see yourself (Level {}, {name}).", initial.1))
            .ok_or_else(|| format!("created character has no base vocation: {look}"))?;
        // Any other vocation: a choice that took effect would show in the next look.
        let (card, other) = (1_u8..)
            .zip(VOCATIONS)
            .find(|(_, name)| *name != vocation)
            .ok_or("no other vocation")?;
        let question = format!("Do you wish to become a {other}? Say yes to confirm, or no to reconsider.");
        let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.oressa").await?;
        greet_oressa(&mut client, world, npc).await?;
        row.pass("oressa-reachable", npc);
        oressa_talk(&mut client, npc, "yes", Rejected, "Choose a vocation before confirming.").await?;
        assert_build(&mut client, initial, vocation).await?;
        row.pass("unquoted-confirmation-refused", initial);
        oressa_talk(&mut client, npc, other, Accepted, &question).await?;
        oressa_talk(&mut client, npc, "yes", Rejected, "Reach level 8 before making your first vocation choice.").await?;
        assert_build(&mut client, initial, vocation).await?;
        row.pass("underlevel-choice-refused", initial);

        // A refused confirmed choice remains in the per-session conversation.
        // Fresh admission clears it and also verifies the refusal was durable.
        relog(&mut client, clients, 0xe6).await?;
        assert_build(&mut client, initial, vocation).await?;

        // The rats of the town are hunted on foot, so the character goes back there first.
        return_to_town(&mut client, slot, world).await?;
        let earned = earn_level_eight(&mut client, world, spawns).await?;
        assert_build(&mut client, earned, vocation).await?;
        row.pass("earned-level-eight", earned);
        // The cave rats keep the fight lock running. It ends in the town, before the placement.
        return_to_town(&mut client, slot, world).await?;
        let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.oressa").await?;
        // A creature fought on the way home gives experience too; it can only add to the build.
        let hunted = earned;
        let earned = progress(&mut client).await?;
        if earned.0 < hunted.0 || earned.1 < hunted.1 {
            return Err(format!("the way home lost progress: hunted={hunted:?} observed={earned:?}").into());
        }
        greet_oressa(&mut client, world, npc).await?;
        oressa_talk(&mut client, npc, other, Accepted, &question).await?;
        assert_build(&mut client, earned, vocation).await?;
        oressa_talk(&mut client, npc, "no", Accepted, "Take your time before choosing your vocation.").await?;
        oressa_talk(&mut client, npc, "yes", Rejected, "Choose a vocation before confirming.").await?;
        assert_build(&mut client, earned, vocation).await?;
        row.pass("declined-choice-unchanged", earned);
        tutorial_choice_refused(&mut client, card).await?;
        assert_build(&mut client, earned, vocation).await?;
        row.pass("tutorial-choice-refused", (card, other));
        // The level is reached, so only the vocation that the character already has refuses this.
        // The server answers both causes with the same line.
        oressa_talk(&mut client, npc, other, Accepted, &question).await?;
        oressa_talk(&mut client, npc, "yes", Rejected, "Reach level 8 before making your first vocation choice.").await?;
        assert_build(&mut client, earned, vocation).await?;
        row.pass("level-eight-choice-refused", earned);
        relog(&mut client, clients, 0xe7).await?;
        assert_build(&mut client, earned, vocation).await?;
        row.pass("relog-vocation-xp-level", (vocation, earned));
        Ok(())
    }.await;
    let cleanup = return_and_release(&mut client, slot, world).await;
    result.and(cleanup)
}

const EXPERIENCE_LOSS: &[&str] = &[
    "earned-nonzero-xp",
    "unblessed-death-xp-level",
    "unblessed-relog",
    "blessing-purchased",
    "duplicate-blessing-refused",
    "blessed-death-xp-level",
    "blessed-relog-consumed",
    "promotion-purchased",
    "promoted-death-xp-level",
    "promoted-relog",
    "receipt-loss-fields",
];
const ITEM_LOSS: &[&str] = &[
    "earned-loss-eligible-level",
    "unprotected-bag-and-contents",
    "unprotected-death-loss",
    "ground-original-bag-contents",
    "unprotected-relog-custody",
    "amulet-bought-equipped",
    "amulet-invalid-slot-refused",
    "protected-death-consumes-amulet",
    "protected-ground-unchanged",
    "protected-relog-custody",
];

async fn tab(client: &mut DevClientSession, id: u8) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[id, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("native character tab {id} refused: {reply:?}").into());
    }
    Ok(reply.payload)
}

fn read_text(payload: &[u8], cursor: &mut usize) -> TestResult<String> {
    let len = usize::from(*payload.get(*cursor).ok_or("missing text length")?);
    *cursor += 1;
    let text = std::str::from_utf8(
        payload
            .get(*cursor..*cursor + len)
            .ok_or("truncated text")?,
    )?
    .to_owned();
    *cursor += len;
    Ok(text)
}

fn blessing_frame(payload: &[u8]) -> TestResult<Vec<String>> {
    if payload.first() != Some(&6) {
        return Err("expected StoreSummary frame".into());
    }
    let count = usize::from(*payload.get(1).ok_or("missing blessing count")?);
    let mut cursor = 2;
    let mut keys = Vec::new();
    for _ in 0..count {
        keys.push(read_text(payload, &mut cursor)?);
    }
    if payload.len() != cursor + 3 || keys.iter().collect::<BTreeSet<_>>().len() != keys.len() {
        return Err("malformed or duplicate StoreSummary blessings".into());
    }
    keys.sort();
    Ok(keys)
}

async fn blessings(client: &mut DevClientSession) -> TestResult<Vec<String>> {
    blessing_frame(&tab(client, 6).await?)
}

/// The recent deaths of the client's own tab, in the layout its session selected.
async fn deaths(client: &mut DevClientSession) -> TestResult<Vec<(i64, String)>> {
    let payload = tab(client, 2).await?;
    let detailed = client.selected_capabilities().contains(
        &oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1,
    );
    death_frame(&payload, detailed)
}

/// `detailed` rows also carry `level:u32, killer, most_damage, unjustified:u8`.
fn death_frame(payload: &[u8], detailed: bool) -> TestResult<Vec<(i64, String)>> {
    if payload.first() != Some(&2) {
        return Err("expected RecentDeaths frame".into());
    }
    let count = usize::from(u16::from_le_bytes(
        payload.get(1..3).ok_or("missing death count")?.try_into()?,
    ));
    if count > 50 {
        return Err("RecentDeaths exceeds requested page size".into());
    }
    let mut cursor = 3;
    let mut entries = Vec::new();
    for _ in 0..count {
        let at = i64::from_le_bytes(
            payload
                .get(cursor..cursor + 8)
                .ok_or("truncated death time")?
                .try_into()?,
        );
        cursor += 8;
        entries.push((at, read_text(payload, &mut cursor)?));
        if detailed {
            cursor += 4;
            read_text(payload, &mut cursor)?;
            read_text(payload, &mut cursor)?;
            if payload
                .get(cursor)
                .is_none_or(|unjustified| *unjustified > 1)
            {
                return Err("malformed death details".into());
            }
            cursor += 1;
        }
    }
    if cursor != payload.len() {
        return Err("trailing RecentDeaths bytes".into());
    }
    Ok(entries)
}

async fn wait_inventory(
    client: &mut DevClientSession,
    matches: impl Fn(&CharacterInventory) -> bool,
    blocker: &str,
) -> TestResult<CharacterInventory> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(view) = client.inventory().filter(|view| matches(view)) {
            return Ok(view.clone());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{blocker}; observed={:?}", client.inventory()).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// The character a row plays, for the fixture placements the row declares.
#[derive(Clone, Copy)]
struct Slot<'a> {
    clients: &'a SeamClients<'a>,
    index: usize,
    row: &'static str,
}

impl<'a> Slot<'a> {
    fn shared(clients: &'a SeamClients<'a>, row: &'static str) -> Self {
        Self {
            clients,
            index: 1,
            row,
        }
    }
}

/// Walk to the goal. A temple respawn or a distant NPC can leave no walking route inside one
/// town; then the character logs out and re-enters at `start`, as a declared placement.
async fn reach(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    start: Option<TilePos>,
    purpose: &str,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let mut path = route(world, tile(client.world_spatial().actor_position)?, &goal);
    if path.is_none() {
        let start = start.ok_or_else(|| format!("no walkable fixture tile near {purpose}"))?;
        place(client, slot, world, start, purpose).await?;
        path = route(world, tile(client.world_spatial().actor_position)?, &goal);
    }
    let path = path.ok_or_else(|| format!("no walking route to {purpose}"))?;
    walk(client, world, &path).await
}

async fn place(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    client.session_mut().attack_target(None).await?;
    logout(client).await?;
    character_prep::place_released_character(slot.clients, slot.index, slot.row, at, purpose)
        .await?;
    // The state that the logout ended with: a monster can kill the character until then.
    let left = client.actor_vitals().copied();
    let died =
        left.is_some_and(|vitals| vitals.health == 0 || vitals.death_occurrence_id.is_some());
    *client = connect_character(slot.clients, 0xd5, slot.index).await?;
    let mut entered = tile(client.world_spatial().actor_position)?;
    // The killing blow can fall after the last vitals frame the client read. The entry at the
    // home temple shows that death: these characters never changed their citizenship, and a
    // living character enters at its saved tile, which was just set to `at`.
    let towns = &world.base().subareas;
    let home = towns
        .default_town
        .and_then(|id| towns.town(id))
        .and_then(|town| town.temple)
        .map(|temple| TilePos {
            x: temple.x,
            y: temple.y,
            floor: temple.floor,
        });
    if entered != at && (died || Some(entered) == home) {
        // Server rule: a character that left dead respawns at its home temple at the next login,
        // whatever its saved tile (composed_admission/first_entry.rs, `AdmissionPosition::Respawn`).
        // That login has used up the respawn, so the placement counts from here.
        evidence(&format!(
            "FIXTURE_PLACEMENT row={} purpose={purpose} died-before-logout respawned={entered:?} vitals-at-logout={left:?}, placed again",
            slot.row
        ));
        logout(client).await?;
        character_prep::place_released_character(slot.clients, slot.index, slot.row, at, purpose)
            .await?;
        *client = connect_character(slot.clients, 0xd5, slot.index).await?;
        entered = tile(client.world_spatial().actor_position)?;
    }
    // A login puts the character beside a saved tile that a creature stands on.
    let beside = |client: &DevClientSession, entered: TilePos| {
        entered.floor == at.floor
            && entered.x.abs_diff(at.x).max(entered.y.abs_diff(at.y)) == 1
            && client.world_entities().is_some_and(|entities| {
                entities
                    .iter()
                    .any(|entry| tile(entry.position).ok() == Some(at))
            })
    };
    if entered != at && !beside(client, entered) {
        // The body of an earlier session can have left the tile since the login. A second login
        // must then restore it exactly; a real placement fault fails again.
        evidence(&format!(
            "FIXTURE_PLACEMENT row={} purpose={purpose} entered={entered:?} without a seen occupant, placed again",
            slot.row
        ));
        logout(client).await?;
        character_prep::place_released_character(slot.clients, slot.index, slot.row, at, purpose)
            .await?;
        *client = connect_character(slot.clients, 0xd5, slot.index).await?;
        entered = tile(client.world_spatial().actor_position)?;
    }
    let beside = beside(client, entered);
    if entered != at && !beside {
        return Err(format!(
            "{} admission did not restore fixture tile {at:?}: entered={entered:?} purpose={purpose} vitals-at-logout={left:?}",
            slot.row
        )
        .into());
    }
    Ok(())
}

async fn return_to_town(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
) -> TestResult {
    client.session_mut().attack_target(None).await?;
    // The rats are reached through a sewer grate, and a ladder leads back. Without this way the
    // placement below would wait for a logout while the rats keep the fight lock running.
    let from = tile(client.world_spatial().actor_position)?;
    if let Some(path) = town_actions::town_action_route(world, from, |at| at == TOWN, true) {
        return walk_town_actions(client, world, &path).await;
    }
    reach(client, slot, world, Some(TOWN), "town", |at| at == TOWN).await
}

async fn return_and_release(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
) -> TestResult {
    let restore = return_to_town(client, slot, world).await;
    let released = logout(client).await;
    restore.and(released)
}

/// Stand next to a live creature of this species, walking whenever a route exists.
async fn approach_spawn(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    if authored_spawn_path(world, here, spawns, creature).is_none() {
        let start = character_prep::spawn_start(world, spawns, creature, |_| true)
            .ok_or_else(|| format!("no walkable fixture tile near a {creature} spawn"))?;
        place(client, slot, world, start, creature).await?;
    }
    travel_to_spawn(client, world, spawns, creature).await
}

/// Level and gold (carried or banked) the next step needs. A prepared character has both;
/// anything missing comes from real rat kills and their loot.
async fn earn_death_prerequisites(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    level: u32,
    gold: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    loop {
        verdict::Harness::global().bounded_wait(deadline, "rat-hunt-prerequisite");
        let build = progress(client).await?;
        let owned = npc_sweep::balances(client).await?;
        let money = owned.carried_gold.saturating_add(owned.bank_gold);
        if build.1 >= level && money >= gold {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("player prerequisite blocked: rat hunting/loot budget exhausted; required level={level} gold={gold}; observed XP={} level={} gold={money}", build.0, build.1).into());
        }
        approach_spawn(client, slot, world, spawns, "oteryn:creature.rat").await
            .map_err(|error| format!("player prerequisite blocked: required level={level} gold={gold}, observed XP={} level={} gold={money}; rat route: {error}", build.0, build.1))?;
        client_hunt::hunt(client).await.map_err(|error| format!("player prerequisite blocked: real rat kill/loot: {error}; required level={level} gold={gold}; before XP={} level={} gold={money}", build.0, build.1))?;
    }
}

async fn approach_service(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    key: &str,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let npc = npcs.npcs.iter().find(|npc| npc.key == key).ok_or_else(|| {
        format!("player prerequisite blocked: compiled world has no {key} placement")
    })?;
    let start = character_prep::npc_fixture_tile(world, npc);
    if start.is_none() {
        for place in &npc.placements {
            let near: Vec<_> = (-4..=4)
                .flat_map(|dy| (-4..=4).map(move |dx| (dx, dy)))
                .filter(|&(dx, dy)| {
                    let at = TilePos {
                        x: place.x,
                        y: place.y,
                        floor: place.floor,
                    };
                    town_actions::offset(at, dx, dy).is_some_and(|at| world.enterable(at))
                })
                .collect();
            evidence(&format!(
                "E2EF6_SERVICE no start tile for {key} at=({},{},{}) enterable-offsets={near:?}",
                place.x, place.y, place.floor
            ));
        }
    }
    reach(client, slot, world, start, key, |at| {
        npc.placements.iter().any(|place| {
            place.floor == at.floor && at.x.abs_diff(place.x).max(at.y.abs_diff(place.y)) <= 3
        })
    })
    .await?;
    npc_lookup::live_npc(client, world, npc).await
}

/// Everything a refused service must leave alone: a fee is taken from carried coins first and
/// then from the bank.
type Holdings = (Vec<(u8, u32, u32, u32, u16)>, u64);

async fn holdings(client: &mut DevClientSession) -> TestResult<Holdings> {
    let bank = npc_sweep::balances(client).await?.bank_gold;
    let carried = custody(client.inventory().ok_or("holdings inventory absent")?);
    Ok((carried, bank))
}

async fn unchanged_holdings(
    client: &mut DevClientSession,
    before: &Holdings,
    blocker: &str,
) -> TestResult {
    wait_inventory(client, |view| custody(view) == before.0, blocker).await?;
    let bank = npc_sweep::balances(client).await?.bank_gold;
    if bank != before.1 {
        return Err(format!("{blocker}: bank gold {}->{bank}", before.1).into());
    }
    Ok(())
}

async fn total_gold(client: &mut DevClientSession) -> TestResult<u64> {
    let owned = npc_sweep::balances(client).await?;
    Ok(owned.carried_gold.saturating_add(owned.bank_gold))
}

async fn service_talk(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
) -> TestResult<Vec<String>> {
    service_answer(client, npc, text).await?.ok_or_else(|| {
        format!("service talk {text}: accepted without a conversation change").into()
    })
}

/// Greets the NPC. One that already talks to this player accepts the greeting without a line:
/// without an open conversation the server answers `NoConversation`, which still fails here.
/// NPCs wander, so one can leave the talk range after the player's last step. Only that refusal
/// makes the player step after the NPC and greet again, for at most ten seconds.
async fn greet_service(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: oteryn_dev_client::EntityRef,
    greeting: &str,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let refusal = match service_answer(client, npc, greeting).await {
            Ok(_) => return Ok(()),
            Err(error) => {
                let refusal = error.to_string();
                if !refusal.contains("disposition=NotInRange") {
                    return Err(error);
                }
                refusal
            }
        };
        let own = client.world_spatial().actor_position;
        let seen = client
            .world_entities()
            .and_then(|entities| entities.get(&npc))
            .map(|entry| entry.position);
        evidence(&format!(
            "E2EF6_SERVICE greeting out of range own={own:?} npc={seen:?}"
        ));
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{refusal}; own={own:?} npc={seen:?}").into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        step_into_talk_range(client, world, npc).await?;
    }
}

/// Walk one step towards talk range of where the NPC stands now, if it is seen out of range.
async fn step_into_talk_range(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: oteryn_dev_client::EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
    let here = tile(client.world_spatial().actor_position)?;
    let Some(position) = client
        .world_entities()
        .and_then(|entities| entities.get(&npc))
        .map(|entry| entry.position)
    else {
        return Ok(());
    };
    let there = tile(position)?;
    let in_range = |at| u32::from(full_row_w01b::distance(at, there)) <= TALK_RANGE_TILES;
    if in_range(here) {
        return Ok(());
    }
    let blocked = visible_blocking_tiles(client);
    let path = route_with_landings(
        here,
        in_range,
        |at| !blocked.contains(&at) && full_row_w01b::distance(at, here) <= 12,
        |at, direction| destination(world, at, direction),
    );
    if let Some(direction) = path.and_then(|path| path.first().copied())
        && let Err(error) = walk(client, world, &[direction]).await
    {
        // Someone may step onto the tile first: the caller looks again.
        evidence(&format!("E2EF6_SERVICE step to the NPC refused: {error}"));
    }
    Ok(())
}

/// The NPC's lines for an accepted talk, or `None` when it stays silent: an NPC without a reply
/// to a word only drops the open offer.
async fn service_answer(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
) -> TestResult<Option<Vec<String>>> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("service talk encode: {error:?}"))?;
    // The conversation change may be sent before or after the command's own result.
    let sent_after = client.last_server_sequence();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut rate_limited = false;
    let reply = loop {
        let reply = client
            .session_mut()
            .settled_reply(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let disposition = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("service reply: {error:?}"))?;
        if disposition == wire::NpcIntentDisposition::RateLimited
            && tokio::time::Instant::now() < deadline
        {
            rate_limited = true;
            client.service_liveness(Duration::from_millis(50)).await?;
            continue;
        }
        if reply.status != CommandStatus::Accepted || disposition != wire::NpcIntentDisposition::Ok
        {
            return Err(format!(
                "player service prerequisite blocked: {text}: {reply:?} disposition={disposition:?}"
            )
            .into());
        }
        break reply;
    };
    // A player whose greeting stays unanswered says it once more, inside the same five seconds.
    let mut greet_again = text == "hi";
    let silence = Duration::from_millis(if greet_again { 2_500 } else { 5_000 });
    loop {
        let Ok(delta) = tokio::time::timeout(
            silence,
            client
                .session_mut()
                .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1),
        )
        .await
        else {
            evidence(&format!("E2EF6_SERVICE silent text={text} reply={reply:?}"));
            if std::mem::take(&mut greet_again) {
                client
                    .session_mut()
                    .settled_reply(
                        wire::CAPABILITY_NPC_SERVICE_V1,
                        wire::COMMAND_TYPE_NPC_TALK_INTENT,
                        &payload,
                    )
                    .await?;
                continue;
            }
            return Ok(None);
        };
        let delta = delta?;
        if delta.server_sequence <= sent_after {
            continue;
        }
        let conversation = wire::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("service conversation: {error:?}"))?;
        if conversation.open.map(|(actor, _)| actor) != Some(npc) {
            return Err("service response belongs to another NPC".into());
        }
        if rate_limited && conversation.lines == [SERVICE_BUSY] {
            continue;
        }
        return Ok(Some(conversation.lines));
    }
}

/// `npc_command.rs` answers a read of the busy durable holder with this line, before any commit.
const SERVICE_BUSY: &str = "I cannot check your request right now. Please try again.";

/// Asks for a service and confirms its offer: the lines of the offer and of the confirmation.
/// A confirmation that met the busy holder has used up the offer without a purchase, so the
/// player asks again. The caller proves the ownership and the single charge.
async fn service_confirm(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    request: &str,
) -> TestResult<(Vec<String>, Vec<String>)> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut attempt = 0;
    while attempt == 0 || tokio::time::Instant::now() < until {
        attempt += 1;
        let offer = service_talk(client, npc, request).await?;
        let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: npc,
            text: "yes".into(),
        })
        .map_err(|error| format!("service confirmation encode: {error:?}"))?;
        let sent_after = client.last_server_sequence();
        let reply = client
            .session_mut()
            .settled_reply(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let disposition = wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("service confirmation reply: {error:?}"))?;
        let busy = disposition == wire::NpcIntentDisposition::RateLimited;
        if !busy
            && (reply.status != CommandStatus::Accepted
                || disposition != wire::NpcIntentDisposition::Ok)
        {
            return Err(format!(
                "service {request} confirmation refused: {reply:?} disposition={disposition:?}"
            )
            .into());
        }
        let lines = loop {
            let delta = tokio::time::timeout(
                Duration::from_secs(5),
                client
                    .session_mut()
                    .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1),
            )
            .await
            .map_err(|_| {
                format!("service {request} confirmation without an answer: {reply:?}")
            })??;
            if delta.server_sequence <= sent_after {
                continue;
            }
            let conversation = wire::decode_npc_conversation(&delta.payload)
                .map_err(|error| format!("service conversation: {error:?}"))?;
            if conversation.open.map(|(actor, _)| actor) != Some(npc) {
                return Err("service response belongs to another NPC".into());
            }
            break conversation.lines;
        };
        if !busy {
            return Ok((offer, lines));
        }
        evidence(&format!(
            "E2EF6_SERVICE busy confirmation request={request} attempt={attempt} lines={lines:?}"
        ));
        client.service_liveness(Duration::from_millis(500)).await?;
    }
    Err(format!("service {request} confirmation stayed busy for {attempt} offers in 30 s").into())
}

async fn purchase_service(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: oteryn_dev_client::EntityRef,
    greeting: &str,
    request: &str,
    quote: &str,
    success: &str,
) -> TestResult {
    greet_service(client, world, npc, greeting).await?;
    let (offer, lines) = service_confirm(client, npc, request).await?;
    if offer != [quote] {
        return Err(
            format!("player service prerequisite blocked: {request} quote={offer:?}").into(),
        );
    }
    if lines != [success] {
        return Err(format!(
            "player service prerequisite blocked: {request} confirmed server reply={lines:?}"
        )
        .into());
    }
    Ok(())
}

/// The creature that kills the player in the death journeys.
const LETHAL: &str = "oteryn:creature.poison_spider";

async fn observed_death(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(ActorPosition, (u64, u32), (u64, u32))> {
    let (encounter, before, after, _) =
        observed_death_carrying(client, slot, world, spawns).await?;
    Ok((encounter, before, after))
}

/// No SQL receipt reads: new native history plus actual HP loss and temple deltas. Also returns
/// what the player carried last before the death: the last inventory served away from the temple
/// that still had the main backpack of the encounter.
async fn observed_death_carrying(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(ActorPosition, (u64, u32), (u64, u32), CharacterInventory)> {
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1)
    {
        return Err("death journey requires native production map and lethal encounter".into());
    }
    // A long walk to the spawn proves nothing here and uses up the row's time: a player far from
    // the spiders is placed beside them, as one with no walkable way already is.
    let here = tile(client.world_spatial().actor_position)?;
    if authored_spawn_path(world, here, spawns, LETHAL).is_some_and(|way| way.len() > 120) {
        let start = character_prep::spawn_start(world, spawns, LETHAL, |_| true)
            .ok_or("no walkable fixture tile near the lethal spawn")?;
        place(client, slot, world, start, LETHAL).await?;
    }
    let history = deaths(client).await?;
    let before = progress(client).await?;
    let home = world
        .base()
        .subareas
        .default_town
        .and_then(|id| world.base().subareas.town(id))
        .and_then(|town| town.temple)
        .ok_or("compiled default temple unavailable")?;
    let basis = spatial_basis::current(client)?;
    let temple = ActorPosition {
        x: i32::from(home.x),
        y: i32::from(home.y),
        floor: basis.floor(home.floor),
    };
    // A caller that already stands beside the monster read the ground there, so it stays.
    let name = creature_sweep::display_name(LETHAL)?;
    let here = client.world_spatial().actor_position;
    let beside = client.world_entities().is_some_and(|entities| {
        entities.others().any(|entry| {
            creature_sweep::creature_named(entry, name)
                && entry.position.floor == here.floor
                && entry
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entry.position.y.abs_diff(here.y))
                    <= 3
        })
    });
    if !beside {
        approach_spawn(client, slot, world, spawns, LETHAL).await?;
    }
    let encounter = client.world_spatial().actor_position;
    if encounter == temple {
        return Err("lethal encounter coincides with temple".into());
    }
    client.session_mut().attack_target(None).await?;
    client.take_events();
    let hp = client
        .actor_vitals()
        .ok_or("death entry vitals missing")?
        .health;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut damaged = false;
    let mut carried = client
        .inventory()
        .ok_or("death entry inventory missing")?
        .clone();
    let bag = carried.main_backpack.map(|bag| bag.handle);
    loop {
        verdict::Harness::global().bounded_wait(deadline, "native-death-respawn");
        client.service_liveness(Duration::from_millis(50)).await?;
        // One death settles all its losses, so a view with the old backpack precedes them.
        if client.world_spatial().actor_position != temple
            && client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health > 0)
            && let Some(view) = client.inventory()
            && view.main_backpack.map(|bag| bag.handle) == bag
            && *view != carried
        {
            evidence(&format!(
                "E2EF6_CARRIED changed before death: from={:?} to={:?}",
                custody(&carried),
                custody(view)
            ));
            carried = view.clone();
        }
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event {
                damaged |= delta.value.health < hp;
            }
        }
        if damaged
            && client.world_spatial().actor_position == temple
            && client
                .actor_vitals()
                .is_some_and(|v| v.health > 0 && v.health == v.max_health)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("native death deadline: incoming_damage={damaged} encounter={encounter:?} current={:?}", client.world_spatial().actor_position).into());
        }
    }
    let latest = deaths(client).await?;
    if latest.first() == history.first()
        || latest
            .first()
            .is_none_or(|(_, cause)| !cause.starts_with(&format!("Died at Level {} by ", before.1)))
    {
        return Err(format!("respawn lacks a new matching native death-history receipt: before={history:?} after={latest:?}").into());
    }
    let after = progress(client).await?;
    settle_death_custody(client, &custody(&carried)).await?;
    Ok((encounter, before, after, carried))
}

/// The server sends what a death took from the inventory on a later refresh than the respawn
/// position and vitals (`composed_admission/death.rs`, `inventory_changed`). Wait for that change
/// before the inventory is read. A death that takes nothing leaves the inventory as it was.
async fn settle_death_custody(
    client: &mut DevClientSession,
    carried: &[(u8, u32, u32, u32, u16)],
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .inventory()
        .is_none_or(|view| custody(view) == carried)
        && tokio::time::Instant::now() < deadline
    {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

/// Independent oracle from the accepted finite experience table, including delevelling.
fn expected_death_progress(
    before: (u64, u32),
    blessings: u8,
    promoted: bool,
) -> TestResult<(u64, u32)> {
    let section: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../rulesets/character/experience/native-section.json"
    ))?;
    let table = section["experience_table"]["levels"]
        .as_array()
        .ok_or("canonical XP levels absent")?;
    let thresholds: Vec<(u32, u64)> = table
        .iter()
        .map(|entry| -> TestResult<_> {
            Ok((
                u32::try_from(entry["level"].as_u64().ok_or("canonical level absent")?)?,
                entry["minimum_experience"]
                    .as_str()
                    .ok_or("canonical threshold absent")?
                    .parse()?,
            ))
        })
        .collect::<TestResult<_>>()?;
    if blessings > 7
        || thresholds
            .iter()
            .rev()
            .find(|(_, xp)| *xp <= before.0)
            .map(|(level, _)| *level)
            != Some(before.1)
    {
        return Err("invalid death baseline XP/level/blessings".into());
    }
    let current = thresholds
        .iter()
        .position(|(level, _)| *level == before.1)
        .ok_or("death level outside canonical table")?;
    let next = thresholds
        .get(current + 1)
        .map(|(_, xp)| *xp)
        .ok_or("death test requires a next canonical level")?;
    let percent = 100_u128 - 8 * u128::from(blessings) - if promoted { 30 } else { 0 };
    let lost = (u128::from(next - thresholds[current].1) * percent / 100).min(u128::from(before.0));
    let xp = before.0 - u64::try_from(lost)?;
    let level = thresholds
        .iter()
        .rev()
        .find(|(_, minimum)| *minimum <= xp)
        .map(|(level, _)| *level)
        .ok_or("post-death XP outside canonical table")?;
    Ok((xp, level))
}

async fn experience_loss(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let slot = Slot::shared(clients, "C20a");
    let mut client = connect_world(clients, 0xc0).await?;
    let result = async {
        if !blessings(&mut client).await?.is_empty() { return Err("unblessed baseline prerequisite blocked: ordinary Character already holds blessings".into()); }
        let look = self_look(&mut client).await?;
        if !look.contains(", sorcerer)") { return Err(format!("promotion prerequisite blocked: the prepared character is not an unpromoted sorcerer; self LOOK={look}").into()); }
        earn_death_prerequisites(&mut client, slot, world, spawns, 20, 0).await?;
        row.pass("earned-nonzero-xp", progress(&mut client).await?);
        let mut deaths: Vec<StoredDeath> = Vec::new();
        for (blessed, promoted, check, saved, tag) in [
            (false, false, "unblessed-death-xp-level", "unblessed-relog", 0xc1),
            (true, false, "blessed-death-xp-level", "blessed-relog-consumed", 0xc2),
            (false, true, "promoted-death-xp-level", "promoted-relog", 0xc3),
        ] {
            if blessed {
                earn_death_prerequisites(&mut client, slot, world, spawns, 20, 20_000).await?;
                let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.eremo").await?;
                let quote = blessing_offer(&mut client, WISDOM).await?;
                purchase_service(&mut client, world, npc, "hi", "The Wisdom of Solitude", &quote, "You have received the blessing.").await?;
                let held = blessings(&mut client).await?;
                if held != ["oteryn:blessing.the_wisdom_of_solitude"] { return Err(format!("blessing purchase did not change native ownership: {held:?}").into()); }
                row.pass("blessing-purchased", &held);
                let (_, duplicate) = service_confirm(&mut client, npc, "The Wisdom of Solitude").await?;
                if duplicate != ["You already have this blessing."] || blessings(&mut client).await? != held {
                    return Err(format!("duplicate blessing purchase did not refuse without ownership change: {duplicate:?}").into());
                }
                row.pass("duplicate-blessing-refused", duplicate);
            }
            if promoted {
                earn_death_prerequisites(&mut client, slot, world, spawns, 20, 20_000).await?;
                // The promotion is paid in carried coins only; the seeded gold is in the bank.
                let banker = approach_service(&mut client, slot, world, npcs, "oteryn:npc.naji").await?;
                purchase_service(&mut client, world, banker, "hi", "withdraw 20000 gold", "Do you want to withdraw 20000 gold?", "You have withdrawn 20000 gold.").await?;
                let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.king_tibianus").await?;
                purchase_service(&mut client, world, npc, "Hail King!", "promotion", "Do you want to be promoted for 20000 gold coins?", "You are now promoted.").await?;
                row.pass("promotion-purchased", self_look(&mut client).await?);
            }
            let held_before = blessings(&mut client).await?;
            let (_, before, after) = observed_death(&mut client, slot, world, spawns).await?;
            let expected = expected_death_progress(before, u8::from(blessed), promoted)?;
            if after != expected {
                return Err(format!("death reduction differs: blessed={blessed} promoted={promoted} before={before:?} expected={expected:?} after={after:?}").into());
            }
            row.pass(check, (before, after, before.0 - after.0));
            deaths.push((before, after, held_before));
            relog(&mut client, clients, tag).await?;
            let persisted = progress(&mut client).await?;
            let held = blessings(&mut client).await?;
            if persisted != after || !held.is_empty() { return Err(format!("death XP/level or consumed blessings differ after fresh admission: {persisted:?} {held:?}").into()); }
            row.pass(saved, (persisted, held));
        }
        // The death history the client reads carries only time and cause, so the stored
        // receipts are compared with the three observed deaths, newest first.
        let stored = death_receipts(clients, &clients.characters[1], deaths.len()).await?;
        if !stored.iter().eq(deaths.iter().rev()) {
            return Err(format!("stored death receipts differ from the observed deaths: stored={stored:?} observed={deaths:?}").into());
        }
        row.pass("receipt-loss-fields", stored);
        Ok(())
    }.await;
    let cleanup = return_and_release(&mut client, slot, world).await;
    result.and(cleanup)
}

/// XP and level before, then after, and the blessings held at the death.
type StoredDeath = ((u64, u32), (u64, u32), Vec<String>);

type DeathRow = (i64, i64, i64, i64, i64, Vec<String>, Vec<String>);

async fn death_receipts(
    clients: &SeamClients<'_>,
    character: &[u8],
    count: usize,
) -> TestResult<Vec<StoredDeath>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<DeathRow> = sqlx::query_as(
        "SELECT experience_before, level_before, experience_after, level_after, experience_lost,
                blessings_before, blessings_after
         FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid
         ORDER BY original_character_revision DESC LIMIT $2",
    )
    .bind(character)
    .bind(i64::try_from(count)?)
    .fetch_all(&mut database)
    .await?;
    rows.into_iter()
        .map(|(xp, level, xp_after, level_after, lost, held, kept)| {
            if xp - xp_after != lost || !kept.is_empty() {
                return Err(format!("death receipt is inconsistent: lost={lost} before={xp} after={xp_after} blessings-kept={kept:?}").into());
            }
            Ok((
                (u64::try_from(xp)?, u32::try_from(level)?),
                (u64::try_from(xp_after)?, u32::try_from(level_after)?),
                held,
            ))
        })
        .collect()
}

/// Opens one container and returns what the server shows in it, or `None` when it refuses.
async fn opened_container(
    client: &mut DevClientSession,
    handle: std::num::NonZeroU64,
) -> TestResult<Option<Vec<items::ItemEntry>>> {
    use oteryn_protocol_oteryn::container_tree as tree;
    let payload = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
        handle,
        replace_view: None,
    })
    .map_err(|error| format!("container open encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            tree::CAPABILITY_CONTAINER_TREE_V1,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &payload,
        )
        .await?;
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("container open result: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || outcome != tree::ContainerViewOutcome::Opened {
        evidence(&format!(
            "E2EF6_CONTAINER handle={handle} status={:?} outcome={outcome:?}",
            reply.status
        ));
        return Ok(None);
    }
    loop {
        let delta = client
            .session_mut()
            .read_gated_delta(
                tree::STATE_DOMAIN_CONTAINER_VIEWS,
                tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
            )
            .await?;
        if delta.server_sequence <= reply.server_sequence {
            continue;
        }
        let views = selected_container_views(client.selected_capabilities(), &delta.payload)
            .map_err(|error| format!("container view: {error:?}"))?;
        let view = views
            .views
            .iter()
            .find(|view| view.container_handle == handle)
            .ok_or("opened container has no view delta")?;
        return Ok(Some(view.entries.clone()));
    }
}

/// Uses a corpse and returns what it holds, or `None` when the item does not open as one.
async fn used_corpse(
    client: &mut DevClientSession,
    handle: std::num::NonZeroU64,
) -> TestResult<Option<Vec<items::ItemEntry>>> {
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        evidence(&format!("E2EF6_CORPSE handle={handle} use={used:?}"));
        return Ok(None);
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(view) = client
            .open_container()
            .filter(|view| view.container_handle == Some(handle))
        {
            return Ok(Some(view.entries.clone()));
        }
        if tokio::time::Instant::now() >= until {
            return Err("used corpse did not open within 10s".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn ground_entries(
    client: &mut DevClientSession,
    position: ActorPosition,
) -> TestResult<Vec<items::ItemEntry>> {
    use oteryn_protocol_oteryn::{browse_field as wire, container_tree as tree};
    let payload = wire::encode_browse_field_intent(&wire::BrowseFieldIntent::Open {
        position: items::WorldTilePosition {
            x: position.x,
            y: position.y,
            floor: position.floor,
        },
    })
    .map_err(|error| format!("death ground browse encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_BROWSE_FIELD_V1,
            wire::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || tree::decode_container_view_result(&reply.payload)
            .map_err(|error| format!("ground browse result: {error:?}"))?
            != tree::ContainerViewOutcome::Opened
    {
        return Err(format!("death ground browse refused: {reply:?}").into());
    }
    loop {
        let delta = client
            .session_mut()
            .read_gated_delta(
                tree::STATE_DOMAIN_CONTAINER_VIEWS,
                tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
            )
            .await?;
        if delta.server_sequence <= reply.server_sequence {
            continue;
        }
        let views = selected_container_views(client.selected_capabilities(), &delta.payload)
            .map_err(|error| format!("death ground view: {error:?}"))?;
        let view = views
            .views
            .iter()
            .find(|view| {
                view.browse.is_some_and(|page| {
                    page.position.x == position.x
                        && page.position.y == position.y
                        && page.position.floor == position.floor
                })
            })
            .ok_or("matching ground browse delta missing")?;
        if view
            .browse
            .is_none_or(|page| usize::from(page.total) > view.entries.len())
        {
            return Err(
                "death ground assertions require all entries; ground page exceeds capacity".into(),
            );
        }
        return Ok(view.entries.clone());
    }
}

async fn buy_amulet(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npc: oteryn_dev_client::EntityRef,
    definition: NonZeroU32,
) -> TestResult {
    use super::client_row_c20b::{AMULET_PRICE, require_amulet_price};
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    greet_service(client, world, npc, "hi").await?;
    // trade opens its own domain; do not wait for a conversation on this command.
    let disposition = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: "trade".into(),
        },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(
            format!("Amulet of Loss prerequisite blocked: trade refused {disposition:?}").into(),
        );
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("amulet shop window: {error:?}"))?;
    let (_, revision) = window
        .open
        .filter(|(actor, _)| *actor == npc)
        .ok_or("Amulet of Loss shop did not open for approached NPC")?;
    let mut offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == definition.get()
    });
    let (offer_index, offer) = offers.next().ok_or(
        "Amulet of Loss prerequisite blocked: Eremo's real trade window has no oteryn:item.tibia.i3057 buy offer",
    )?;
    if offers.next().is_some() {
        return Err("Eremo published duplicate Amulet of Loss buy offers".into());
    }
    require_amulet_price(offer.unit_price)?;
    let disposition = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: u32::try_from(offer_index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: AMULET_PRICE,
        },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(format!(
            "Amulet of Loss prerequisite blocked: actual purchase price={} server={disposition:?}",
            offer.unit_price
        )
        .into());
    }
    Ok(())
}

/// Client id, count and slot of each item, for a failure message a person can read.
fn short_custody(items: &[(u8, u32, u32, u32, u16)]) -> Vec<(u16, u32, u8)> {
    items
        .iter()
        .map(|&(slot, _, count, _, look)| (look, count, slot))
        .collect()
}

async fn item_loss(
    row: &mut Row,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let slot = Slot::shared(clients, "C20b");
    let mut client = connect_world(clients, 0xc4).await?;
    let result: TestResult = async {
        if !blessings(&mut client).await?.is_empty() { return Err("unprotected item-loss prerequisite blocked: ordinary Character has held blessings".into()); }
        earn_death_prerequisites(&mut client, slot, world, spawns, 9, 1).await?;
        row.pass("earned-loss-eligible-level", progress(&mut client).await?);
        let index = provisioning::item_index()?;
        // Exercise AoL first so the unprotected death can be terminal: no invented
        // replacement-backpack grant is required to fund the protected case.
        earn_death_prerequisites(&mut client, slot, world, spawns, 9, 50_000).await?;
        let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.eremo").await?;
        let amulet = provisioning::item_reference(&index, 3057)?;
        buy_amulet(&mut client, world, npc, amulet).await?;
        let purchased = wait_inventory(&mut client, |view| view.entries.iter().any(|item| item.item_definition_ref == amulet), "purchased Amulet of Loss inventory delta absent").await?;
        let owned = purchased.entries.iter().find(|item| item.item_definition_ref == amulet).ok_or("purchased amulet disappeared")?;
        let refused = client.move_item(&items::ItemMoveIntent { source: owned.handle, destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::RightHand) }).await?;
        if refused.outcome != items::ItemMoveOutcome::SlotMismatch { return Err(format!("amulet invalid slot did not refuse: {refused:?}").into()); }
        let unchanged = custody(&purchased);
        wait_inventory(&mut client, |view| custody(view) == unchanged, "invalid amulet equip changed custody").await?;
        row.pass("amulet-invalid-slot-refused", refused);
        let equipped = client.move_item(&items::ItemMoveIntent { source: owned.handle, destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Necklace) }).await?;
        if equipped.outcome != items::ItemMoveOutcome::Moved { return Err(format!("amulet equip refused: {equipped:?}").into()); }
        wait_inventory(&mut client, |view| view.equipment.iter().any(|entry| entry.slot == items::EquipmentSlot::Necklace && entry.item.item_definition_ref == amulet), "amulet necklace native delta absent").await?;
        row.pass("amulet-bought-equipped", client.inventory());
        approach_spawn(&mut client, slot, world, spawns, "oteryn:creature.poison_spider").await?;
        let protected_position = client.world_spatial().actor_position;
        let ground_before = ground_entries(&mut client, protected_position).await?;
        let ground_signature = custody(&CharacterInventory { entries: ground_before, ..Default::default() });
        let mut expected = client.inventory().ok_or("protected inventory absent")?.clone();
        expected.equipment.retain(|entry| entry.slot != items::EquipmentSlot::Necklace);
        let expected = custody(&expected);
        let (actual_encounter, _, _) = observed_death(&mut client, slot, world, spawns).await?;
        if actual_encounter != protected_position { return Err("protected death encounter moved after ground baseline".into()); }
        wait_inventory(&mut client, |view| custody(view) == expected, "Amulet of Loss death did not consume only amulet and preserve backpack/contents/equipment").await?;
        row.pass("protected-death-consumes-amulet", &expected);
        relog(&mut client, clients, 0xc6).await?;
        if custody(client.inventory().ok_or("protected relog inventory absent")?) != expected { return Err("protected death custody/amulet consumption differs after fresh admission".into()); }
        row.pass("protected-relog-custody", &expected);
        let destination = tile(protected_position)?;
        reach(&mut client, slot, world, Some(destination), "protected-death-ground", |at| at == destination).await?;
        let after_ground = custody(&CharacterInventory { entries: ground_entries(&mut client, protected_position).await?, ..Default::default() });
        if after_ground != ground_signature { return Err(format!("protected death changed ground custody: before={ground_signature:?} after={after_ground:?}").into()); }
        row.pass("protected-ground-unchanged", after_ground);
        earn_death_prerequisites(&mut client, slot, world, spawns, 9, 1).await?;
        let inventory = client.inventory().ok_or("unprotected inventory missing")?.clone();
        if inventory.entries.is_empty() { return Err("unprotected death requires actual earned loot in backpack".into()); }
        row.pass("unprotected-bag-and-contents", &inventory);
        let baseline = custody(&inventory);
        let (encounter, _, _, inventory) = observed_death_carrying(&mut client, slot, world, spawns).await?;
        // The walk to the encounter can add loot, which the death takes too. It takes nothing away.
        let carried = custody(&inventory);
        let missing: Vec<_> = baseline.iter().filter(|&&(slot, item, count, sub, look)| {
            !carried.iter().any(|&(s, i, c, u, l)| (s, i, u, l) == (slot, item, sub, look) && c >= count)
        }).collect();
        if !missing.is_empty() { return Err(format!("carried items disappeared before the death: missing={missing:?} carried={carried:?}").into()); }
        let original = inventory.main_backpack.ok_or("unprotected death requires a real main backpack")?;
        // The server drops the backpack into the corpse and leaves an empty plain bag in its place.
        let replacement = client_row_c20b::replacement_bag()?;
        let after = wait_inventory(&mut client, |view| view.entries.is_empty()
            && view.main_backpack.is_some_and(|bag| bag.handle != original.handle && bag.item_definition_ref == replacement),
            "unprotected death did not exchange the original backpack and its contents for an empty bag").await?;
        row.pass("unprotected-death-loss", &after);
        let saved = custody(&after);
        relog(&mut client, clients, 0xc5).await?;
        if custody(client.inventory().ok_or("unprotected relog inventory absent")?) != saved { return Err("unprotected death custody differs after fresh admission".into()); }
        row.pass("unprotected-relog-custody", &saved);
        client_row_c20b::capture(&mut client)?;
        let destination = tile(encounter)?;
        reach(&mut client, slot, world, Some(destination), "death-ground", |at| at == destination).await?;
        // Other corpses on this tile can hold a bag of the same kind. Ours holds everything the
        // death took: the main backpack and each equipped item that is no longer worn.
        let kind = |item: &items::ItemEntry| (item.item_definition_ref, item.count, item.sub_type);
        let lost: Vec<_> = std::iter::once((0, &original))
            .chain(
                inventory
                    .equipment
                    .iter()
                    .filter(|worn| !after.equipment.iter().any(|kept| kept.item.handle == worn.item.handle))
                    .map(|worn| (worn.slot as u8, &worn.item)),
            )
            .collect();
        // A corpse of another row's character can hold the same starter backpack (with the 50
        // starter gold that ours has paid towards the amulet), and what is in a bag shows only
        // once it is taken out. So each such bag is opened, and one has to hold exactly ours.
        let expected = custody(&CharacterInventory { entries: inventory.entries.clone(), ..Default::default() });
        let ground = ground_entries(&mut client, encounter).await?;
        let mut candidates = Vec::new();
        let mut own_bag = None;
        for entry in &ground {
            // A corpse opens with USE; the container view command reads ordinary containers only.
            let held = used_corpse(&mut client, entry.handle).await?;
            evidence(&format!("E2EF6_GROUND C20b entry={entry:?} opened={held:?}"));
            let mut unmatched: Vec<_> = held.iter().flatten().map(kind).collect();
            let holds_all = lost.iter().all(|&(_, item)| {
                let found = unmatched.iter().position(|held| *held == kind(item));
                found.map(|at| unmatched.swap_remove(at)).is_some()
            });
            let dropped = held.iter().flatten().copied().find(|item| kind(item) == kind(&original));
            let Some(bag) = dropped.filter(|_| holds_all) else {
                let held = held.map(|entries| short_custody(&custody(&CharacterInventory { entries, ..Default::default() })));
                candidates.push(format!("corpse={} contents={held:?}", entry.appearance_id));
                continue;
            };
            // A bag inside a corpse opens only after it is taken out.
            let carried: Vec<_> = client.inventory().ok_or("inventory absent beside the corpse")?.entries.iter().map(|item| item.handle).collect();
            let taken = client.move_item(&items::ItemMoveIntent { source: bag.handle, destination: items::ItemMoveDestination::MainBackpack }).await?;
            if taken.outcome != items::ItemMoveOutcome::Moved { return Err(format!("lost bag was not taken from the corpse: {taken:?} bag={bag:?} own_position={:?} corpse_position={encounter:?} carried={:?}", client.world_spatial().actor_position, client.inventory()).into()); }
            let arrived = |item: &items::ItemEntry| item.item_definition_ref == bag.item_definition_ref && !carried.contains(&item.handle);
            let recovered = wait_inventory(&mut client, |view| view.entries.iter().any(arrived), "lost bag did not reach the inventory").await?;
            let bag = *recovered.entries.iter().find(|item| arrived(item)).ok_or("recovered bag disappeared")?;
            let entries = opened_container(&mut client, bag.handle).await?.ok_or("lost bag native open refused")?;
            let observed = custody(&CharacterInventory { entries: entries.clone(), ..Default::default() });
            if observed == expected {
                own_bag = Some(entries);
                break;
            }
            evidence(&format!("E2EF6_GROUND C20b bag={bag:?} holds={observed:?} expected={expected:?}"));
            candidates.push(format!("corpse={} bag={} holds={:?}", entry.appearance_id, bag.appearance_id, short_custody(&observed)));
        }
        let entries = own_bag.ok_or_else(|| {
            let lost: Vec<_> = lost.iter().map(|(slot, item)| (item.appearance_id, item.count.get(), *slot)).collect();
            format!(
                "dropped backpack did not retain exact earned contents: no corpse on the death tile {encounter:?} holds all lost items and a backpack with them; (client id, count, slot): expected={:?} before_encounter={:?} lost={lost:?} observed={candidates:?}",
                short_custody(&expected),
                short_custody(&baseline),
            )
        })?;
        row.pass("ground-original-bag-contents", &entries);
        Ok(())
    }.await;
    let cleanup = return_and_release(&mut client, slot, world).await;
    result.and(cleanup)
}

// Consumption is a death outcome, not an NPC command acknowledgement.
const BLESSING_DEATH: &[&str] = &[
    "adventurer-earned-prerequisites",
    "adventurer-pvp-keeps-xp-blessings-custody",
    "adventurer-relog",
    "regular-and-twist-purchased",
    "duplicate-purchase-refused",
    "pve-consumes-regular-keeps-twist",
    "pve-relog",
    "twist-pvp-consumes-only-twist",
    "twist-relog",
];
const BLESSING_SERVICES: &[&str] = &[
    "adventurer-earned-prerequisites",
    "adventurer-pvp-keeps-xp-blessings-custody",
    "adventurer-relog",
    "decline-and-unquoted-confirmation-unchanged",
    "seven-blessings-purchased",
    "duplicate-purchases-refused",
    "purchases-relog",
    "henricus-complete-set",
    "henricus-duplicate-refused",
    "henricus-partial-refused",
    "henricus-relog",
];
const INQUISITION: &str = "oteryn:quest.the_inquisition_quest";
const INQUISITION_QUESTLINE: &str =
    "oteryn:quest-progress/quest/u8_2/the_inquisition_quest/questline";
const WISDOM: (&str, &str, &str) = (
    "oteryn:npc.eremo",
    "The Wisdom of Solitude",
    "oteryn:blessing.the_wisdom_of_solitude",
);
const TWIST: (&str, &str, &str) = (
    "oteryn:npc.quentin",
    "Twist of Fate",
    "oteryn:blessing.twist_of_fate",
);
/// Pydar sells this blessing, and only to a player whom Kawill has prepared.
const PHOENIX: (&str, &str, &str) = (
    "oteryn:npc.pydar",
    "The Spark of the Phoenix",
    "oteryn:blessing.the_spark_of_the_phoenix",
);
const PILGRIMAGE: &[(&str, &str, &str)] = &[
    (
        "oteryn:npc.norf",
        "The Spiritual Shielding",
        "oteryn:blessing.the_spiritual_shielding",
    ),
    (
        "oteryn:npc.humphrey",
        "The Embrace of Tibia",
        "oteryn:blessing.the_embrace_of_tibia",
    ),
    (
        "oteryn:npc.edala",
        "The Fire of the Suns",
        "oteryn:blessing.the_fire_of_the_suns",
    ),
    PHOENIX,
    WISDOM,
    (
        "oteryn:npc.kais",
        "Blood of the Mountain",
        "oteryn:blessing.blood_of_the_mountain",
    ),
    (
        "oteryn:npc.nomad",
        "Heart of the Mountain",
        "oteryn:blessing.heart_of_the_mountain",
    ),
];

fn blessing_price(level: u32, key: &str) -> u64 {
    let level = u64::from(level);
    if key == TWIST.2 {
        2_000 + 200 * level.saturating_sub(30).min(240)
    } else if matches!(
        key,
        "oteryn:blessing.blood_of_the_mountain" | "oteryn:blessing.heart_of_the_mountain"
    ) {
        2_600 + 260 * level.saturating_sub(30).min(90) + 100 * level.saturating_sub(120)
    } else {
        2_000 + 200 * level.saturating_sub(30).min(90) + 75 * level.saturating_sub(120)
    }
}

async fn blessing_offer(
    client: &mut DevClientSession,
    service: (&str, &str, &str),
) -> TestResult<String> {
    if service == WISDOM {
        let price = blessing_price(progress(client).await?.1, service.2);
        Ok(format!(
            "Would you like to receive that protection for a sacrifice of {price} gold, child?"
        ))
    } else {
        Ok(format!(
            "Do you want to buy {} at the price for your current level?",
            service.1
        ))
    }
}

fn held_with(held: &[String], keys: &[&str]) -> Vec<String> {
    held.iter()
        .map(String::as_str)
        .chain(keys.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Kawill's part of the Phoenix blessing. It is free and gives no blessing yet.
async fn prepare_phoenix(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let npc = approach_service(client, slot, world, npcs, "oteryn:npc.kawill").await?;
    let held = blessings(client).await?;
    let owned = holdings(client).await?;
    purchase_service(
        client,
        world,
        npc,
        "hi",
        PHOENIX.1,
        "Do you want me to prepare you to receive the Spark of the Phoenix from Pydar?",
        "You are prepared. Ask Pydar for the Spark of the Phoenix.",
    )
    .await?;
    let after = blessings(client).await?;
    if after != held {
        return Err(format!("Phoenix preparation changed blessings: {held:?}->{after:?}").into());
    }
    unchanged_holdings(client, &owned, "Phoenix preparation was not free").await
}

async fn buy_blessing(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
    service: (&str, &str, &str),
) -> TestResult {
    let before = blessings(client).await?;
    if before.iter().any(|key| key == service.2) {
        return Err(format!(
            "blessing purchase prerequisite: {} already held: {before:?}",
            service.2
        )
        .into());
    }
    // Hunting can cross a price boundary. Reprice after each earned level, rather
    // than assuming a fee computed before real combat is still current.
    loop {
        let (_, level) = progress(client).await?;
        earn_death_prerequisites(
            client,
            slot,
            world,
            spawns,
            level,
            blessing_price(level, service.2),
        )
        .await?;
        if progress(client).await?.1 == level {
            break;
        }
    }
    if service == PHOENIX {
        prepare_phoenix(client, slot, world, npcs).await?;
    }
    let npc = approach_service(client, slot, world, npcs, service.0).await?;
    greet_service(client, world, npc, "hi").await?;
    let quote = blessing_offer(client, service).await?;
    let price = blessing_price(progress(client).await?.1, service.2);
    let gold = total_gold(client).await?;
    let (offer, lines) = service_confirm(client, npc, service.1).await?;
    if offer != [quote] {
        return Err(format!("blessing quote unavailable for {}: {offer:?}", service.2).into());
    }
    if lines != ["You have received the blessing."] {
        return Err(format!(
            "blessing player prerequisite/purchase blocked: {} server={lines:?}",
            service.2
        )
        .into());
    }
    let expected = held_with(&before, &[service.2]);
    let after = blessings(client).await?;
    if after != expected {
        return Err(format!(
            "purchase {} ownership differs: expected={expected:?} observed={after:?}",
            service.2
        )
        .into());
    }
    let left = total_gold(client).await?;
    if gold.checked_sub(left) != Some(price) {
        return Err(format!(
            "purchase {} charged {gold}->{left}, expected {price}",
            service.2
        )
        .into());
    }
    Ok(())
}

async fn duplicate_blessing(
    client: &mut DevClientSession,
    slot: Slot<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    service: (&str, &str, &str),
) -> TestResult {
    let npc = approach_service(client, slot, world, npcs, service.0).await?;
    let held = blessings(client).await?;
    let owned = holdings(client).await?;
    greet_service(client, world, npc, "hi").await?;
    let (_, lines) = service_confirm(client, npc, service.1).await?;
    if lines != ["You already have this blessing."] || blessings(client).await? != held {
        return Err(format!(
            "duplicate {} was not refused unchanged: {lines:?}",
            service.2
        )
        .into());
    }
    unchanged_holdings(client, &owned, "duplicate purchase changed holdings").await
}

async fn saved_blessings(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    index: usize,
    tag: u8,
    expected: &[String],
    build: (u64, u32),
) -> TestResult {
    let owned = custody(
        client
            .inventory()
            .ok_or("fresh blessing admission inventory absent")?,
    );
    let previous = client.join_snapshot().game_session_id;
    logout(client).await?;
    *client = connect_character(clients, tag, index).await?;
    let observed = blessings(client).await?;
    let saved = progress(client).await?;
    if client.join_snapshot().game_session_id == previous || observed != expected || saved != build
    {
        return Err(format!("fresh admission blessing/build mismatch: expected={expected:?}/{build:?} observed={observed:?}/{saved:?}").into());
    }
    wait_inventory(
        client,
        |view| custody(view) == owned,
        &format!("blessing fresh admission custody differs; expected={owned:?}"),
    )
    .await?;
    Ok(())
}

/// Wait until the inventory shows exactly what the latest death took. The inventory frame can
/// follow the respawn, so a view read right after the death can still hold the lost items. With
/// one blessing the loss is drawn per item, so the server's own death report names it: a lost
/// backpack takes its contents and leaves an empty plain bag, and nothing else may change.
async fn settled_death_loss(
    client: &mut DevClientSession,
    carried: &CharacterInventory,
) -> TestResult {
    use oteryn_protocol_oteryn::death_protection as wire;
    let selected = client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_DEATH_OUTCOME_V1);
    if !selected {
        return Err("death loss needs the native death outcome capability".into());
    }
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_DEATH_AND_BLESSINGS_V1,
            wire::COMMAND_TYPE_DEATH_REPORT_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("death report refused: {reply:?}").into());
    }
    let (_, outcome) = wire::DeathReportReply::decode_with_outcome(&reply.payload)
        .ok_or("death report is malformed")?;
    let lost = outcome.ok_or("death report is absent after a death")?.items;
    let index = provisioning::item_index()?;
    let mut worn = CharacterInventory {
        equipment: carried.equipment.clone(),
        ..Default::default()
    };
    for item in lost.iter().filter(|item| !item.backpack) {
        let id = character_prep::item_id(&item.item_type)?;
        let reference = provisioning::item_reference(&index, id)?;
        let at = worn
            .equipment
            .iter()
            .position(|entry| {
                entry.item.item_definition_ref == reference
                    && entry.item.count.get() == u32::from(item.count)
            })
            .ok_or_else(|| format!("the death took an item that was not worn: {item:?}"))?;
        worn.equipment.remove(at);
    }
    let bag_lost = lost.iter().any(|item| item.backpack);
    let replacement = client_row_c20b::replacement_bag()?;
    let kept = custody(&CharacterInventory {
        main_backpack: carried.main_backpack,
        entries: carried.entries.clone(),
        ..Default::default()
    });
    let worn = custody(&worn);
    wait_inventory(
        client,
        |view| {
            let bags = CharacterInventory {
                main_backpack: view.main_backpack,
                entries: view.entries.clone(),
                ..Default::default()
            };
            let equipment = CharacterInventory {
                equipment: view.equipment.clone(),
                ..Default::default()
            };
            let bags_settled = if bag_lost {
                view.entries.is_empty()
                    && view
                        .main_backpack
                        .is_some_and(|bag| bag.item_definition_ref == replacement)
            } else {
                custody(&bags) == kept
            };
            bags_settled && custody(&equipment) == worn
        },
        &format!("death custody differs from the death report; lost={lost:?} carried={carried:?}"),
    )
    .await?;
    Ok(())
}

// Find an ordinary walkable PvP site away from every authored creature spawn.
// Actual visibility and ATTACK results still decide whether it can be used.
async fn pvp_meet(
    victim: &mut DevClientSession,
    attacker: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<oteryn_dev_client::EntityRef> {
    victim.session_mut().attack_target(None).await?;
    attacker.session_mut().attack_target(None).await?;
    let path = route(world, tile(victim.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && spawns.sources.iter().all(|source| {
                source.floor != at.floor
                    || source
                        .points
                        .iter()
                        .all(|point| at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) > 10)
            })
    })
    .ok_or("PvP player route blocked: no reachable non-PZ tile clear of creature spawns")?;
    walk(victim, world, &path).await?;
    let target = tile(victim.world_spatial().actor_position)?;
    // An earlier row's killer stays in the World until its kill lock ends.
    let occupied = victim
        .world_entities()
        .ok_or("PvP site visibility absent")?
        .others()
        .map(|entry| tile(entry.position))
        .collect::<TestResult<Vec<_>>>()?;
    let path = route(
        world,
        tile(attacker.world_spatial().actor_position)?,
        |at| {
            at.floor == target.floor
                && at.x.abs_diff(target.x) + at.y.abs_diff(target.y) == 1
                && !occupied.contains(&at)
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
    )
    .ok_or("PvP player route blocked: no adjacent non-PZ attacker tile")?;
    walk(attacker, world, &path).await?;
    let identity = *victim
        .world_entities()
        .ok_or("victim visibility absent")?
        .own_identity();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        attacker.service_liveness(Duration::from_millis(50)).await?;
        if let Some(entity) = attacker
            .world_entities()
            .and_then(|view| view.iter().find(|entry| entry.entity.identity == identity))
        {
            return Ok(entity.entity);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("PvP victim not observed in attacker visibility".into());
        }
    }
}

/// Names the step whose command failed. The error stays as it came, so its cause is kept.
fn named_step<T, E: std::fmt::Display>(step: &str, result: Result<T, E>) -> Result<T, E> {
    if let Err(error) = &result {
        evidence(&format!(
            "E2EF6_OBSERVATION pvp-death step={step} error={error}"
        ));
    }
    result
}

async fn observed_pvp_death(
    victim: &mut DevClientSession,
    attacker: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<((u64, u32), (u64, u32))> {
    use oteryn_protocol_oteryn::attack;
    let target = named_step("meet", pvp_meet(victim, attacker, world, spawns).await)?;
    let view = attacker
        .world_entities()
        .ok_or("PvP attacker visibility missing")?;
    let source = view
        .iter()
        .find(|entry| entry.entity.identity == *view.own_identity())
        .ok_or("PvP own attacker actor absent")?
        .entity;
    let before = named_step("victim-progress", progress(victim).await)?;
    let history = named_step("victim-deaths", deaths(victim).await)?;
    let home = world
        .base()
        .subareas
        .default_town
        .and_then(|id| world.base().subareas.town(id))
        .and_then(|town| town.temple)
        .ok_or("PvP default temple missing")?;
    let basis = spatial_basis::current(victim)?;
    let temple = ActorPosition {
        x: i32::from(home.x),
        y: i32::from(home.y),
        floor: basis.floor(home.floor),
    };
    if victim.world_spatial().actor_position == temple {
        return Err("PvP encounter is at temple".into());
    }
    let hp = victim
        .actor_vitals()
        .ok_or("PvP initial vitals missing")?
        .health;
    victim.take_events();
    named_step("fight-modes", attack_unmarked_players(attacker).await)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut damaged = false;
    let mut player_hit = false;
    let mut lowest = hp;
    // A player selects the target once; the swings follow without another command. The target is
    // selected again only to survive a lost selection.
    let mut attack = named_step(
        "first-attack",
        attacker.session_mut().attack_target(Some(&target)).await,
    )?;
    let mut selected = tokio::time::Instant::now();
    loop {
        verdict::Harness::global().bounded_wait(deadline, "pvp-death");
        if selected.elapsed() >= Duration::from_secs(5) {
            attack = named_step(
                &format!("repeated-attack lowest={lowest}/{hp}"),
                attacker.session_mut().attack_target(Some(&target)).await,
            )?;
            selected = tokio::time::Instant::now();
        }
        victim.service_liveness(Duration::from_millis(50)).await?;
        attacker.service_liveness(Duration::from_millis(50)).await?;
        if victim.world_entities().is_some_and(|view| {
            view.others()
                .any(|entry| entry.kind == oteryn_dev_client::EntityKind::Creature)
        }) {
            return Err("PvP outcome contaminated: creature entered victim visibility".into());
        }
        for event in victim.take_events() {
            match event {
                SessionEvent::ActorVitals(delta) => {
                    damaged |= attack.status == CommandStatus::Accepted
                        && attack.disposition == attack::AttackIntentDisposition::Ok
                        && delta.value.health < hp;
                    lowest = lowest.min(delta.value.health);
                }
                SessionEvent::Presentation(delta) => {
                    use oteryn_protocol_oteryn::presentation::{
                        PresentationEventKind, PresentationValueKind,
                    };
                    for event in delta.value {
                        if let PresentationEventKind::ValueText {
                            kind: PresentationValueKind::DamageReceived,
                            target: damaged_actor,
                            attacker: dealer,
                            primary,
                            ..
                        } = event.kind
                            && damaged_actor == target
                            && primary.value > 0
                        {
                            if dealer != Some(source) {
                                return Err(format!(
                                    "PvP death contaminated by another damage source: {dealer:?}"
                                )
                                .into());
                            }
                            player_hit = true;
                        }
                    }
                }
                _ => {}
            }
        }
        attacker.take_events();
        if damaged
            && player_hit
            && victim.world_spatial().actor_position == temple
            && victim
                .actor_vitals()
                .is_some_and(|v| v.health > 0 && v.health == v.max_health)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("PvP player prerequisite/encounter blocked: required both level>=8, Open policy, legal damage and lethal hit; incoming_damage={damaged} matching_player_damage_frame={player_hit} hp={hp} lowest={lowest} last={attack:?} victim_build={before:?}").into());
        }
    }
    named_step(
        "clear-attack",
        attacker.session_mut().attack_target(None).await,
    )?;
    let latest = named_step("victim-deaths-after", deaths(victim).await)?;
    if latest.first() == history.first()
        || latest
            .first()
            .is_none_or(|(_, cause)| !cause.starts_with(&format!("Died at Level {} by ", before.1)))
    {
        return Err(format!(
            "PvP respawn lacks new matching native history: before={history:?} after={latest:?}"
        )
        .into());
    }
    let after = named_step("victim-progress-after", progress(victim).await)?;
    Ok((before, after))
}

/// The kill locks its killer in the World for 15 minutes (`pvp/skull.rs` `KILL_BLOCK_US`), so
/// this killer is left behind; no other row uses it.
async fn leave_killer(mut client: DevClientSession) -> TestResult {
    client.session_mut().attack_target(None).await?;
    Ok(())
}

async fn adventurer_journey(
    row: &mut Row,
    slot: Slot<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
    tag: u8,
) -> TestResult {
    let clients = slot.clients;
    let mut victim = connect_character(clients, tag, 0).await?;
    let result: TestResult = async {
        earn_death_prerequisites(&mut victim, slot, world, spawns, 8, 0).await?;
        if !blessings(&mut victim).await?.iter().any(|key| key == WISDOM.2) {
            buy_blessing(&mut victim, slot, world, spawns, npcs, WISDOM).await?;
        }
        let build = progress(&mut victim).await?;
        if !(8..=20).contains(&build.1) {
            return Err(format!("Adventurer player prerequisite blocked: earned victim level={} outside 8..20; previous level>=21 or aggression cannot be reset by a player", build.1).into());
        }
        return_to_town(&mut victim, slot, world).await?;
        let held = blessings(&mut victim).await?;
        let owned = custody(victim.inventory().ok_or("Adventurer inventory missing")?);
        let mut attacker = connect_world(clients, tag + 1).await?;
        let mut earning_cancelled = false;
        let fight: TestResult = async {
            {
                let attacker_slot = Slot { index: 1, ..slot };
                let earning = earn_death_prerequisites(&mut attacker, attacker_slot, world, spawns, 8, 0);
                tokio::pin!(earning);
                loop {
                    match tokio::time::timeout(Duration::from_millis(100), earning.as_mut()).await {
                        Ok(result) => { result?; break; }
                        Err(_) => {
                            if let Err(error) = victim.service_liveness(Duration::from_millis(1)).await {
                                earning_cancelled = true;
                                return Err(error.into());
                            }
                            victim.take_events();
                        }
                    }
                }
            }
            row.pass("adventurer-earned-prerequisites", (build, progress(&mut attacker).await?, &held));
            let (before, after) = observed_pvp_death(&mut victim, &mut attacker, world, spawns).await?;
            if before != build || after != build || blessings(&mut victim).await? != held {
                return Err(format!("Adventurer protection not observed: before={before:?} after={after:?} expected={build:?}; requires Open policy, never reached 21 and no forfeiture/skull").into());
            }
            wait_inventory(&mut victim, |view| custody(view) == owned, "Adventurer death changed custody").await?;
            row.pass("adventurer-pvp-keeps-xp-blessings-custody", (after, &held, &owned));
            saved_blessings(&mut victim, clients, 0, tag + 2, &held, after).await?;
            wait_inventory(&mut victim, |view| custody(view) == owned, "Adventurer relog changed custody").await?;
            row.pass("adventurer-relog", (&held, &owned));
            Ok(())
        }.await;
        if earning_cancelled {
            // The observer error dropped a pending attacker exchange. Close its
            // connection without sending cleanup on an uncertain reply/frame.
            drop(attacker);
            return fight;
        }
        let cleanup = leave_killer(attacker).await;
        fight.and(cleanup)
    }.await;
    let cleanup = return_and_release(&mut victim, slot, world).await;
    result.and(cleanup)
}

async fn blessing_death(
    row: &mut Row,
    adventurers: &SeamClients<'_>,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let adventurer = Slot {
        clients: adventurers,
        index: 0,
        row: "C20c",
    };
    adventurer_journey(row, adventurer, world, spawns, npcs, 0xa0).await?;
    let slot = Slot::shared(clients, "C20c");
    let mut client = connect_world(clients, 0xa3).await?;
    let result: TestResult = async {
        // Level 21 permanently excludes Adventurer, so the Twist case cannot
        // accidentally PASS by observing KeepAll from the low-level exemption.
        earn_death_prerequisites(&mut client, slot, world, spawns, 21, 0).await?;
        if !blessings(&mut client).await?.is_empty() {
            observed_death(&mut client, slot, world, spawns).await?;
            if blessings(&mut client).await? != [TWIST.2] && !blessings(&mut client).await?.is_empty() {
                return Err("blessing baseline prerequisite: PvE did not clear regular ownership".into());
            }
        }
        buy_blessing(&mut client, slot, world, spawns, npcs, WISDOM).await?;
        buy_blessing(&mut client, slot, world, spawns, npcs, TWIST).await?;
        let both = held_with(&[], &[WISDOM.2, TWIST.2]);
        if blessings(&mut client).await? != both { return Err("regular/Twist ownership baseline differs".into()); }
        row.pass("regular-and-twist-purchased", &both);
        duplicate_blessing(&mut client, slot, world, npcs, TWIST).await?;
        row.pass("duplicate-purchase-refused", blessings(&mut client).await?);
        let (_, _, after, carried) =
            observed_death_carrying(&mut client, slot, world, spawns).await?;
        let twist = vec![TWIST.2.to_owned()];
        if blessings(&mut client).await? != twist { return Err("PvE must consume regular blessing and retain Twist".into()); }
        row.pass("pve-consumes-regular-keeps-twist", &twist);
        settled_death_loss(&mut client, &carried).await?;
        saved_blessings(&mut client, clients, 1, 0xa4, &twist, after).await?;
        row.pass("pve-relog", (&twist, after));
        buy_blessing(&mut client, slot, world, spawns, npcs, WISDOM).await?;
        return_to_town(&mut client, slot, world).await?;
        let mut attacker = connect_character(clients, 0xa5, 0).await?;
        let fight: TestResult = async {
            earn_death_prerequisites(&mut attacker, Slot { index: 0, ..slot }, world, spawns, 8, 0).await?;
            let (prior, _, _) = client_row_c20c::read_protection(&mut client).await?;
            let prior = prior.0.ok_or("Twist PvP prerequisite has no preceding PvE death receipt")?;
            let carried = client.inventory().ok_or("Twist PvP inventory missing")?.clone();
            let (before, after) = observed_pvp_death(&mut client, &mut attacker, world, spawns).await?;
            let regular = vec![WISDOM.2.to_owned()];
            if after.0 >= before.0 || blessings(&mut client).await? != regular {
                return Err(format!("Twist PvP must lose XP, consume only Twist and retain Wisdom: before={before:?} after={after:?}").into());
            }
            let (protection, _, _) = client_row_c20c::read_protection(&mut client).await?;
            let receipt = protection.0.as_ref().ok_or("Twist PvP protection receipt missing")?;
            if receipt.occurrence == prior.occurrence || receipt.consumed != [TWIST.2] {
                return Err(format!("Twist PvP did not produce a new Twist-only receipt: {receipt:?}").into());
            }
            row.pass("twist-pvp-consumes-only-twist", (&regular, before, after));
            settled_death_loss(&mut client, &carried).await?;
            saved_blessings(&mut client, clients, 1, 0xa6, &regular, after).await?;
            let (fresh, result, frame) = client_row_c20c::read_protection(&mut client).await?;
            if fresh != protection {
                return Err("fresh admission did not retain the exact Twist PvP protection receipt".into());
            }
            row.pass("twist-relog", (&regular, after));
            client_row_c20c::capture(&client, &result, &frame, TWIST.2)?;
            Ok(())
        }.await;
        let cleanup = leave_killer(attacker).await;
        fight.and(cleanup)
    }.await;
    let cleanup = return_and_release(&mut client, slot, world).await;
    result.and(cleanup)
}

async fn blessing_services(
    row: &mut Row,
    adventurers: &SeamClients<'_>,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let adventurer = Slot {
        clients: adventurers,
        index: 0,
        row: "P16",
    };
    adventurer_journey(row, adventurer, world, spawns, npcs, 0xb0).await?;
    let slot = Slot::shared(clients, "P16");
    let mut client = connect_world(clients, 0xb3).await?;
    let result: TestResult = async {
        // A real PvE death clears previous regular ownership; never delete it in SQL.
        if !blessings(&mut client).await?.is_empty() { observed_death(&mut client, slot, world, spawns).await?; }
        let baseline = blessings(&mut client).await?;
        if baseline.iter().any(|key| key != TWIST.2) { return Err(format!("purchase baseline still has regular blessings: {baseline:?}").into()); }
        let npc = approach_service(&mut client, slot, world, npcs, WISDOM.0).await?;
        let owned = holdings(&mut client).await?;
        greet_service(&mut client, world, npc, "hi").await?;
        let expected_quote = blessing_offer(&mut client, WISDOM).await?;
        let quote = service_talk(&mut client, npc, WISDOM.1).await?;
        if quote != [expected_quote] { return Err(format!("blessing quote unavailable: {quote:?}").into()); }
        for text in ["no", "yes"] {
            let lines = service_answer(&mut client, npc, text).await?.unwrap_or_default();
            if lines.iter().any(|line| line == "You have received the blessing.") || blessings(&mut client).await? != baseline {
                return Err(format!("declined/unquoted blessing confirmation changed ownership: {text} {lines:?}").into());
            }
            unchanged_holdings(&mut client, &owned, "decline/unquoted confirmation changed holdings").await?;
        }
        row.pass("decline-and-unquoted-confirmation-unchanged", &baseline);
        for service in PILGRIMAGE.iter().copied().chain(std::iter::once(TWIST)) {
            buy_blessing(&mut client, slot, world, spawns, npcs, service).await?;
            duplicate_blessing(&mut client, slot, world, npcs, service).await?;
        }
        let expected = held_with(&[], &PILGRIMAGE.iter().map(|service| service.2).chain(std::iter::once(TWIST.2)).collect::<Vec<_>>());
        if blessings(&mut client).await? != expected { return Err("seven regular/enhanced blessings plus Twist not observed".into()); }
        row.pass("seven-blessings-purchased", &expected);
        row.pass("duplicate-purchases-refused", &expected);
        let build = progress(&mut client).await?;
        saved_blessings(&mut client, clients, 1, 0xb4, &expected, build).await?;
        row.pass("purchases-relog", (&expected, build));
        observed_death(&mut client, slot, world, spawns).await?;
        let before = blessings(&mut client).await?;
        if before != [TWIST.2] { return Err(format!("Henricus prerequisite: PvE did not clear regular ownership: {before:?}").into()); }
        // Henricus serves only a character that finished The Inquisition, a long quest that is
        // proved elsewhere: its completion is a declared fixture.
        character_prep::declare_seeded(
            "P16",
            "inquisition-questline=25",
            "the row proves the Henricus service, not the quest that unlocks it",
        );
        logout(&mut client).await?;
        character_prep::seed_quest_track(clients, 1, INQUISITION, INQUISITION_QUESTLINE, 25).await?;
        client = connect_world(clients, 0xb7).await?;
        // He charges the five regular prices plus 10%.
        loop {
            let (_, level) = progress(&mut client).await?;
            let fee = blessing_price(level, WISDOM.2) * 5 * 11 / 10;
            earn_death_prerequisites(&mut client, slot, world, spawns, level, fee).await?;
            if progress(&mut client).await?.1 == level { break; }
        }
        let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.henricus").await?;
        purchase_service(&mut client, world, npc, "hi", "blessings",
            "Do you want all five regular blessings at your current level price plus 10%? You must have completed The Inquisition Quest and hold none of these blessings.",
            "You have received the blessings of the Inquisition.").await
            .map_err(|error| format!("Henricus player prerequisite/purchase blocked: requires Inquisition questline=25; {error}"))?;
        let five = held_with(&before, &PILGRIMAGE[..5].iter().map(|service| service.2).collect::<Vec<_>>());
        if blessings(&mut client).await? != five { return Err("Henricus did not grant exactly five regular blessings".into()); }
        row.pass("henricus-complete-set", &five);
        let owned = holdings(&mut client).await?;
        let (_, lines) = service_confirm(&mut client, npc, "blessings").await?;
        if lines != ["You already have all five regular blessings."] || blessings(&mut client).await? != five { return Err(format!("Henricus duplicate not refused unchanged: {lines:?}").into()); }
        unchanged_holdings(&mut client, &owned, "Henricus duplicate charged money").await?;
        row.pass("henricus-duplicate-refused", lines);
        let build = progress(&mut client).await?;
        saved_blessings(&mut client, clients, 1, 0xb5, &five, build).await?;
        row.pass("henricus-relog", (&five, build));
        observed_death(&mut client, slot, world, spawns).await?;
        buy_blessing(&mut client, slot, world, spawns, npcs, WISDOM).await?;
        let partial = blessings(&mut client).await?;
        let npc = approach_service(&mut client, slot, world, npcs, "oteryn:npc.henricus").await?;
        let owned = holdings(&mut client).await?;
        greet_service(&mut client, world, npc, "hi").await?;
        let (_, lines) = service_confirm(&mut client, npc, "blessings").await?;
        if lines != ["You already have a regular blessing. I can only provide the complete set."] || blessings(&mut client).await? != partial { return Err(format!("Henricus partial set not refused unchanged: {lines:?}").into()); }
        unchanged_holdings(&mut client, &owned, "Henricus partial-set refusal charged money").await?;
        row.pass("henricus-partial-refused", lines);
        let build = progress(&mut client).await?;
        saved_blessings(&mut client, clients, 1, 0xb6, &partial, build).await?;
        Ok(())
    }.await;
    let cleanup = return_and_release(&mut client, slot, world).await;
    result.and(cleanup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn blessing_price_checks_boundaries_and_twist_cap() {
        for (level, regular, enhanced, twist) in [
            (1, 2000, 2600, 2000),
            (30, 2000, 2600, 2000),
            (31, 2200, 2860, 2200),
            (119, 19800, 25740, 19800),
            (120, 20000, 26000, 20000),
            (121, 20075, 26100, 20200),
            (270, 31250, 41000, 50000),
            (271, 31325, 41100, 50000),
        ] {
            assert_eq!(blessing_price(level, WISDOM.2), regular);
            assert_eq!(blessing_price(level, PILGRIMAGE[5].2), enhanced);
            assert_eq!(blessing_price(level, TWIST.2), twist);
        }
    }

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn blessing_union_preserves_keys_and_compares_order_independently() {
        let held = vec![TWIST.2.to_owned()];
        let both = held_with(&held, &[WISDOM.2, TWIST.2]);
        assert_eq!(both, [WISDOM.2, TWIST.2]);
        assert_eq!(held, [TWIST.2]);
        assert_eq!(held_with(&both, &[]), both);
        assert!(held_with(&[], &[]).is_empty());
    }

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn native_blessing_and_death_frames_fail_closed() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::{
            DeathDetails, StoreSummary, TabExtension, TabView,
        };
        let frame = TabView::StoreSummary(StoreSummary {
            blessings: vec!["oteryn:blessing.the_wisdom_of_solitude".into()],
            permanent_prey_slots: 0,
            prey_wildcards: 0,
            hirelings: 0,
        })
        .encode()
        .map_err(|error| format!("summary encode: {error:?}"))?;
        assert_eq!(
            blessing_frame(&frame)?,
            ["oteryn:blessing.the_wisdom_of_solitude"]
        );
        for length in 0..frame.len() {
            assert!(blessing_frame(&frame[..length]).is_err());
        }
        assert!(blessing_frame(&[6, 2, 1, b'a', 1, b'a', 0, 0, 0]).is_err());
        assert!(blessing_frame(&[6, 1, 1, 255, 0, 0, 0]).is_err());
        let deaths = vec![(1234, "Died at Level 20".into())];
        let frame = TabView::RecentDeaths(deaths.clone())
            .encode()
            .map_err(|error| format!("history encode: {error:?}"))?;
        assert_eq!(death_frame(&frame, false)?, deaths);
        for length in 0..frame.len() {
            assert!(death_frame(&frame[..length], false).is_err());
        }
        let mut trailing = frame;
        trailing.push(0);
        assert!(death_frame(&trailing, false).is_err());
        assert_eq!(death_frame(&[2, 0, 0], false)?, []);
        assert!(death_frame(&[2, 51, 0], false).is_err());
        let detailed = TabView::RecentDeaths(deaths.clone())
            .encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![DeathDetails {
                    level: 20,
                    killer: "a rat".into(),
                    most_damage: "a rat".into(),
                    unjustified: false,
                }]),
            })
            .map_err(|error| format!("detailed history encode: {error:?}"))?;
        assert_eq!(death_frame(&detailed, true)?, deaths);
        assert!(death_frame(&detailed, false).is_err());
        for length in 0..detailed.len() {
            assert!(death_frame(&detailed[..length], true).is_err());
        }
        Ok(())
    }

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn death_projection_checks_reductions_floor_cap_and_delevelling() -> TestResult {
        assert_eq!(expected_death_progress((4200, 8), 0, false)?, (2000, 6));
        assert_eq!(expected_death_progress((4200, 8), 1, false)?, (2176, 6));
        assert_eq!(expected_death_progress((4200, 8), 0, true)?, (2660, 7));
        assert_eq!(expected_death_progress((99, 1), 0, false)?, (0, 1));
        assert_eq!(expected_death_progress((100, 2), 7, true)?, (86, 1));
        assert!(expected_death_progress((4200, 9), 0, false).is_err());
        assert!(expected_death_progress((4200, 8), 8, false).is_err());
        Ok(())
    }

    #[test]
    #[allow(
        dead_code,
        reason = "Function-local mount requires the isolated helper unit-test harness."
    )]
    fn progression_requires_exact_current_stats_layout() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::{
            CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1, GeneralStats, MovementSpeed, TabView,
        };
        let payload = TabView::GeneralStats(GeneralStats {
            experience: 4200,
            level: 8,
            last_vitals: Some((150, 30)),
            ..Default::default()
        })
        .encode()
        .map_err(|error| format!("stats encode: {error:?}"))?;
        let mut reply = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        };
        let stats = stats_frame(&reply, &[])?;
        assert_eq!((stats.experience, stats.level), (4200, 8));
        let mut truncated = reply.clone();
        truncated.payload.pop();
        assert!(stats_frame(&truncated, &[]).is_err());
        let speed = [CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1];
        assert!(stats_frame(&reply, &speed).is_err());
        MovementSpeed::encode_suffix(
            Some(MovementSpeed {
                current: 220,
                base: 220,
            }),
            &mut reply.payload,
        );
        assert!(stats_frame(&reply, &[]).is_err());
        assert_eq!(stats_frame(&reply, &speed)?, stats);
        reply.payload[0] = 2;
        assert!(stats_frame(&reply, &speed).is_err());
        reply.payload[0] = 1;
        reply.payload[33] = 2;
        assert!(stats_frame(&reply, &speed).is_err());
        reply.payload[33] = 1;
        reply.payload[9..13].fill(0);
        assert!(stats_frame(&reply, &speed).is_err());
        Ok(())
    }

    #[test]
    #[allow(
        dead_code,
        reason = "The required function-local mount is not discoverable by libtest; run this exact helper/test source in the isolated unit-test harness."
    )]
    fn row_requires_every_action_and_rejects_duplicate_or_unknown_actions() {
        let mut row = Row::new("C19a", STARTER);
        assert!(!row.complete());
        for action in STARTER {
            row.pass(action, "unit observation");
        }
        assert!(row.complete());
        row.pass(STARTER[0], "duplicate");
        assert!(!row.complete());
        let mut unknown = Row::new("C19a", STARTER);
        unknown.pass("unregistered", ());
        for action in STARTER {
            unknown.pass(action, "unit observation");
        }
        assert!(!unknown.complete());
        assert!(!Row::new("C19a", &[]).complete());
    }
}
