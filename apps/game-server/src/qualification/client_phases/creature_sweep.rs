//! Creature sweep: every authored creature species is spawned next to the player through the node's
//! qualification `spawn` control command, fought, killed and looted by a real bot over the real wire,
//! with XP, corpse and loot checked against content.
//!
//! Select with `NODE_BOOT_E2E_ONLY=creature_sweep` (never part of the default run).
//! `OTERYN_E2E_CREATURE_BATCH=start:len` selects a slice of the key-sorted species list of
//! `content/creatures/definitions` (default `0:3`; anything else is an error).
//!
//! Spawn path: `tools/qualification/node_boot/provision.py --spawn` over `NODE_BOOT_CONTROL_SOCKET`
//! (`sudo -n python3`, as `provision.rs` runs the fixture), answered by the node's uid-0 `spawn`
//! control route (`qualification_wild_spawn.rs`, feature `qualification-spawn`).
//!
//! One shared session serves the whole sweep and restores low health using the classed build. A creature that cannot be killed within the bound
//! gets `kill FAIL cause=deadline`; the sweep releases the target and moves on.
//!
//! Rows per species: `CS.<key>.spawn|look|follow|battle_look|kill|xp|corpse|corpse_look|loot|full`.
//! `battle_look` is SKIPPED when the first blow already killed the creature.
//! `spawn` carries the node answer, or the rejected token with cause=precondition. A FAIL row makes
//! `run` return Err, which `journeys`
//! propagates with `?`, so the node-boot stage exits non-zero.
//! XP oracle: the authored `experience` through the server's own
//! `crates/gameplay/characters/src/hunting_experience.rs:13 hunting_experience` (called from
//! `crates/gameplay/durability/src/durability/party_kill_xp.rs:369`), with no prey, the observed daily boost, full
//! stamina and Premium only when `npc_sweep` is also selected (provision_stack.sh grants it to the
//! sweep Account then) for a solo level-1000 kill (`animus_mastery_experience` adds nothing without
//! mastery, `crates/gameplay/combat/src/combat/death_reward.rs:939`).
//! Loot oracle: the authored loot table. `crates/gameplay/items/src/loot_plan.rs:370 roll_entries`
//! draws each entry independently with a 95..105% chance factor (`loot_factor_percent`), so an empty
//! corpse is possible for any table and every item count lies in its entry's min..max.
use super::*;
use crate::content::creature_reward::CreatureRewardTable;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, client_ui::cyclopedia_character as panel,
};
use oteryn_protocol_oteryn::{
    attack, cyclopedia_character as character, logout::LogoutResult, target_move,
};
use std::collections::BTreeSet;

const BATCH_VARIABLE: &str = "OTERYN_E2E_CREATURE_BATCH";
const BATCH_DEFAULT: (usize, usize) = (0, 3);
const STEPS: [&str; 9] = [
    "spawn",
    "look",
    "kill",
    "xp",
    "corpse",
    "corpse_look",
    "loot",
    "follow",
    "battle_look",
];
const HUNTER_LEVEL: u32 = 1000;
const HUNTER_WEAPON: u32 = full_row_p11::WEAPON_ID;
const GROUNDS: usize = 40;
const GROUND_REACH: u16 = 400;
const SWEEP_CHARACTER: usize = 0;
/// A full stamina bar in minutes (`composed_admission/vitals.rs:191`); no hunting time passes first.
const FULL_STAMINA_MINUTES: i32 = 2520;
const VISIBLE_SECONDS: u64 = 30;
const KILL_SECONDS: u64 = 150;

/// `start:len` with plain decimal numbers and `len > 0`; `None` runs the default slice.
fn creature_batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(text) = value else {
        return Ok(BATCH_DEFAULT);
    };
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<usize>().ok())
            .flatten()
    };
    match text
        .split_once(':')
        .and_then(|(start, len)| Some((number(start)?, number(len)?)))
    {
        Some((start, len)) if len > 0 => Ok((start, len)),
        _ => Err(
            format!("invalid {BATCH_VARIABLE}={text:?}: expected start:len with len > 0").into(),
        ),
    }
}

fn batch_from_env() -> TestResult<(usize, usize)> {
    match std::env::var(BATCH_VARIABLE) {
        Ok(text) => creature_batch(Some(&text)),
        Err(std::env::VarError::NotPresent) => creature_batch(None),
        Err(error) => Err(format!("invalid {BATCH_VARIABLE}: {error}").into()),
    }
}

/// Report-safe evidence text: no whitespace and no `=`-pairs a reader could mistake for a field.
fn token(text: &str) -> String {
    text.chars()
        .take(400)
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._:-,;/".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn at(tile: TilePos) -> String {
    format!("{},{},{}", tile.x, tile.y, tile.floor)
}

#[derive(Default)]
struct Tally {
    pass: usize,
    fail: usize,
    skipped: usize,
}

/// The rows of one species; each step is emitted once.
struct Rows<'a> {
    short: &'a str,
    emitted: [bool; STEPS.len()],
    lap: std::time::Instant,
    counts: Tally,
}

impl<'a> Rows<'a> {
    fn new(short: &'a str) -> Self {
        Self {
            short,
            emitted: [false; STEPS.len()],
            lap: std::time::Instant::now(),
            counts: Tally::default(),
        }
    }

    fn emit(&mut self, step: &str, status: &str, detail: &str, cause: Option<&str>) {
        let seconds = self.lap.elapsed().as_secs_f64();
        self.lap = std::time::Instant::now();
        if let Some(index) = STEPS.iter().position(|name| *name == step) {
            self.emitted[index] = true;
        }
        match status {
            "PASS" => self.counts.pass += 1,
            "SKIPPED" => self.counts.skipped += 1,
            _ => self.counts.fail += 1,
        }
        let cause = cause.map_or_else(String::new, |cause| format!(" cause={cause}"));
        evidence(&format!(
            "e2e_all scenario=CS.{}.{step} status={status} seconds={seconds:.3} evidence={}{cause}",
            self.short,
            token(detail)
        ));
    }

    fn pass(&mut self, step: &str, detail: &str) {
        self.emit(step, "PASS", detail, None);
    }

    fn fail(&mut self, step: &str, cause: &str, detail: &str) {
        self.emit(step, "FAIL", detail, Some(cause));
    }

    /// A step that cannot run because an earlier one failed is a FAIL, never a skip.
    fn block_rest(&mut self, root: &str) {
        for (index, step) in STEPS.iter().enumerate() {
            if !self.emitted[index] {
                self.emit(step, "FAIL", &format!("blocked-by-{root}"), Some("blocked"));
            }
        }
    }

    fn finish(
        self,
        started: std::time::Instant,
        tally: &mut Tally,
        mut emit: impl FnMut(&str),
    ) -> TestResult {
        let failed = self.counts.fail > 0;
        emit(&format!(
            "creature_sweep species={} seconds={:.3} rows_pass={} rows_fail={} rows_skipped={}",
            self.short,
            started.elapsed().as_secs_f64(),
            self.counts.pass,
            self.counts.fail,
            self.counts.skipped
        ));
        tally.pass += self.counts.pass;
        tally.fail += self.counts.fail;
        tally.skipped += self.counts.skipped;
        if failed {
            return Err(format!("creature {} has FAIL rows", self.short).into());
        }
        emit(&format!(
            "e2e_all scenario=CS.{}.full status=PASS seconds={:.3} evidence=species-checks-completed",
            self.short,
            started.elapsed().as_secs_f64(),
        ));
        Ok(())
    }
}

/// A step the species journey cannot go on from.
struct Failure {
    step: &'static str,
    cause: &'static str,
    detail: String,
}

fn failure(step: &'static str, cause: &'static str, detail: impl std::fmt::Display) -> Failure {
    Failure {
        step,
        cause,
        detail: detail.to_string(),
    }
}

struct Definition {
    name: String,
    /// What LOOK shows after "You see": the name with its article.
    inspection: String,
    experience: u64,
    reward_boss: bool,
}

struct LootEntry {
    item: String,
    min: u64,
    max: u64,
}

enum LootBinding {
    /// The definition binds no loot table: the corpse is minted empty.
    None,
    Table(Vec<LootEntry>),
    Missing(String),
}

struct Species {
    short: String,
    definition: Option<Definition>,
    key: String,
    loot: LootBinding,
}

fn read_shards(directory: &Path, prefix: &str) -> TestResult<Vec<serde_json::Value>> {
    let mut files = std::fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    files.retain(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".json"))
    });
    files.sort();
    if files.is_empty() {
        return Err(format!("no {prefix}*.json shard in {}", directory.display()).into());
    }
    let mut records = Vec::new();
    for file in files {
        let mut shard: serde_json::Value = serde_json::from_slice(&std::fs::read(&file)?)?;
        match shard["records"].take() {
            serde_json::Value::Array(list) => records.extend(list),
            _ => return Err(format!("{} has no records list", file.display()).into()),
        }
    }
    Ok(records)
}

/// The authored display name of a creature key, as the client sees it on a live actor.
/// The first call parses the whole catalogue, so `journeys` makes it before any admission.
pub(super) fn display_name(key: &str) -> TestResult<&'static str> {
    static NAMES: std::sync::OnceLock<Result<BTreeMap<String, String>, String>> =
        std::sync::OnceLock::new();
    NAMES
        .get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            definitions(&root)
                .map(|found| {
                    found
                        .into_iter()
                        .map(|(key, (definition, _))| (key, definition.name))
                        .collect()
                })
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| format!("creature definitions: {error}"))?
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| format!("content:{key} has no authored display name").into())
}

/// The authored base experience of a creature key.
pub(super) fn authored_experience(key: &str) -> TestResult<u64> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    definitions(&root)?
        .get(key)
        .map(|(definition, _)| definition.experience)
        .ok_or_else(|| format!("content:{key} has no creature definition").into())
}

/// Per creature key: its definition and the loot table key it binds (`null` binds none).
fn definitions(root: &Path) -> TestResult<BTreeMap<String, (Definition, Option<String>)>> {
    let mut found = BTreeMap::new();
    for record in read_shards(&root.join("content/creatures/definitions"), "creatures-")? {
        let Some(key) = record["definition"]["identity"]["key"].as_str() else {
            continue;
        };
        let profile = &record["authoring"]["profile"];
        let Some(name) = profile["details"]["display_name"].as_str() else {
            continue;
        };
        found.insert(
            key.to_owned(),
            (
                Definition {
                    name: name.to_owned(),
                    inspection: profile["details"]["inspection"]
                        .as_str()
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(name)
                        .to_owned(),
                    experience: profile["experience"].as_u64().unwrap_or(0),
                    reward_boss: profile["details"]["system_eligibility"]["reward_boss"]
                        .as_bool()
                        .unwrap_or(false),
                },
                record["definition"]["loot"]["key"]
                    .as_str()
                    .map(str::to_owned),
            ),
        );
    }
    Ok(found)
}

fn loot_tables(root: &Path) -> TestResult<BTreeMap<String, Vec<LootEntry>>> {
    let mut found = BTreeMap::new();
    for record in read_shards(&root.join("content/loot"), "loot-")? {
        let Some(key) = record["definition"]["identity"]["key"].as_str() else {
            continue;
        };
        let entries = record["definition"]["entries"]
            .as_array()
            .ok_or_else(|| format!("loot table {key} has no entries list"))?
            .iter()
            .map(|entry| -> TestResult<LootEntry> {
                Ok(LootEntry {
                    item: entry["item"]["key"]
                        .as_str()
                        .ok_or("loot entry without an item key")?
                        .to_owned(),
                    min: entry["min_count"]
                        .as_u64()
                        .ok_or("loot entry without min_count")?,
                    max: entry["max_count"]
                        .as_u64()
                        .ok_or("loot entry without max_count")?,
                })
            })
            .collect::<TestResult<Vec<_>>>()?;
        found.insert(key.to_owned(), entries);
    }
    Ok(found)
}

/// `plan` limits its box to 160 tiles and two floors around the start, but the authored spawns can
/// lie beyond it, so this plans over the same production collision facts (`destination`) across
/// the whole map. Err carries every tile the search reached.
fn far_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Result<Vec<StepDirection>, Vec<TilePos>> {
    let mut queue = std::collections::VecDeque::from([from]);
    let mut parents = std::collections::BTreeMap::from([(from, None)]);
    while let Some(at) = queue.pop_front() {
        if goal(at) {
            let mut path = Vec::new();
            let mut cursor = at;
            while let Some(Some((previous, direction))) = parents.get(&cursor) {
                path.push(*direction);
                cursor = *previous;
            }
            path.reverse();
            return Ok(path);
        }
        for direction in [
            StepDirection::North,
            StepDirection::East,
            StepDirection::South,
            StepDirection::West,
        ] {
            let Some(next) = destination(world, at, direction) else {
                continue;
            };
            if parents.contains_key(&next) {
                continue;
            }
            parents.insert(next, Some((at, direction)));
            queue.push_back(next);
        }
    }
    Err(parents.into_keys().collect())
}

fn item_ref(
    items: &crate::content::item_ref::ItemDefinitionIndex,
    key: &str,
) -> Option<std::num::NonZeroU32> {
    let revision = items.revision(key)?;
    items.definition_ref("Item", key, revision)
}

pub(super) async fn run(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    rewards: &CreatureRewardTable,
) -> TestResult {
    if !std::env::var("NODE_BOOT_E2E_ONLY").is_ok_and(|list| !list.trim().is_empty()) {
        evidence("e2e_groups creature_sweep=skipped reason=opt_in_with_NODE_BOOT_E2E_ONLY");
        return Ok(());
    }
    let (start, len) = batch_from_env()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    verdict::Harness::global().progress("creature-sweep-census");
    let definitions = definitions(&root)?;
    // `definitions` is a BTreeMap, so the species list is sorted by key.
    let keys: Vec<&String> = definitions.keys().collect();
    evidence(&format!(
        "creature_sweep census defined_species={} total={} start={}",
        keys.len(),
        keys.len(),
        at(TOWN)
    ));
    for (index, chunk) in keys.chunks(25).enumerate() {
        let listed: Vec<&str> = chunk.iter().map(|key| key.as_str()).collect();
        evidence(&format!(
            "creature_sweep species_keys from={} keys={}",
            index * 25,
            listed.join(",")
        ));
    }
    if start >= keys.len() {
        return Err(format!(
            "{BATCH_VARIABLE} start {start} is beyond the {} species",
            keys.len()
        )
        .into());
    }
    let end = start.saturating_add(len).min(keys.len());
    evidence(&format!(
        "creature_sweep batch start={start} len={len} selected={}",
        end - start
    ));
    let tables = loot_tables(&root)?;
    let items = provisioning::item_index()?;
    let mut tally = Tally::default();
    let mut seconds = Vec::new();
    let mut hunter = Hunter {
        session: None,
        built: false,
        grounds: hunting_grounds(world),
        next: 0,
        fighting: None,
    };
    evidence(&format!(
        "creature_sweep grounds={} first={:?}",
        hunter.grounds.len(),
        hunter.grounds.first()
    ));
    for key in &keys[start..end] {
        let (definition, table) = &definitions[key.as_str()];
        let loot = match table {
            None => LootBinding::None,
            Some(table) => tables.get(table).map_or_else(
                || LootBinding::Missing(table.clone()),
                |entries| {
                    LootBinding::Table(
                        entries
                            .iter()
                            .map(|entry| LootEntry {
                                item: entry.item.clone(),
                                min: entry.min,
                                max: entry.max,
                            })
                            .collect(),
                    )
                },
            ),
        };
        let species = Species {
            short: token(key.strip_prefix("oteryn:creature.").unwrap_or(key)),
            definition: Some(Definition {
                name: definition.name.clone(),
                inspection: definition.inspection.clone(),
                experience: definition.experience,
                reward_boss: definition.reward_boss,
            }),
            key: (*key).clone(),
            loot,
        };
        let scenario: &'static str =
            Box::leak(format!("CS.{}.full", species.short).into_boxed_str());
        let started = std::time::Instant::now();
        let mut finished = false;
        verdict::indexed(
            scenario,
            Box::pin(async {
                let result = sweep_species(
                    clients,
                    world,
                    &items,
                    rewards,
                    &species,
                    &mut hunter,
                    &mut tally,
                )
                .await;
                finished = true;
                result
            }),
        )
        .await;
        if !finished {
            // The watchdog dropped the row before it could count itself, possibly
            // inside a command: the next species needs a fresh admission.
            tally.fail += 1;
            hunter.abandon().await;
        }
        seconds.push(started.elapsed().as_secs_f64());
    }
    if let Some(mut client) = hunter.session.take() {
        let released = release(&mut client, Duration::from_secs(930)).await;
        if !matches!(released, Ok(true)) {
            tally.fail += 1;
            evidence(&format!(
                "creature_sweep release_failed answer={}",
                token(&format!("{released:?}"))
            ));
        }
    }
    let mean = seconds.iter().sum::<f64>() / seconds.len().max(1) as f64;
    evidence(&format!(
        "creature_sweep summary species={} rows_pass={} rows_fail={} rows_skipped={} mean_seconds_per_creature={mean:.3}",
        seconds.len(),
        tally.pass,
        tally.fail,
        tally.skipped
    ));
    if tally.fail > 0 {
        return Err(format!(
            "creature sweep: {} FAIL rows (see the CS.* rows above)",
            tally.fail
        )
        .into());
    }
    Ok(())
}

async fn sweep_species(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    rewards: &CreatureRewardTable,
    species: &Species,
    hunter: &mut Hunter,
    tally: &mut Tally,
) -> TestResult {
    let started = std::time::Instant::now();
    let mut rows = Rows::new(&species.short);
    if let Err(stop) = Box::pin(hunt(
        clients, world, items, rewards, species, hunter, &mut rows,
    ))
    .await
    {
        rows.fail(stop.step, stop.cause, &stop.detail);
        rows.block_rest(stop.step);
        // A hunt can stop mid-fight or mid-command: the next species needs a fresh admission.
        hunter.abandon().await;
    }
    hunter.fighting = None;
    rows.finish(started, tally, evidence)
}

/// The sweep owns one hunter. After a hunt that failed, its creature may still live beside the
/// hunter, so the next species starts on fresh ground instead of behind it.
async fn ready(clients: &SeamClients<'_>, world: &BundleWorld, hunter: &mut Hunter) -> TestResult {
    let session = &mut hunter.session;
    if session.is_none() {
        if !hunter.built {
            let mut built = prepare_hunter(clients, SWEEP_CHARACTER).await?;
            harness_support::seed_logout(&mut built).await?;
            drop(built);
            hunter.built = true;
        }
        let ground = *hunter
            .grounds
            .get(hunter.next % hunter.grounds.len().max(1))
            .ok_or("no hunting ground")?;
        hunter.next += 1;
        character_prep::place_released_character(
            clients,
            SWEEP_CHARACTER,
            "creature_sweep",
            ground,
            "fresh-ground",
        )
        .await?;
        *session = Some(connect_character(clients, 0x80, SWEEP_CHARACTER).await?);
    }
    if !armed(session.as_ref().ok_or("session absent")?)? {
        // A death can take the kit.
        let client = session.take().ok_or("session absent")?;
        *session = Some(arm_hunter(client, clients, SWEEP_CHARACTER).await?);
    }
    let (health, max_health, max_mana) = session
        .as_ref()
        .and_then(DevClientSession::actor_vitals)
        .map(|vitals| (vitals.health, vitals.max_health, vitals.max_mana))
        .ok_or("hunter vitals absent")?;
    if health.saturating_mul(2) < max_health {
        let mut client = session.take().ok_or("session absent")?;
        harness_support::seed_logout(&mut client).await?;
        drop(client);
        refresh_hunter(clients, max_health, max_mana).await?;
        *session = Some(connect_character(clients, 0x80, SWEEP_CHARACTER).await?);
    }
    let client = session.as_mut().ok_or("session absent")?;
    restore_fixture_health(client).await?;
    leave_protection_zone(client, world).await
}

struct Hunter {
    session: Option<DevClientSession>,
    built: bool,
    grounds: Vec<TilePos>,
    next: usize,
    /// The session and the creature of the hunt under way.
    fighting: Option<(String, oteryn_dev_client::EntityRef)>,
}

impl Hunter {
    /// End a failed hunt. Its creature may still attack: a character in a fight is not released,
    /// so the creature leaves the world before the connection drops.
    async fn abandon(&mut self) {
        if let Some((session, creature)) = self.fighting.take() {
            let answer = dismiss(session, creature).await;
            // A creature that died or left is refused.
            evidence(&format!("creature_sweep dismiss answer={answer:?}"));
        }
        // A dropped connection leaves a character in a fight in the world, where any wild
        // creature keeps it. A usable session logs out, or stays when it is still in a fight.
        if let Some(mut client) = self.session.take() {
            match release(&mut client, Duration::from_secs(90)).await {
                Ok(true) => {}
                Ok(false) => self.session = Some(client),
                Err(error) => evidence(&format!("creature_sweep abandon error={error}")),
            }
        }
    }
}

/// Ask the node to take one creature out of the world.
async fn dismiss(session: String, creature: oteryn_dev_client::EntityRef) -> TestResult<String> {
    let identity: String = creature
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let target = format!("{identity} {}", creature.generation);
    Ok(request_fixture_control(session, "--dismiss", target).await?)
}

/// Take every creature in view out of the world, so that none of them keeps the character in a
/// fight that its logout must wait for.
pub(super) async fn clear_creatures(client: &DevClientSession) -> TestResult {
    clear_other_creatures(client, &[]).await
}

/// The same, without the creatures in `keep`: the ones a row still watches.
pub(super) async fn clear_other_creatures(
    client: &DevClientSession,
    keep: &[oteryn_dev_client::EntityRef],
) -> TestResult {
    let creatures: Vec<_> = client
        .world_entities()
        .ok_or("world entity view absent")?
        .iter()
        .filter(|entity| entity.kind == oteryn_dev_client::EntityKind::Creature)
        .map(|entity| entity.entity)
        .filter(|entity| !keep.contains(entity))
        .collect();
    for creature in creatures {
        let session = full_row_c12::uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let answer = dismiss(session, creature).await;
        evidence(&format!("sweep dismiss answer={answer:?}"));
    }
    Ok(())
}

/// Give the released hunter its whole health and mana back: a long fight can leave it without the
/// mana of its healing spell, and then no later creature could be tried.
async fn refresh_hunter(clients: &SeamClients<'_>, health: u32, mana: u32) -> TestResult {
    wait_character_released(clients, SWEEP_CHARACTER).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let changed = sqlx::query(
        "UPDATE game_character_last_positions SET health = $3, mana = $4,
             write_sequence = write_sequence + 1
         WHERE character_id = encode($1, 'hex')::uuid AND world_id = encode($2, 'hex')::uuid",
    )
    .bind(clients.characters[SWEEP_CHARACTER].as_slice())
    .bind(clients.world.as_slice())
    .bind(i64::from(health))
    .bind(i64::from(mana))
    .execute(&mut database)
    .await?
    .rows_affected();
    full_row_a17::require(changed == 1, ("refreshed hunters", changed))?;
    evidence("creature_sweep hunter vitals=full mode=seeded");
    Ok(())
}

/// Open ground around the town, nearest first and out of sight of each other: no protection
/// zone near it, so that neither side of a hunt can stand in one.
fn hunting_grounds(world: &BundleWorld) -> Vec<TilePos> {
    let wild = |at: TilePos| {
        world.enterable(at)
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
    };
    let around = |at: TilePos, reach: i16| {
        (-reach..=reach).flat_map(move |dy| {
            (-reach..=reach).map(move |dx| TilePos {
                x: at.x.saturating_add_signed(dx),
                y: at.y.saturating_add_signed(dy),
                floor: at.floor,
            })
        })
    };
    let mut reached = far_route(world, TOWN, |_| false).err().unwrap_or_default();
    let distance =
        |one: TilePos, other: TilePos| one.x.abs_diff(other.x).max(one.y.abs_diff(other.y));
    reached.retain(|at| at.floor == TOWN.floor && distance(*at, TOWN) <= GROUND_REACH);
    reached.sort_by_key(|at| (distance(*at, TOWN), at.x, at.y));
    let mut grounds: Vec<TilePos> = Vec::new();
    for at in reached {
        if grounds.len() < GROUNDS
            && grounds.iter().all(|other| distance(at, *other) >= 24)
            && around(at, 2).all(wild)
            && around(at, 7).all(|near| {
                world
                    .base()
                    .tile(near.x, near.y, near.floor)
                    .is_none_or(|tile| !tile.protection_zone())
            })
        {
            grounds.push(at);
        }
    }
    grounds
}

fn armed(client: &DevClientSession) -> TestResult<bool> {
    let weapon = provisioning::item_reference(&provisioning::item_index()?, HUNTER_WEAPON)?;
    Ok(client.inventory().is_some_and(|inventory| {
        inventory
            .equipment
            .iter()
            .any(|slot| slot.item.item_definition_ref == weapon)
    }))
}

/// A level-1000 knight with sword skill and armour: the creature is under test, not whether a
/// weak character outlasts it.
pub(super) async fn prepare_hunter(
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        "sweep-hunter",
        "knight-level-1000,sword-skill,sword,armour",
        "the creatures and quests are under test, not the way to the level",
    );
    character_prep::prepare_build(clients, index, HUNTER_LEVEL, "p11-corridor-knight").await?;
    let client = connect_character(clients, 0x81, index).await?;
    arm_hunter(client, clients, index).await
}

async fn arm_hunter(
    mut seed: DevClientSession,
    clients: &SeamClients<'_>,
    index: usize,
) -> TestResult<DevClientSession> {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let index_of_items = provisioning::item_index()?;
    let kit: Vec<(u32, EquipmentSlot)> = full_row_w02::ARMOUR
        .into_iter()
        .filter(|(_, slot)| *slot != EquipmentSlot::RightHand)
        .chain([(HUNTER_WEAPON, EquipmentSlot::RightHand)])
        .collect();
    let mut missing = Vec::new();
    for &(id, slot) in &kit {
        let key = provisioning::item_reference(&index_of_items, id)?;
        let held = seed.inventory().is_some_and(|inventory| {
            inventory
                .equipment
                .iter()
                .any(|entry| entry.slot == slot && entry.item.item_definition_ref == key)
        });
        if !held {
            missing.push((id, slot, key));
        }
    }
    let slots: Vec<_> = missing.iter().map(|&(_, slot, _)| slot).collect();
    full_e2ef5::unequip(&mut seed, &slots).await?;
    let granted: Vec<_> = missing.iter().map(|&(id, _, _)| (id, 1)).collect();
    character_prep::grant_items(&seed, &granted).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    // The granted pieces are carried from the next admission on.
    let mut client = connect_character(clients, 0x82, index).await?;
    for (_, slot, key) in missing {
        full_row_c02::equip(&mut client, key, slot).await?;
    }
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    connect_character(clients, 0x83, index).await
}

pub(super) async fn restore_fixture_health(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
    let profile = std::env::var("NODE_BOOT_PROFILE").unwrap_or_else(|_| "sorcerer".into());
    let words = match profile.as_str() {
        "knight" | "explorer" => "exura infir ico",
        // The sweep hunter is a knight whatever the profile of the run: only a knight has far
        // more health than mana; a level 8 sorcerer has 185 health and 90 mana.
        _ if client.actor_vitals().is_some_and(|vitals| {
            vitals.max_health > 1_000 && vitals.max_health > vitals.max_mana.saturating_mul(2)
        }) =>
        {
            "exura ico"
        }
        _ => "exura infir",
    };
    let mut spell_index = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "sweep-recovery");
    tokio::time::timeout_at(deadline, async {
        loop {
            let vitals = client
                .actor_vitals()
                .ok_or("sweep recovery vitals absent")?;
            if vitals.health.saturating_mul(2) >= vitals.max_health {
                return Ok(());
            }
            let index = match spell_index {
                Some(index) => index,
                None => {
                    let index = client_spell_journey::spell_index(native_spell_book()?, words)?;
                    spell_index = Some(index);
                    index
                }
            };
            let cast = client.cast_spell(index, SpellTarget::None, false).await?;
            // A busy server refuses the cast without a detail or a cost: cast it again.
            if cast.disposition == SpellCastDisposition::Rejected
                && client
                    .actor_vitals()
                    .is_some_and(|vitals| vitals.health > 0)
            {
                evidence(&format!(
                    "sweep recovery cast repeated: {words} reply={cast:?}"
                ));
                client.service_liveness(Duration::from_millis(250)).await?;
                continue;
            }
            if !(cast.status == CommandStatus::Accepted
                && cast.disposition == SpellCastDisposition::Cast)
                && cast.disposition != SpellCastDisposition::CoolingDown
            {
                return Err(
                    format!("classed sweep recovery spell {words} refused: {cast:?}").into(),
                );
            }
            client.service_liveness(Duration::from_millis(250)).await?;
            client.take_events();
        }
    })
    .await
    .map_err(|_| "classed sweep recovery did not reach half health")?
}

/// The spawn needs free non-PZ cells next to the player: walk once to open ground.
pub(super) async fn leave_protection_zone(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let open = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    };
    let roomy = |at: TilePos| {
        open(at)
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .filter(|direction| destination(world, at, *direction).is_some_and(open))
            .count()
                >= 3
    };
    let from = tile(client.world_spatial().actor_position)?;
    if roomy(from) {
        return Ok(());
    }
    verdict::Harness::global().progress("creature-sweep-route");
    let path = far_route(world, from, roomy).map_err(|reachable| {
        format!(
            "no open ground from {} ({} tiles reachable)",
            at(from),
            reachable.len()
        )
    })?;
    walk(client, world, &path).await
}

pub(super) fn creature_named(entry: &oteryn_dev_client::WorldSpatialEntity, name: &str) -> bool {
    entry.kind == EntityKind::Creature
        && matches!(
            entry.detail,
            EntityDetail::Actor { .. } | EntityDetail::ActorWithIcons { .. }
        )
        && entry.display_name.is_some_and(|label| {
            label
                .as_str()
                .is_ok_and(|shown| shown.eq_ignore_ascii_case(name))
        })
}

fn visible_spawn<'a>(
    mut entities: impl Iterator<Item = &'a oteryn_dev_client::WorldSpatialEntity>,
    player: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    name: &str,
    existing: &BTreeSet<oteryn_dev_client::EntityRef>,
    expected: oteryn_dev_client::EntityRef,
) -> Option<oteryn_dev_client::WorldSpatialEntity> {
    entities
        .find(|entry| {
            entry.entity == expected
                && entry.position.floor == player.floor
                && creature_named(entry, name)
                && !existing.contains(&entry.entity)
        })
        .copied()
}

fn corpse_at(
    entry: &oteryn_dev_client::WorldSpatialEntity,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    existing: &BTreeSet<oteryn_dev_client::EntityRef>,
    expected_identity: [u8; 16],
) -> bool {
    entry.kind == EntityKind::Corpse
        && entry.entity.identity == expected_identity
        && entry.position == position
        && !existing.contains(&entry.entity)
}

fn confirmed_kill(death_distance: u32, has_death_receipt: bool) -> bool {
    death_distance <= 2 && has_death_receipt
}

async fn sweep_reward_selection<S, T>(
    session: &mut Option<S>,
    query: impl AsyncFnOnce(&mut S) -> TestResult<T>,
) -> TestResult<T> {
    let mut current = session.take().ok_or("session absent after setup")?;
    let selection = query(&mut current).await?;
    *session = Some(current);
    Ok(selection)
}

fn boss_bonus_rolls(occurrence: [u8; 16]) -> u8 {
    use sha2::{Digest, Sha256};

    let digest = Sha256::new()
        .chain_update(b"oteryn:daily-boost:boss-roll:v1")
        .chain_update(occurrence)
        .finalize();
    let draw = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    2 + u8::from(draw % 101 < 50)
}

/// Follow as the context menu sends it: the server takes the creature as the followed target and
/// lets it go again on Stop.
async fn follow_and_stop(
    client: &mut DevClientSession,
    target: oteryn_dev_client::EntityRef,
) -> TestResult {
    const ACCEPTED: u8 = 1;
    const NO_PATH_NOW: u8 = 2;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let answer = target_walk(client, target_move::TargetMoveIntent::Follow(target)).await?;
        if answer == ACCEPTED {
            break;
        }
        // The path search has a shared budget; only a lasting refusal is an answer.
        if answer != NO_PATH_NOW || tokio::time::Instant::now() >= deadline {
            return Err(format!("follow answered {answer}").into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
    let followed = expect_followed(client, Some(target)).await;
    let stopped = target_walk(client, target_move::TargetMoveIntent::Stop).await?;
    followed?;
    if stopped != ACCEPTED {
        return Err(format!("stop answered {stopped}").into());
    }
    expect_followed(client, None).await
}

/// The disposition of one walk command: 1 accepted, 2 no path, 3 refused.
async fn target_walk(
    client: &mut DevClientSession,
    intent: target_move::TargetMoveIntent,
) -> TestResult<u8> {
    let payload = target_move::encode_target_move_intent(intent)
        .map_err(|error| format!("target move encode:{error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        target_move::CAPABILITY_TARGET_MOVE_V1,
        target_move::COMMAND_TYPE_TARGET_MOVE_INTENT,
        &payload,
    )
    .await?;
    match reply.payload.as_slice() {
        &[8, answer] => Ok(answer),
        _ => Err(format!("target move answer {reply:?}").into()),
    }
}

/// The server's own answer to "whom do I follow". A step in progress can hide it for a moment.
async fn expect_followed(
    client: &mut DevClientSession,
    expected: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let reply = character_prep::command_unless_busy(
            client,
            oteryn_protocol_oteryn::actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
            target_move::COMMAND_TYPE_FOLLOW_STATE,
            &[],
        )
        .await?;
        let followed = attack::decode_attack_target_intent(&reply.payload)
            .map_err(|error| format!("follow state:{error:?}"))?;
        if reply.status == CommandStatus::Accepted && followed == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "follow state expected {expected:?}, got {followed:?}/{:?}",
                reply.status
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

/// LOOK at the attacked creature. `false` when it died before the answer.
async fn battle_look(
    client: &mut DevClientSession,
    target: oteryn_dev_client::EntityRef,
    inspection: &str,
) -> TestResult<bool> {
    let Err(error) = look_sweep::creature(client, target, inspection).await else {
        return Ok(true);
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
        let there = client
            .world_entities()
            .is_some_and(|entities| entities.get(&target).is_some());
        if !there && error.to_string().starts_with("look-refused") {
            return Ok(false);
        }
    }
    Err(error)
}

async fn hunt(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    rewards: &CreatureRewardTable,
    species: &Species,
    hunter: &mut Hunter,
    rows: &mut Rows<'_>,
) -> Result<(), Failure> {
    let definition = species.definition.as_ref().ok_or_else(|| {
        failure(
            "spawn",
            "content",
            "no creature definition with a display name in content/creatures/definitions",
        )
    })?;
    if let Err(error) = ready(clients, world, hunter).await {
        // A failed setup leaves no trusted session; the next species starts fresh.
        hunter.session = None;
        return Err(failure("spawn", "precondition", format!("setup:{error}")));
    }
    let session = &mut hunter.session;
    let selection = sweep_reward_selection(session, client_daily_boost::reward_selection)
        .await
        .map_err(|error| failure("xp", "protocol", error))?;
    let client = session
        .as_mut()
        .ok_or_else(|| failure("spawn", "precondition", "session absent after setup"))?;
    let (xp_before, level, _) = read_stats(client)
        .await
        .map_err(|error| failure("spawn", "precondition", format!("stats:{error}")))?;

    let name = definition.name.as_str();
    // Leftovers of an earlier species never count as this species' spawn.
    let existing: BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entry| creature_named(entry, name))
        .map(|entry| entry.entity)
        .collect();
    let session_id = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session_id.clone(), species.key.clone())
        .await
        .map_err(|reason| failure("spawn", "precondition", format!("rejected:{reason}")))?;
    let expected =
        parse_spawned_entity(&answer).map_err(|error| failure("spawn", "protocol", error))?;
    hunter.fighting = Some((session_id, expected));
    let visible_deadline = tokio::time::Instant::now() + Duration::from_secs(VISIBLE_SECONDS);
    let target = loop {
        client
            .service_liveness(Duration::from_millis(100))
            .await
            .map_err(|error| failure("spawn", "protocol", error))?;
        verdict::Harness::global().progress("creature-sweep-visible");
        client.take_events();
        let player = client.world_spatial().actor_position;
        let found = client
            .world_entities()
            .and_then(|entities| visible_spawn(entities.iter(), player, name, &existing, expected));
        if let Some(found) = found {
            break found;
        }
        if tokio::time::Instant::now() >= visible_deadline {
            return Err(failure(
                "spawn",
                "absent",
                format!(
                    "{answer};no {name} visible within {VISIBLE_SECONDS}s;entity={:?};creatures={}",
                    client
                        .world_entities()
                        .and_then(|entities| entities.get(&expected))
                        .map(|entry| (entry.position, entry.detail)),
                    client.world_entities().map_or(0, |entities| {
                        entities
                            .others()
                            .filter(|entry| entry.kind == EntityKind::Creature)
                            .count()
                    }),
                ),
            ));
        }
    };
    let here = tile(client.world_spatial().actor_position)
        .map_err(|error| failure("spawn", "protocol", error))?;
    rows.pass(
        "spawn",
        &format!("answer:{answer};name:{name};player:{}", at(here)),
    );

    match look_sweep::creature(client, target.entity, &definition.inspection).await {
        Ok(()) => rows.pass("look", &definition.inspection),
        Err(error) => rows.fail("look", "look", &error.to_string()),
    }

    // Follow comes before the attack: it would take the attack target away.
    match follow_and_stop(client, target.entity).await {
        Ok(()) => rows.pass("follow", "state-names-the-creature;stopped"),
        Err(error) => rows.fail("follow", "follow", &error.to_string()),
    }

    // Kill: attack in chase mode until that exact entity is gone, with damage observed.
    let modes = attack::FightModes {
        chase: attack::ChaseMode::Chase,
        ..attack::FightModes::DEFAULT
    };
    let reply = client
        .session_mut()
        .set_fight_modes(&modes)
        .await
        .map_err(|error| failure("kill", "unkillable", format!("chase modes:{error}")))?;
    if reply.disposition != attack::AttackIntentDisposition::Ok {
        return Err(failure(
            "kill",
            "unkillable",
            format!("chase modes refused:{reply:?}"),
        ));
    }
    let target = client
        .world_entities()
        .and_then(|entities| entities.get(&target.entity))
        .copied()
        .ok_or_else(|| {
            failure(
                "kill",
                "unkillable",
                "target left visibility before the attack",
            )
        })?;
    let corpses_before: BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entry| entry.kind == EntityKind::Corpse)
        .map(|entry| entry.entity)
        .collect();
    let mut last_position = target.position;
    let mut last_health = match target.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
        EntityDetail::Object { .. } | EntityDetail::ObjectWithAppearance { .. } => 100,
    };
    let mut damaged = false;
    client.take_events();
    let attacked = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await
        .map_err(|error| failure("kill", "unkillable", format!("attack:{error}")))?;
    if attacked.status != CommandStatus::Accepted
        || attacked.disposition != attack::AttackIntentDisposition::Ok
    {
        return Err(failure(
            "kill",
            "unkillable",
            format!("attack refused:{attacked:?}"),
        ));
    }
    let combat_started = tokio::time::Instant::now();
    match battle_look(client, target.entity, &definition.inspection).await {
        Ok(true) => rows.pass("battle_look", &definition.inspection),
        // The first blow can kill: there was nothing left to look at, which proves nothing.
        Ok(false) => rows.emit(
            "battle_look",
            "SKIPPED",
            "died-before-the-look",
            Some("no-target"),
        ),
        Err(error) => rows.fail("battle_look", "look", &error.to_string()),
    }
    let kill_deadline = combat_started + Duration::from_secs(KILL_SECONDS);
    let healing = native_spell_book()
        .and_then(|book| client_spell_journey::spell_index(book, "exura ico"))
        .map_err(|error| failure("kill", "precondition", format!("healing:{error}")))?;
    let mut heal_at = combat_started;
    let gone = loop {
        if tokio::time::Instant::now() >= heal_at
            && client.actor_vitals().is_some_and(|vitals| {
                vitals.health > 0 && vitals.health * 10 < vitals.max_health * 7
            })
        {
            heal_at = tokio::time::Instant::now() + Duration::from_millis(1_100);
            client
                .cast_spell(
                    healing,
                    oteryn_protocol_oteryn::actor_spell::SpellTarget::None,
                    false,
                )
                .await
                .map_err(|error| failure("kill", "protocol", format!("healing:{error}")))?;
        }
        client
            .service_liveness(Duration::from_millis(50))
            .await
            .map_err(|error| failure("kill", "unkillable", format!("liveness:{error}")))?;
        verdict::Harness::global().progress("creature-sweep-combat");
        client.take_events();
        match client
            .world_entities()
            .and_then(|entities| entities.get(&target.entity))
        {
            None => break true,
            Some(now) => {
                last_position = now.position;
                if let EntityDetail::Actor { health_percent, .. }
                | EntityDetail::ActorWithIcons { health_percent, .. } = now.detail
                {
                    damaged |= health_percent < last_health;
                    last_health = health_percent;
                }
            }
        }
        if tokio::time::Instant::now() >= kill_deadline {
            break false;
        }
    };
    let player = client.world_spatial().actor_position;
    let death_distance = last_position
        .x
        .abs_diff(player.x)
        .max(last_position.y.abs_diff(player.y));
    if !gone {
        let _ = client.session_mut().attack_target(None).await;
        return Err(failure(
            "kill",
            "deadline",
            format!(
                "no death within {KILL_SECONDS}s;damage_observed={damaged};health_percent={last_health};last_position={last_position:?};player={player:?};vitals={:?}",
                client.actor_vitals()
            ),
        ));
    }
    // The dead hunter stands at the temple of the home town.
    if player
        .x
        .abs_diff(i32::from(here.x))
        .max(player.y.abs_diff(i32::from(here.y)))
        > 100
    {
        return Err(failure(
            "kill",
            "hunter-died",
            format!(
                "seconds={:.1};damage_observed={damaged};health_percent={last_health}",
                combat_started.elapsed().as_secs_f64()
            ),
        ));
    }
    if death_distance > 2 {
        return Err(failure(
            "kill",
            "vanished",
            format!(
                "target left view far from the player;damage_observed={damaged};distance={death_distance};last_position={last_position:?}"
            ),
        ));
    }
    let receipt = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[SWEEP_CHARACTER]),
        &species.key,
        target.entity,
        tokio::time::Instant::now() + Duration::from_secs(20),
    )
    .await;
    if !confirmed_kill(death_distance, receipt.is_ok()) {
        return Err(failure(
            "kill",
            "unconfirmed_death",
            format!(
                "target {:?} disappeared without a matching death: {:?}",
                target.entity,
                receipt.err()
            ),
        ));
    }
    let HuntDeath {
        actor: dead,
        stamina: death_stamina,
        reward_occurrence,
        ..
    } = receipt.map_err(|error| failure("kill", "unconfirmed_death", error))?;
    let corpse_identity = dead.corpse_identity();
    rows.pass(
        "kill",
        &format!(
            "seconds:{:.1};death_receipt:matched;damage_observed:{damaged};death_tile:{last_position:?}",
            combat_started.elapsed().as_secs_f64()
        ),
    );
    let _ = client.session_mut().attack_target(None).await;

    // Corpse: a new corpse appears at the death tile.
    let corpse_deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let corpse = loop {
        let found = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entry| corpse_at(entry, last_position, &corpses_before, corpse_identity))
                .copied()
        });
        if found.is_some() || tokio::time::Instant::now() >= corpse_deadline {
            break found;
        }
        client
            .service_liveness(Duration::from_millis(50))
            .await
            .map_err(|error| failure("corpse", "protocol", error))?;
        verdict::Harness::global().progress("creature-sweep-corpse");
        client.take_events();
    };

    // XP: the gain equals the server's value for the authored experience.
    let pool = client_daily_boost::boosted_xp(definition.experience, &species.key, &selection)
        .map_err(|error| failure("xp", "content", error))?;
    let expected = oteryn_gameplay_characters::hunting_experience::hunting_experience(
        i64::try_from(pool).map_err(|error| failure("xp", "content", error))?,
        0,
        0,
        FULL_STAMINA_MINUTES,
        sweep_account_is_premium(),
        level,
    )
    .map_err(|_| {
        failure(
            "xp",
            "content",
            "hunting_experience rejected the authored value",
        )
    })?;
    let expected = u64::try_from(expected).map_err(|error| failure("xp", "content", error))?;
    let xp_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let gained = loop {
        let (xp, _, _) = read_stats(client)
            .await
            .map_err(|error| failure("xp", "protocol", error))?;
        let gained = xp.saturating_sub(xp_before);
        let settled = if expected == 0 {
            tokio::time::Instant::now() >= xp_deadline - Duration::from_secs(17)
        } else {
            gained >= expected
        };
        if settled || tokio::time::Instant::now() >= xp_deadline {
            break gained;
        }
        client
            .service_liveness(Duration::from_millis(250))
            .await
            .map_err(|error| failure("xp", "protocol", error))?;
        verdict::Harness::global().progress("creature-sweep-xp");
        client.take_events();
    };
    let xp_detail = format!(
        "authored:{};expected:{expected};gained:{gained};level:{level}",
        definition.experience
    );
    if gained == expected {
        rows.pass("xp", &xp_detail);
    } else {
        rows.fail("xp", "xp_mismatch", &xp_detail);
    }

    let Some(corpse) = corpse else {
        rows.fail(
            "corpse",
            "missing",
            &format!("no new corpse at the death tile {last_position:?}"),
        );
        rows.block_rest("corpse");
        return Ok(());
    };
    rows.pass(
        "corpse",
        &format!("entity:{:?};at:{last_position:?}", corpse.entity),
    );
    let (EntityDetail::Object {
        item_handle: Some(handle),
        item_definition_ref,
        ..
    }
    | EntityDetail::ObjectWithAppearance {
        item_handle: Some(handle),
        item_definition_ref,
        ..
    }) = corpse.detail
    else {
        rows.fail(
            "corpse_look",
            "protocol",
            "the corpse has no server-issued item handle",
        );
        rows.fail(
            "loot",
            "protocol",
            "the corpse has no server-issued item handle",
        );
        return Ok(());
    };

    match look_sweep::item(client, items, item_definition_ref, handle).await {
        Ok(served) => rows.pass("corpse_look", &served),
        Err(error) => rows.fail("corpse_look", "look", &error.to_string()),
    }

    let creature_boosted = selection.creature_key == species.key;
    let boss_boosted = selection.boss_key == species.key;
    let physical = matches!(&species.loot, LootBinding::Table(entries) if !entries.is_empty())
        && expects_physical_loot(definition.reward_boss, death_stamina);
    let boost = match (physical, boss_boosted, creature_boosted) {
        (true, true, _) => CorpseLootBoost::Boss(reward_occurrence),
        (true, false, true) => CorpseLootBoost::Creature,
        _ => CorpseLootBoost::None,
    };
    match open_corpse(client, handle).await {
        Err(error) => rows.fail("loot", "protocol", &error.to_string()),
        // An empty corpse proves nothing about a reward boss: its loot is a private reward.
        Ok(got)
            if definition.reward_boss
                && got.is_empty()
                && matches!(&species.loot, LootBinding::Table(entries) if !entries.is_empty()) =>
        {
            rows.fail(
                "loot",
                "harness-gap.private-reward-oracle-missing",
                "corpse-empty;private-boss-reward-not-checked",
            );
        }
        Ok(got) => {
            let row = if physical {
                Some(rewards.row(&species.key).map_err(|error| {
                    failure("loot", "content", format!("pinned loot row: {error:?}"))
                })?)
            } else {
                None
            };
            let draw = row
                .as_ref()
                .map(|row| {
                    let reference = row.loot_table_ref.as_ref().ok_or_else(|| {
                        failure("loot", "content", "pinned loot table has no identity")
                    })?;
                    Ok(CorpseLootDraw {
                        reference,
                        table: &row.loot_table,
                        actor: dead,
                    })
                })
                .transpose()?;
            verify_corpse_loot(rows, items, &species.loot, &got, boost, draw, rewards)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum CorpseLootBoost {
    None,
    Creature,
    Boss(Option<[u8; 16]>),
}

#[derive(Clone, Copy)]
struct CorpseLootDraw<'a> {
    reference: &'a crate::combat::LootDefinitionRef,
    table: &'a crate::combat::LootTableDefinition,
    actor: crate::foundation::ExactActorRef,
}

fn verify_corpse_loot(
    rows: &mut Rows<'_>,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    binding: &LootBinding,
    got: &BTreeMap<std::num::NonZeroU32, u64>,
    boost: CorpseLootBoost,
    draw: Option<CorpseLootDraw<'_>>,
    rewards: &CreatureRewardTable,
) -> Result<(), Failure> {
    let rolls = match boost {
        CorpseLootBoost::None => 0,
        CorpseLootBoost::Creature => 1,
        CorpseLootBoost::Boss(Some(occurrence)) => boss_bonus_rolls(occurrence),
        CorpseLootBoost::Boss(None) => {
            return Err(failure(
                "loot",
                "protocol",
                "boosted boss death receipt has no reward occurrence",
            ));
        }
    };
    let expected = if let Some(draw) = draw {
        let table = boosted_loot_table(
            draw.table,
            rolls,
            matches!(boost, CorpseLootBoost::Boss(_)),
            |key| rewards.is_daily_boss_equipment(key),
        );
        let channel = draw.actor.channel_id().ok_or_else(|| {
            failure(
                "loot",
                "content",
                "creature sweep loot requires a channel actor",
            )
        })?;
        let seed = crate::combat::LootPlanDeathKey::new(
            *draw.actor.world_id().as_bytes(),
            *channel.as_bytes(),
            draw.actor.scope_generation().get(),
            draw.actor.actor_local_id(),
            draw.actor.actor_local_generation(),
        );
        seeded_loot(draw.reference, &table, seed, items)
            .map_err(|error| failure("loot", "content", error))?
    } else {
        BTreeMap::new()
    };
    judge_loot(rows, items, binding, got, &expected, rolls != 0);
    Ok(())
}

fn seeded_loot(
    reference: &crate::combat::LootDefinitionRef,
    table: &crate::combat::LootTableDefinition,
    seed: crate::combat::LootPlanDeathKey,
    items: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<BTreeMap<std::num::NonZeroU32, u64>> {
    let plan = crate::combat::plan_creature_loot(seed, reference, table)
        .map_err(|error| format!("pinned loot draw: {error:?}"))?;
    let mut expected = BTreeMap::new();
    for entry in plan.entries.iter().filter(|entry| entry.parent.is_none()) {
        let reference = items
            .definition_ref(
                &entry.item.family,
                &entry.item.production_key,
                &entry.item.revision_ref,
            )
            .ok_or_else(|| format!("unmapped pinned loot Item {}", entry.item.production_key))?;
        *expected.entry(reference).or_default() += u64::from(entry.quantity);
    }
    Ok(expected)
}

fn boosted_loot_table(
    source: &crate::combat::LootTableDefinition,
    extra_rolls: u8,
    boss: bool,
    is_equipment: impl Fn(&str) -> bool,
) -> crate::combat::LootTableDefinition {
    use crate::combat::LootSelectionAlgorithm;
    let mut table = source.clone();
    if extra_rolls != 0 && table.algorithm == LootSelectionAlgorithm::IndependentBernoulliPpm {
        let boosted_entries = if boss {
            oteryn_gameplay_items::loot_plan::partition_daily_boss_bonus_entries(
                &mut table.entries,
                is_equipment,
            )
        } else {
            table.entries.len()
        };
        table.algorithm = LootSelectionAlgorithm::DailyBoosted {
            extra_rolls,
            boosted_entries,
        };
    }
    table
}

// Each entry can miss, or contribute any count in its own interval. Merge the
// reachable intervals after each entry so gaps are preserved without expanding
// individual stack counts.
fn possible_loot_count(entries: &[(u64, u64)], observed: u64) -> bool {
    let mut reachable = vec![(0_u64, 0_u64)];
    for &(minimum, maximum) in entries {
        let mut next = reachable.clone();
        next.extend(reachable.iter().filter_map(|&(low, high)| {
            let low = low.checked_add(minimum)?;
            (low <= observed).then_some((low, high.saturating_add(maximum).min(observed)))
        }));
        next.sort_unstable();
        reachable.clear();
        for (low, high) in next {
            if let Some((_, previous_high)) = reachable.last_mut()
                && low <= previous_high.saturating_add(1)
            {
                *previous_high = (*previous_high).max(high);
            } else {
                reachable.push((low, high));
            }
        }
    }
    reachable
        .iter()
        .any(|&(low, high)| (low..=high).contains(&observed))
}

fn judge_loot(
    rows: &mut Rows<'_>,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    binding: &LootBinding,
    got: &BTreeMap<std::num::NonZeroU32, u64>,
    expected: &BTreeMap<std::num::NonZeroU32, u64>,
    extra_rolls: bool,
) {
    let entries = match binding {
        LootBinding::Missing(table) => {
            rows.fail(
                "loot",
                "content",
                &format!("the definition binds loot table {table} but content has none"),
            );
            return;
        }
        LootBinding::None => {
            if got.is_empty() {
                rows.emit(
                    "loot",
                    "SKIPPED",
                    "no-loot-table;corpse-empty-verified",
                    None,
                );
            } else {
                rows.fail(
                    "loot",
                    "unexpected_item",
                    &format!("no loot table but the corpse holds {got:?}"),
                );
            }
            return;
        }
        LootBinding::Table(entries) => entries,
    };
    if entries.is_empty() {
        if got.is_empty() {
            rows.emit(
                "loot",
                "SKIPPED",
                "empty-loot-table;corpse-empty-verified",
                None,
            );
        } else {
            rows.fail(
                "loot",
                "unexpected_item",
                &format!("empty loot table but the corpse holds {got:?}"),
            );
        }
        return;
    }
    let mut allowed: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for entry in entries {
        let Some(reference) = item_ref(items, &entry.item) else {
            rows.fail(
                "loot",
                "content",
                &format!("unmapped loot Item {}", entry.item),
            );
            return;
        };
        allowed
            .entry(reference)
            .or_default()
            .push((entry.min, entry.max));
    }
    for (reference, count) in got {
        match allowed.get(reference) {
            None => {
                rows.fail(
                    "loot",
                    "unexpected_item",
                    &format!("item_definition_ref {reference} is not in the loot table"),
                );
                return;
            }
            Some(ranges) if !extra_rolls && !possible_loot_count(ranges, *count) => {
                rows.fail(
                    "loot",
                    "count_out_of_range",
                    &format!(
                        "item_definition_ref {reference} count {count} cannot come from {ranges:?}"
                    ),
                );
                return;
            }
            Some(_) => {}
        }
    }
    if !matches_seeded_loot(got, expected) {
        rows.fail(
            "loot",
            "seed_mismatch",
            &format!("expected={expected:?};observed={got:?}"),
        );
        return;
    }
    rows.pass(
        "loot",
        &format!(
            "table_entries:{};corpse_items:{};{}",
            entries.len(),
            got.len(),
            if got.is_empty() {
                "empty-corpse-with-no-proven-drop"
            } else {
                "all-items-and-counts-allowed"
            }
        ),
    );
}

async fn open_corpse(
    client: &mut DevClientSession,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
) -> TestResult<BTreeMap<std::num::NonZeroU32, u64>> {
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("corpse USE refused: {used:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while client
        .open_container()
        .is_none_or(|view| view.container_handle != Some(handle))
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("corpse container did not open within 10s".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        verdict::Harness::global().progress("creature-sweep-open-corpse");
        client.take_events();
    }
    let mut got: BTreeMap<std::num::NonZeroU32, u64> = BTreeMap::new();
    for entry in &client
        .open_container()
        .ok_or("corpse container vanished")?
        .entries
    {
        *got.entry(entry.item_definition_ref).or_default() += u64::from(entry.count.get());
    }
    Ok(got)
}

/// The same condition under which provision_stack.sh grants the sweep Account Premium.
fn sweep_account_is_premium() -> bool {
    std::env::var("NODE_BOOT_E2E_ONLY")
        .is_ok_and(|list| list.split(',').any(|group| group.trim() == "npc_sweep"))
}

fn expects_physical_loot(private_reward: bool, stamina: u16) -> bool {
    !private_reward && oteryn_gameplay_characters::stamina::hunting_loot_allowed(stamina)
}

fn matches_seeded_loot<K: Ord>(got: &BTreeMap<K, u64>, expected: &BTreeMap<K, u64>) -> bool {
    got == expected
}

/// Provision the level-100 axe build once (the fenced fixture command), then reuse it.
/// Experience and level from the Cyclopedia GeneralStats tab (the same panel MP09 reads).
async fn read_stats(client: &mut DevClientSession) -> TestResult<(u64, u32, Option<u8>)> {
    let selection = general_stats::selected(client);
    let mut view = panel::CyclopediaCharacterPanel {
        selected: true,
        limit: 50,
        extensions: panel::TabExtensions {
            vocation: selection.vocation,
            death_details: false,
        },
        movement_speed_selected: selection.movement_speed,
        ..Default::default()
    };
    let command = panel::request(
        &mut view,
        panel::Intent::SelectTab(character::CharacterTab::GeneralStats),
    )
    .ok_or("GeneralStats request absent")?;
    let reply = client
        .session_mut()
        .settled_reply(command.capability, command.kind, &command.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err(format!("GeneralStats reply={reply:?}").into());
    }
    let stats = view
        .general
        .ok_or_else(|| format!("GeneralStats absent;reply={reply:?}"))?;
    Ok((stats.experience, stats.level, view.vocation_id))
}

/// Logout with the combat lock honoured: wait it out with keep-alive Turns, never clear it.
/// False: the character is still in a fight at the end of the bound.
async fn release(client: &mut DevClientSession, bound: Duration) -> TestResult<bool> {
    let deadline = tokio::time::Instant::now() + bound;
    let mut activity_due = tokio::time::Instant::now();
    loop {
        verdict::Harness::global().progress("creature-sweep-logout");
        let (result, reply, attempts, busy_timed_out) =
            fixture_logout_retrying_busy(client).await?;
        match result {
            Some(LogoutResult::Accepted) => return Ok(true),
            Some(LogoutResult::InFight { .. }) => {
                if tokio::time::Instant::now() >= deadline {
                    return Ok(false);
                }
                evidence("FIXTURE_RETRY step=creature-sweep-logout reason=in-fight");
                client.service_liveness(Duration::from_millis(50)).await?;
                client.take_events();
                if tokio::time::Instant::now() >= activity_due {
                    let payload = target_move::encode_target_move_intent(
                        target_move::TargetMoveIntent::Turn(StepDirection::North),
                    )
                    .map_err(|error| format!("Turn encode:{error:?}"))?;
                    client
                        .session_mut()
                        .settled_reply(
                            target_move::CAPABILITY_TARGET_MOVE_V1,
                            target_move::COMMAND_TYPE_TARGET_MOVE_INTENT,
                            &payload,
                        )
                        .await?;
                    activity_due = tokio::time::Instant::now() + Duration::from_secs(30);
                }
            }
            _ => {
                return Err(format!(
                    "logout refused:{reply};attempts={attempts};busy_timed_out={busy_timed_out}"
                )
                .into());
            }
        }
    }
}

#[cfg(test)]
mod evidence_tests {
    use super::*;
    use oteryn_dev_client::{EntityRef, WorldSpatialEntity};
    use oteryn_protocol_oteryn::{entity_names::EntityDisplayName, world_spatial::ActorPosition};

    #[tokio::test]
    async fn qualification_daily_query_discards_failed_session() -> TestResult {
        let mut session = Some(1);
        let result = sweep_reward_selection(&mut session, async |_| -> TestResult<()> {
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into())
        })
        .await;
        assert!(result.is_err());
        assert!(session.is_none());
        session = Some(2);
        assert_eq!(
            sweep_reward_selection(&mut session, async |id| Ok(*id)).await?,
            2
        );
        assert_eq!(session, Some(2));
        Ok(())
    }

    #[test]
    fn qualification_boss_bonus_rejects_corpse_from_the_other_roll() -> TestResult {
        use crate::combat::{
            LootDefinitionRef, LootPlanDeathKey, LootSelectionAlgorithm, LootTableDefinition,
            LootTableEntry,
        };

        use crate::foundation::{
            ActorLocalGeneration, ActorLocalId, ActorRef, ChannelId, ExactActorRef,
            ScopeOwnershipGeneration, WorldId,
        };

        let world = crate::node::uuid_bytes("01890f4c-3b2a-7c01-8d11-9a321b7c0004")
            .ok_or("fixture world")?;
        let channel = crate::node::uuid_bytes("01890f4c-3b2a-7c01-8d11-9a321b7c0005")
            .ok_or("fixture channel")?;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../content/spells.manifest.json");
        let room = crate::content::qualify_native_entry_room_from_gameplay_manifest(
            WorldId::decode(&world)?,
            &manifest,
        )?;
        let native = crate::content::qualified_native_gameplay_test_state(room.compiled())?;
        let rewards = native.reward_table();
        let equipment = "oteryn:item.tibia.i3276";
        let ordinary = "oteryn:item.tibia.i3031";
        assert!(rewards.is_daily_boss_equipment(equipment));
        assert!(!rewards.is_daily_boss_equipment(ordinary));
        let items = native.item_index().ok_or("missing served item index")?;
        let binding = LootBinding::Table(
            [equipment, ordinary]
                .into_iter()
                .map(|item| LootEntry {
                    item: item.into(),
                    min: 1,
                    max: 1,
                })
                .collect(),
        );
        let source = LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![
                LootTableEntry {
                    item: LootDefinitionRef::new("Item", ordinary, "definition-r1"),
                    min_count: 1,
                    max_count: 1,
                    probability_ppm: Some(1_000_000),
                    details: Default::default(),
                },
                LootTableEntry {
                    item: LootDefinitionRef::new("Item", equipment, "definition-r1"),
                    min_count: 1,
                    max_count: 1,
                    probability_ppm: Some(700_000),
                    details: Default::default(),
                },
            ],
        };
        let reference =
            LootDefinitionRef::new("LootTable", "oteryn:loot.test_boss", "definition-r1");
        // Build the oracle from the prescribed equipment-first table and the
        // literal scope. Do not use the verifier's partition or seed builder.
        let mut observed = BTreeSet::new();
        for generation in 1..=12 {
            let actor = ExactActorRef(ActorRef::from_owner_parts(
                WorldId::decode(&world)?,
                ChannelId::decode(&channel)?,
                ScopeOwnershipGeneration::new(3).map_err(|_| "fixture scope generation")?,
                ActorLocalId(8),
                ActorLocalGeneration(generation),
            ));
            let draw = CorpseLootDraw {
                reference: &reference,
                table: &source,
                actor,
            };
            let seed = LootPlanDeathKey::new(world, channel, 3, 8, generation);
            let expected = |extra_rolls, boosted_entries| {
                let table = LootTableDefinition {
                    algorithm: LootSelectionAlgorithm::DailyBoosted {
                        extra_rolls,
                        boosted_entries,
                    },
                    entries: vec![source.entries[1].clone(), source.entries[0].clone()],
                };
                seeded_loot(&reference, &table, seed, items)
            };
            let two = expected(2, 1)?;
            let three = expected(3, 1)?;
            observed.insert(three.clone());
            for (occurrence, rolls, correct, wrong) in
                [([0; 16], 3, &three, &two), ([6; 16], 2, &two, &three)]
            {
                let boost = CorpseLootBoost::Boss(Some(occurrence));
                let mut rows = Rows::new("public_boss");
                verify_corpse_loot(
                    &mut rows,
                    items,
                    &binding,
                    correct,
                    boost,
                    Some(draw),
                    rewards,
                )
                .map_err(|failure| failure.detail)?;
                assert_eq!(rows.counts.pass, 1);
                let oversupplied = expected(rolls, 2)?;
                assert_ne!(&oversupplied, correct);
                let mut rows = Rows::new("public_boss");
                verify_corpse_loot(
                    &mut rows,
                    items,
                    &binding,
                    &oversupplied,
                    boost,
                    Some(draw),
                    rewards,
                )
                .map_err(|failure| failure.detail)?;
                assert_eq!(rows.counts.fail, 1);
                if correct != wrong {
                    let mut rows = Rows::new("public_boss");
                    verify_corpse_loot(
                        &mut rows,
                        items,
                        &binding,
                        wrong,
                        boost,
                        Some(draw),
                        rewards,
                    )
                    .map_err(|failure| failure.detail)?;
                    assert_eq!(rows.counts.fail, 1);
                }
            }
        }
        assert!(
            observed.len() > 1,
            "probabilistic fixture must distinguish actor generations"
        );
        // The wire hunt must feed the occurrence on the matched receipt to the
        // same classifier that receives the corpse contents.
        let source = include_str!("creature_sweep.rs");
        let hunt = source
            .split_once("async fn hunt(")
            .and_then(|(_, body)| body.split_once("enum CorpseLootBoost"))
            .map(|(body, _)| body)
            .ok_or("missing hunt")?;
        assert!(hunt.contains("CorpseLootBoost::Boss(reward_occurrence)"));
        assert!(hunt.contains("actor: dead"));
        assert!(hunt.contains("boost, draw, rewards"));
        Ok(())
    }

    #[test]
    fn qualification_sweep_recovery_does_not_repeat_fresh_build() -> TestResult {
        let (_, ready) = include_str!("creature_sweep.rs")
            .split_once("async fn ready(")
            .ok_or("missing sweep admission")?;
        let (ready, _) = ready
            .split_once("async fn leave_protection_zone(")
            .ok_or("missing sweep route")?;
        assert!(!ready.contains("provisioning::provision_fixture"));
        assert!(ready.contains("restore_fixture_health("));
        Ok(())
    }

    #[test]
    fn review_loot_requires_output_when_the_seeded_roll_produces_items() -> TestResult {
        let items = crate::content::item_ref::ItemDefinitionIndex::decode(
            br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i100","definition-r1"]]}"#,
        )?;
        let binding = LootBinding::Table(vec![LootEntry {
            item: "oteryn:item.tibia.i100".into(),
            min: 1,
            max: 1,
        }]);
        let mut missing = Rows::new("rat");
        let item = item_ref(&items, "oteryn:item.tibia.i100").ok_or("test Item reference")?;
        judge_loot(
            &mut missing,
            &items,
            &binding,
            &BTreeMap::new(),
            &BTreeMap::from([(item, 1)]),
            false,
        );
        assert_eq!(missing.counts.fail, 1);
        let mut missed_roll = Rows::new("rat");
        judge_loot(
            &mut missed_roll,
            &items,
            &binding,
            &BTreeMap::new(),
            &BTreeMap::new(),
            false,
        );
        assert_eq!(missed_roll.counts.pass, 1);
        Ok(())
    }

    #[test]
    fn review_loot_rejects_unmapped_entries_and_impossible_count() -> TestResult {
        let items = crate::content::item_ref::ItemDefinitionIndex::decode(
            br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i100","definition-r1"]]}"#,
        )?;
        let entry = |key: &str, min, max| LootEntry {
            item: key.into(),
            min,
            max,
        };
        let mut unmapped = Rows::new("rat");
        judge_loot(
            &mut unmapped,
            &items,
            &LootBinding::Table(vec![entry("oteryn:item.tibia.i101", 1, 1)]),
            &BTreeMap::new(),
            &BTreeMap::new(),
            false,
        );
        assert_eq!(unmapped.counts.fail, 1);

        let mut wrong_count = Rows::new("rat");
        let item = item_ref(&items, "oteryn:item.tibia.i100").ok_or("test Item reference")?;
        judge_loot(
            &mut wrong_count,
            &items,
            &LootBinding::Table(vec![
                entry("oteryn:item.tibia.i100", 1, 1),
                entry("oteryn:item.tibia.i100", 4, 4),
            ]),
            &BTreeMap::from([(item, 2)]),
            &BTreeMap::new(),
            false,
        );
        assert_eq!(wrong_count.counts.fail, 1);
        Ok(())
    }

    #[test]
    fn delta_sweep_checks_only_physical_seeded_loot() {
        assert!(!expects_physical_loot(true, 2520));
        assert!(!expects_physical_loot(false, 0));
    }

    #[test]
    fn delta_sweep_rejects_partial_substitute_and_suppressed_loot() {
        let expected = BTreeMap::from([(1, 2), (2, 3)]);
        assert!(!matches_seeded_loot(&BTreeMap::from([(1, 2)]), &expected));
        assert!(!matches_seeded_loot(
            &BTreeMap::from([(1, 2), (3, 3)]),
            &expected
        ));
        assert!(!matches_seeded_loot(&expected, &BTreeMap::new()));
        assert!(matches_seeded_loot(&expected, &expected));
    }

    #[test]
    fn review_near_disappearance_requires_committed_death() {
        assert!(!confirmed_kill(1, false));
        assert!(confirmed_kill(1, true));
        assert!(!confirmed_kill(3, true));
    }

    #[test]
    fn qualification_daily_boost_is_in_live_reward_oracles() -> TestResult {
        let source = include_str!("creature_sweep.rs");
        let hunt = source
            .split_once("async fn hunt(")
            .and_then(|(_, body)| body.split_once("fn seeded_loot("))
            .map(|(body, _)| body)
            .ok_or("missing sweep hunt boundary")?;
        assert!(
            hunt.contains("sweep_reward_selection(session, client_daily_boost::reward_selection)")
        );
        assert!(hunt.contains("boosted_xp("));
        assert!(hunt.contains("expects_physical_loot(definition.reward_boss, death_stamina)"));
        assert!(hunt.contains("CorpseLootDraw {"));
        assert!(hunt.contains("verify_corpse_loot("));
        let mp = include_str!("mp/mp09_party_xp.rs");
        for (start, end) in [
            ("async fn encounter(", "const HUNT_MODES:"),
            ("async fn solo_hunt_award(", "async fn underlevel_party("),
            ("async fn underlevel_party(", "fn exact_award_matches"),
        ] {
            let reward = mp
                .split_once(start)
                .and_then(|(_, body)| body.split_once(end))
                .map(|(body, _)| body)
                .ok_or_else(|| format!("missing MP09 reward boundary {start}"))?;
            assert!(reward.contains("reward_selection("));
            assert!(reward.contains("boosted_xp("));
            assert!(reward.contains("observed_hunt_death("));
            assert!(reward.contains("exact_award_matches("));
        }
        Ok(())
    }

    #[test]
    fn qualification_boosted_loot_requires_the_full_extra_roll() -> TestResult {
        let items = crate::content::item_ref::ItemDefinitionIndex::decode(
            br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i100","definition-r1"]]}"#,
        )?;
        let item = item_ref(&items, "oteryn:item.tibia.i100").ok_or("test Item reference")?;
        let binding = LootBinding::Table(vec![LootEntry {
            item: "oteryn:item.tibia.i100".into(),
            min: 1,
            max: 1,
        }]);
        let expected = BTreeMap::from([(item, 2)]);
        let mut observed = Rows::new("boosted_rat");
        judge_loot(&mut observed, &items, &binding, &expected, &expected, true);
        assert_eq!(observed.counts.pass, 1);
        let mut missing_extra = Rows::new("boosted_rat");
        judge_loot(
            &mut missing_extra,
            &items,
            &binding,
            &BTreeMap::from([(item, 1)]),
            &expected,
            true,
        );
        assert_eq!(missing_extra.counts.fail, 1);
        Ok(())
    }

    #[test]
    fn review_corpse_requires_spawned_creatures_identity() {
        let position = ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        let entity = EntityRef {
            identity: [1; 16],
            generation: 0,
        };
        let entry = WorldSpatialEntity {
            kind: EntityKind::Corpse,
            entity,
            position,
            display_name: None,
            detail: EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: None,
            },
            motion: None,
        };
        let before = BTreeSet::new();
        assert!(!corpse_at(&entry, position, &before, [2; 16]));
        assert!(corpse_at(&entry, position, &before, [1; 16]));
    }

    #[test]
    fn review_successful_species_emits_indexed_verdict() -> TestResult {
        let mut rows = Rows::new("rat");
        rows.counts.pass = STEPS.len();
        rows.emitted.fill(true);
        let mut tally = Tally::default();
        let mut lines = Vec::new();
        rows.finish(std::time::Instant::now(), &mut tally, |line| {
            lines.push(line.to_owned())
        })?;
        assert_eq!(tally.pass, STEPS.len());
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.starts_with("e2e_all scenario=CS.rat.full status=PASS "))
                .count(),
            1
        );
        Ok(())
    }

    #[test]
    fn review_spawn_requires_exact_entity() -> TestResult {
        let position = ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        let expected = EntityRef {
            identity: [9; 16],
            generation: 3,
        };
        let decoy = WorldSpatialEntity {
            kind: EntityKind::Creature,
            entity: EntityRef {
                generation: 2,
                ..expected
            },
            position,
            display_name: Some(EntityDisplayName::new("Rat").map_err(|_| "display name")?),
            detail: EntityDetail::Actor {
                direction: StepDirection::North,
                appearance_ref: 1,
                health_percent: 100,
            },
            motion: None,
        };
        let existing = BTreeSet::new();
        assert!(
            visible_spawn([&decoy].into_iter(), position, "Rat", &existing, expected).is_none()
        );
        let target = WorldSpatialEntity {
            entity: expected,
            ..decoy
        };
        assert_eq!(
            visible_spawn(
                [&decoy, &target].into_iter(),
                position,
                "Rat",
                &existing,
                expected
            ),
            Some(target)
        );
        Ok(())
    }
}
