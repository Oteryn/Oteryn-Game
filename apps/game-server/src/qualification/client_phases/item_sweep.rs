//! Real node sweep over every carried Item. Select explicitly with NODE_BOOT_E2E_ONLY=item_sweep.
//! One character of the vocation in OTERYN_E2E_ITEM_SWEEP_VOCATION gets the Items of the batch,
//! eight in one login, and does with each of them what a player does:
//! 1. LOOK: the text names the Item and shows its attack, defence, armour, volume, weight,
//!    charges and duration.
//! 2. Open it, when it is a container: the view has the authored size.
//! 3. Wear it: it goes into its own slot, the combat pages of the Cyclopedia show exactly its
//!    armour, attack, defence and protection, the skills, the speed and the other pages exactly
//!    its bonuses, the status bar shows its invisibility, mana shield or regeneration with the time that is
//!    left, a regeneration restores more than the character does alone, and taking it off gives
//!    the old values back.
//! 4. Put it on the ground: the tile shows it and the backpack does not, LOOK and Browse Field name
//!    it there, a figure that can be rotated turns through its whole cycle, and the pickup brings
//!    back the same count.
//! 5. USE it: check the authored transform, food time, consumption, flask and potion gains. An Item
//!    with an action or a rune spell in Crystal does something. A meal and a potion also show the
//!    words over the character, and a potion its magic effect.
//! 6. Leave it behind on the ground.
//!
//! The served Item profiles are the expected values. Whether they are right is a static question:
//! tools/qualification/item_audit/compare.py.
use super::*;
use oteryn_dev_client::{ChatLine, ChatSpeechMode, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    cyclopedia_character::{CharacterTab, combat::CombatStat as Stat},
    item_rotate as rotate,
    item_view::{
        CharacterInventory, EquipmentSlot, ItemEntry, ItemHandle, ItemMoveDestination,
        ItemMoveIntent, ItemMoveOutcome, WorldTilePosition,
    },
    presentation::PresentationEventKind,
    world_map::{MapDefinition, MapItem, MapOrigin},
    world_object::{UseDisposition, UseTarget},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

const BATCH_VARIABLE: &str = "OTERYN_E2E_ITEM_SWEEP_BATCH";
const VOCATION_VARIABLE: &str = "OTERYN_E2E_ITEM_SWEEP_VOCATION";
/// The empty flasks that potions leave behind.
const FLASKS: [u32; 3] = [283, 284, 285];
/// The fine vase of The Travelling Trader: "This vase shatters if it hits the floor."
const FRAGILE: u32 = 227;
const CHARACTER: usize = 0;
const LEVEL: u32 = 1000;
/// The most Items one fixture request grants.
const LOGIN: usize = 8;
/// Two measured regenerations take 25 s of it.
const STEP: Duration = Duration::from_secs(60);
/// Crystal's Item list with the ids that an Action script or a rune spell registers.
const CRYSTAL: &str =
    include_str!("../../../../../tools/qualification/item_audit/crystal_items.tsv");
/// The Items among them that a client always uses on a target. A USE without one does nothing.
const USE_WITH: &str =
    include_str!("../../../../../tools/qualification/item_audit/client_use_with.txt");
/// What a character says over each food: Crystal 201189f8, data/scripts/actions/items/foods.lua.
const FOOD_SPEECH: &str =
    include_str!("../../../../../tools/qualification/item_audit/food_speech.tsv");
/// Crystal CONST_ME_MAGIC_BLUE, which potions.lua shows on whoever drinks health or mana.
const POTION_EFFECT: u32 = 13;

/// The fixture profile of each vocation, all of them at `LEVEL`.
const PROFILES: [(&str, &str); 5] = [
    ("DRUID", "sweep-druid"),
    ("KNIGHT", "sweep-knight"),
    ("MONK", "sweep-monk"),
    ("PALADIN", "sweep-paladin"),
    ("SORCERER", "sweep-sorcerer"),
];

#[derive(Debug, Clone, Default, PartialEq)]
struct Item {
    id: u32,
    name: Option<String>,
    weight: u64,
    stackable: bool,
    movable: bool,
    slot: Option<EquipmentSlot>,
    level: u64,
    vocations: BTreeSet<String>,
    attack: i64,
    /// The elemental attack that the page adds to the physical one.
    elemental: i64,
    /// A blow needs no ammunition, so the page shows the weapon's own attack.
    melee: bool,
    /// It replaces the bare fists. A quiver, a torch or a doll in a hand does not.
    armed: bool,
    defense: i64,
    extra_defense: i64,
    armor: i64,
    /// Percent in millionths by combat page entry.
    absorb: BTreeMap<u8, i64>,
    /// What the worn form adds, by the name of its modifier.
    bonuses: BTreeMap<&'static str, i64>,
    invisible: bool,
    mana_shield: bool,
    /// Health and mana that the worn form gives back in one tick, and its ticks.
    regeneration: [Option<(u64, u64)>; 2],
    charges: u64,
    /// Milliseconds until it decays.
    duration: u64,
    capacity: u64,
    food: bool,
    food_seconds: Option<u64>,
    transform: Option<u32>,
    /// What Rotate turns it into.
    rotated: Option<u32>,
    flask: Option<u32>,
    /// Lowest and highest restored amount of health and of mana.
    potion: Option<[Option<(u64, u64)>; 2]>,
    /// Crystal does something on USE.
    action: bool,
    rune: bool,
}

/// The value of a `{"state": "KNOWN", "value": …}` field; any other state has none.
fn known(value: &Value) -> Option<&Value> {
    (value.get("state")?.as_str()? == "KNOWN")
        .then(|| value.get("value"))
        .flatten()
}

fn at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, key| known(value.get(key)?))
}

fn slot(name: &str) -> Option<EquipmentSlot> {
    oteryn_protocol_oteryn::item_view::EQUIPMENT_SLOT_SEMANTIC_KEYS
        .iter()
        .find(|(_, key)| *key == name)
        .map(|(slot, _)| *slot)
}

fn absorb_stat(kind: &str) -> Option<Stat> {
    Some(match kind {
        "PHYSICAL" => Stat::AbsorbPhysical,
        "FIRE" => Stat::AbsorbFire,
        "EARTH" | "POISON" => Stat::AbsorbEarth,
        "ENERGY" => Stat::AbsorbEnergy,
        "ICE" => Stat::AbsorbIce,
        "HOLY" => Stat::AbsorbHoly,
        "DEATH" => Stat::AbsorbDeath,
        _ => return None,
    })
}

const ABSORBS: [Stat; 7] = [
    Stat::AbsorbPhysical,
    Stat::AbsorbFire,
    Stat::AbsorbEarth,
    Stat::AbsorbEnergy,
    Stat::AbsorbIce,
    Stat::AbsorbHoly,
    Stat::AbsorbDeath,
];

/// The modifiers that a player can read as a number, and the combat page entry that shows them.
const COMBAT_BONUSES: [(&str, Stat); 8] = [
    ("CLEAVE_PERCENT", Stat::Cleave),
    ("CRITICAL_HIT_CHANCE", Stat::CriticalChanceEquipment),
    ("CRITICAL_HIT_DAMAGE", Stat::CriticalDamageEquipment),
    ("LIFE_LEECH_AMOUNT", Stat::LifeLeechEquipment),
    ("MANA_LEECH_AMOUNT", Stat::ManaLeechEquipment),
    ("PERFECT_SHOT_DAMAGE", Stat::PerfectShot1),
    ("MANTRA", Stat::Mantra),
    ("REFLECT_DAMAGE", Stat::PhysicalReflection),
];

/// The distances of the perfect shot page.
const PERFECT_SHOTS: [Stat; 7] = [
    Stat::PerfectShot1,
    Stat::PerfectShot2,
    Stat::PerfectShot3,
    Stat::PerfectShot4,
    Stat::PerfectShot5,
    Stat::PerfectShot6,
    Stat::PerfectShot7,
];

/// The skill modifiers in the order of the Skill Display page.
// FIRE, ICE, EARTH, ENERGY, DEATH, HOLY and HEALING_MAGIC_LEVEL_POINTS have no
// individual levels in SkillDisplay or CombatStat. AttackElement identifies damage only.
const SKILL_BONUSES: [&str; 7] = [
    "MAGIC_LEVEL_POINTS",
    "SKILL_FIST",
    "SKILL_CLUB",
    "SKILL_SWORD",
    "SKILL_AXE",
    "SKILL_DISTANCE",
    "SKILL_SHIELD",
];

const SPEED: &str = "SPEED";
/// Status bar entries of the condition catalogue: invisible, and regeneration.
const INVISIBLE: u8 = 9;
const MANA_SHIELD: u8 = 17;
const REGENERATING: u8 = 21;
const PERFECT_SHOT_RANGE: &str = "PERFECT_SHOT_RANGE";

/// The readable modifiers of one definition: points as they are, percent in millionths.
fn bonuses(semantics: &Value) -> BTreeMap<&'static str, i64> {
    let mut found = BTreeMap::new();
    for modifier in at(semantics, &["skill_modifiers", "modifiers"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(kind) = COMBAT_BONUSES
            .iter()
            .map(|(kind, _)| *kind)
            .chain(SKILL_BONUSES)
            .chain([SPEED, PERFECT_SHOT_RANGE])
            .find(|kind| modifier["kind"].as_str() == Some(kind))
        else {
            continue;
        };
        let value = &modifier["parameter"]["value"]["value"];
        let percent = value["numerator"]
            .as_i64()
            .zip(value["denominator"].as_i64());
        *found.entry(kind).or_default() += value.as_i64().unwrap_or_else(|| {
            percent.map_or(0, |(numerator, denominator)| {
                numerator * 10_000 / denominator.max(1)
            })
        });
    }
    found.retain(|_, value| *value != 0);
    found
}

/// The number or the truth of one modifier.
fn modifier(semantics: &Value, kind: &str) -> Option<u64> {
    let modifiers = at(semantics, &["skill_modifiers", "modifiers"])?.as_array()?;
    let found = modifiers
        .iter()
        .find(|modifier| modifier["kind"].as_str() == Some(kind))?;
    let value = &found["parameter"]["value"]["value"];
    value
        .as_u64()
        .or_else(|| value.as_bool().map(u64::from))
        .filter(|value| *value != 0)
}

fn transform_target(semantics: &Value, kind: &str) -> Option<u32> {
    at(semantics, &["use_transform"])?
        .get("targets")?
        .as_array()?
        .iter()
        .filter(|target| target["kind"] == kind)
        .find_map(|target| id(&at(target, &["target"])?["key"]))
}

/// One served definition; `None` for an Item that nobody can carry.
fn item(id: u32, semantics: &Value, uses: &BTreeMap<u32, &str>) -> Option<Item> {
    if at(semantics, &["physical", "pickupable"])?.as_bool() != Some(true) {
        return None;
    }
    let number = |path: &[&str]| at(semantics, path).and_then(Value::as_i64).unwrap_or(0);
    let size = |path: &[&str]| at(semantics, path).and_then(Value::as_u64).unwrap_or(0);
    let pattern = at(semantics, &["equipment", "patterns"])
        .and_then(Value::as_array)
        .and_then(|patterns| patterns.first());
    let mut absorb = BTreeMap::new();
    for resistance in at(semantics, &["protection", "resistances"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(stat) = resistance["kind"].as_str().and_then(absorb_stat) else {
            continue;
        };
        let part = |key| at(resistance, &["percent"])?.get(key)?.as_i64();
        if let (Some(numerator), Some(denominator)) = (part("numerator"), part("denominator")) {
            *absorb.entry(stat as u8).or_default() += numerator * 10_000 / denominator.max(1);
        }
    }
    absorb.retain(|_, value| *value != 0);
    let consumption = at(semantics, &["consumption"]);
    let kind = consumption.and_then(|value| value["kind"].as_str());
    let potion = consumption.filter(|_| kind == Some("POTION")).map(|value| {
        ["HEALTH", "MANA"].map(|resource| {
            value["value"]["restores"]
                .as_array()?
                .iter()
                .find(|restore| restore["resource"].as_str() == Some(resource))
                .and_then(|restore| Some((restore["min"].as_u64()?, restore["max"].as_u64()?)))
        })
    });
    Some(Item {
        id,
        name: at(semantics, &["presentation", "name"])
            .and_then(Value::as_str)
            .map(str::to_owned),
        weight: size(&["physical", "weight"]),
        stackable: at(semantics, &["stack", "stackable"]).and_then(Value::as_bool) == Some(true),
        movable: at(semantics, &["physical", "movable"]).and_then(Value::as_bool) == Some(true),
        slot: pattern
            .and_then(|pattern| at(pattern, &["primary_slot"])?.as_str())
            .and_then(slot),
        level: pattern
            .and_then(|pattern| at(pattern, &["level"])?.as_u64())
            .unwrap_or(0),
        vocations: pattern
            .and_then(|pattern| at(pattern, &["vocations"])?.as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            // Crystal's potion script names these drinkers; the definitions do not.
            .chain(match id {
                23373 => Some("SORCERER"),
                23374 => Some("PALADIN"),
                _ => None,
            })
            .map(str::to_owned)
            .collect(),
        attack: number(&["weapon", "attack"]),
        elemental: at(semantics, &["weapon", "elemental"])
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|element| at(element, &["points"])?.as_i64())
            .sum(),
        melee: at(semantics, &["weapon", "weapon_type"])
            .and_then(Value::as_str)
            .is_some_and(|kind| matches!(kind, "AXE" | "CLUB" | "FIST" | "SWORD")),
        armed: at(semantics, &["weapon", "weapon_type"]).is_some(),
        defense: number(&["weapon", "defense"]),
        extra_defense: number(&["weapon", "extra_defense"]),
        armor: number(&["protection", "armor"]),
        absorb,
        bonuses: bonuses(semantics),
        invisible: modifier(semantics, "INVISIBILITY").is_some(),
        mana_shield: modifier(semantics, "MANA_SHIELD").is_some(),
        regeneration: [["HEALTH_GAIN", "HEALTH_TICKS"], ["MANA_GAIN", "MANA_TICKS"]]
            .map(|[gain, ticks]| modifier(semantics, gain).zip(modifier(semantics, ticks))),
        charges: size(&["charges", "count"]),
        duration: size(&["temporal", "duration"]),
        capacity: size(&["container", "capacity"]),
        food: kind == Some("FOOD"),
        food_seconds: consumption
            .filter(|_| kind == Some("FOOD"))
            .and_then(|c| c["value"]["regeneration_seconds"].as_u64()),
        transform: transform_target(semantics, "USE"),
        rotated: transform_target(semantics, "ROTATE"),
        flask: consumption
            .filter(|_| kind == Some("POTION"))
            .and_then(|c| self::id(&at(&c["value"], &["empty_flask"])?["key"])),
        potion,
        // The magical watch (112) answers only during its quest, on two tiles.
        action: uses.get(&id) == Some(&"action") && id != 112,
        rune: uses.get(&id) == Some(&"rune"),
    })
}

impl Item {
    /// The vocation whose batch holds this Item: the first that may wear it, else the Knight.
    fn vocation(&self) -> &str {
        self.vocations
            .iter()
            .map(String::as_str)
            .find(|name| PROFILES.iter().any(|(vocation, _)| vocation == name))
            .unwrap_or("KNIGHT")
    }

    /// What LOOK must show of the Item from one step away.
    fn look_parts(&self, count: u32) -> Vec<String> {
        let mut parts: Vec<String> = match &self.name {
            // A stack is shown in the plural: every word keeps its stem ("teeth" keeps the "t").
            Some(name) if count > 1 => name
                .split(' ')
                .map(|word| word.strip_suffix("ooth").unwrap_or(word))
                .map(|word| word.chars().take(word.chars().count().max(3) - 2).collect())
                .collect(),
            name => name.iter().cloned().collect(),
        };
        if self.attack != 0 {
            parts.push(format!("Atk:{}", self.attack));
        }
        if self.defense != 0 || self.extra_defense != 0 {
            parts.push(format!("Def:{}", self.defense));
        }
        if self.armor != 0 {
            parts.push(format!("Arm:{}", self.armor));
        }
        if self.capacity != 0 {
            parts.push(format!("Vol:{}", self.capacity));
        }
        if self.charges != 0 {
            parts.push(format!("Maximum charges: {}.", self.charges));
        }
        if self.duration != 0 {
            parts.push(format!("Full duration: {} seconds.", self.duration / 1_000));
        }
        let weight = self.weight * u64::from(count);
        if weight != 0 {
            parts.push(format!(" {}.{:02} oz", weight / 100, weight % 100));
        }
        parts
    }

    fn for_none_only(&self) -> bool {
        self.vocations.len() == 1 && self.vocations.contains("NONE")
    }

    fn count(&self) -> u32 {
        if self.stackable { 2 } else { 1 }
    }
}

fn crystal_uses() -> BTreeMap<u32, &'static str> {
    let use_with: BTreeSet<u32> = USE_WITH
        .lines()
        .filter_map(|line| line.parse().ok())
        .collect();
    CRYSTAL
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let id = fields.next()?.parse().ok()?;
            fields.next()?;
            Some((id, fields.next()?))
        })
        .filter(|(id, kind)| *kind != "action" || !use_with.contains(id))
        .collect()
}

fn id(key: &Value) -> Option<u32> {
    key.as_str()?
        .strip_prefix("oteryn:item.tibia.i")?
        .parse()
        .ok()
}

/// Every Item somebody can carry, by id: the served profile and its later update, and the source
/// definition where they leave a section unknown.
fn census(definitions: &Path) -> TestResult<BTreeMap<u32, Item>> {
    let records = |path: &Path| -> TestResult<Vec<Value>> {
        let mut file: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        match file["records"].take() {
            Value::Array(records) => Ok(records),
            _ => Err(format!("{} has no records", path.display()).into()),
        }
    };
    let mut served = BTreeMap::new();
    for name in ["spell-native-profiles.json", "srx1-item-updates.json"] {
        for mut record in records(&definitions.join(name))? {
            let Some(id) = id(&record["production_binding"]["target"]["key"]) else {
                continue;
            };
            let materializable = record["admission"]["materializable"].as_bool() == Some(true);
            served.insert(id, (materializable, record["semantics"].take()));
        }
    }
    let uses = crystal_uses();
    let mut items = BTreeMap::new();
    for shard in std::fs::read_dir(definitions)? {
        let path = shard?.path();
        let named = path.file_name().and_then(std::ffi::OsStr::to_str);
        if !named.is_some_and(|name| name.starts_with("items-") && name.ends_with(".json")) {
            continue;
        }
        for mut record in records(&path)? {
            let definition = &mut record["definition"];
            let Some(id) = id(&definition["identity"]["key"]) else {
                continue;
            };
            let Some((true, native)) = served.get_mut(&id) else {
                continue;
            };
            if let (Some(native), Some(source)) = (
                native.as_object_mut(),
                definition["semantics"].as_object_mut(),
            ) {
                for (section, value) in std::mem::take(source) {
                    let native = native.entry(section).or_insert(Value::Null);
                    if native.is_null() || native["state"] == "UNKNOWN" {
                        *native = value;
                    }
                }
            }
            if let Some(item) = item(id, native, &uses) {
                items.insert(id, item);
            }
        }
    }
    Ok(items)
}

fn batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(value) = value else {
        return Ok((0, LOGIN));
    };
    value
        .split_once(':')
        .and_then(|(start, len)| Some((start.parse().ok()?, len.parse().ok()?)))
        .filter(|&(_, len)| len != 0)
        .ok_or_else(|| format!("invalid {BATCH_VARIABLE}={value:?}, expected start:len").into())
}

/// The combat page as a player opens it: a page refused without a word is opened again, and the
/// refusal is printed.
async fn open_tab(
    client: &mut DevClientSession,
    tab: CharacterTab,
) -> TestResult<oteryn_protocol_oteryn::cyclopedia_character::combat::CombatStats> {
    let mut attempts = 0;
    loop {
        attempts += 1;
        match full_row_c03::tab(client, tab).await {
            Err(error) if attempts < 10 => {
                evidence(&format!(
                    "item_sweep page refused attempt={attempts} {error}"
                ));
                client.service_liveness(Duration::from_secs(1)).await?;
            }
            result => return result,
        }
    }
}

#[derive(Default)]
struct Tally {
    pass: usize,
    failed: BTreeMap<&'static str, Vec<u32>>,
}

impl Tally {
    /// Print a failed step at once; the passed ones are only counted.
    fn row<T>(&mut self, id: u32, step: &'static str, result: TestResult<T>) -> Option<T> {
        match result {
            Ok(value) => {
                self.pass += 1;
                Some(value)
            }
            Err(error) => {
                self.failed.entry(step).or_default().push(id);
                evidence(&format!(
                    "IS.i{id}.{step} status=FAIL observed={:?}",
                    error.to_string()
                ));
                None
            }
        }
    }
}

/// Full charges of every carried Item that does not stack, by Item id.
pub(super) fn full_charges(definitions: &Path) -> TestResult<BTreeMap<u32, u64>> {
    Ok(census(definitions)?
        .into_values()
        .filter(|item| !item.stackable && item.charges != 0)
        .map(|item| (item.id, item.charges))
        .collect())
}

pub(super) async fn run(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let (start, len) = batch(std::env::var(BATCH_VARIABLE).ok().as_deref())?;
    let vocation = std::env::var(VOCATION_VARIABLE)
        .unwrap_or_else(|_| "knight".to_owned())
        .to_ascii_uppercase();
    let (_, profile) = *PROFILES
        .iter()
        .find(|(name, _)| *name == vocation)
        .ok_or_else(|| format!("unknown {VOCATION_VARIABLE}={vocation}"))?;
    let definitions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/items/definitions");
    let census = census(&definitions)?;
    let index = provisioning::item_index()?;
    let items: Vec<&Item> = census
        .values()
        .filter(|item| item.vocation() == vocation)
        .collect();
    let selected: Vec<&Item> = items.iter().copied().skip(start).take(len).collect();
    evidence(&format!(
        "item_sweep census vocation={vocation} total={} start={start} selected={}",
        items.len(),
        selected.len()
    ));
    if selected.is_empty() {
        return Err(format!("{BATCH_VARIABLE} selects none of {} Items", items.len()).into());
    }
    character_prep::declare_seeded(
        "item_sweep",
        "level-1000,granted-items,low-health-and-mana",
        "the Items are under test, not the way to them",
    );
    character_prep::prepare_build(clients, CHARACTER, LEVEL, profile).await?;
    let mut sweep = Sweep {
        clients,
        world,
        forms: census
            .values()
            .filter_map(|item| {
                let key = provisioning::item_reference(&index, item.id).ok()?;
                Some((key, item))
            })
            .collect(),
        index,
        tally: Tally::default(),
        kit: None,
        path: Vec::new(),
        walked: 0,
        strayed: false,
        fed: false,
        hungry: Vec::new(),
    };
    let started = std::time::Instant::now();
    let mut queue: std::collections::VecDeque<Vec<&Item>> =
        selected.chunks(LOGIN).map(<[&Item]>::to_vec).collect();
    let (mut lost, mut broken) = (0, 0);
    while let Some(group) = queue.pop_front() {
        verdict::Harness::global().progress("item-sweep-login");
        let budget = Duration::from_secs(600);
        match verdict::indexed_timeout(budget, verdict::observe(sweep.login(&group))).await {
            Ok(Ok(Granted::Yes)) => {
                lost = 0;
                let left: Vec<_> = group
                    .iter()
                    .copied()
                    .filter(|item| sweep.hungry.contains(&item.id))
                    .collect();
                if !left.is_empty() {
                    queue.push_front(left);
                }
            }
            Ok(Ok(Granted::No(error))) => {
                // One Item that the node cannot make refuses the whole request.
                if let [item] = group[..] {
                    sweep.tally.row::<()>(item.id, "grant", Err(error.into()));
                } else {
                    halve(&mut queue, &group);
                }
            }
            outcome => {
                let error = match outcome {
                    Ok(Err(error)) => error.to_string(),
                    _ => format!("deadline exceeded ({}s)", budget.as_secs()),
                };
                // The server can end a session some seconds after the Item that broke it, so the
                // group is halved until that Item stands alone.
                if let [item] = group[..] {
                    sweep.tally.row::<()>(item.id, "session", Err(error.into()));
                } else {
                    let ids: Vec<_> = group.iter().map(|item| item.id).collect();
                    evidence(&format!(
                        "item_sweep session status=FAIL ids={ids:?} observed={error:?}"
                    ));
                    broken += 1;
                    halve(&mut queue, &group);
                }
                lost += 1;
                if lost == 30 {
                    evidence(&format!("item_sweep stopped open={}", queue.len()));
                    break;
                }
            }
        }
    }
    let open: usize = queue.iter().map(Vec::len).sum();
    let mut tally = sweep.tally;
    for (step, ids) in &mut tally.failed {
        // A halved group tests its Items again.
        ids.sort_unstable();
        ids.dedup();
        evidence(&format!(
            "item_sweep failed step={step} count={} ids={ids:?}",
            ids.len()
        ));
    }
    let failed: usize = tally.failed.values().map(Vec::len).sum();
    evidence(&format!(
        "item_sweep summary vocation={vocation} start={start} selected={} open={open} steps_pass={} steps_fail={failed} lost_sessions={broken} seconds={:.1}",
        selected.len(),
        tally.pass,
        started.elapsed().as_secs_f64()
    ));
    if failed > 0 || open > 0 || broken > 0 {
        return Err(format!(
            "item sweep: {failed} FAIL steps, {broken} lost sessions, {open} Items not reached"
        )
        .into());
    }
    Ok(())
}

/// Test both halves of a group next.
fn halve<'a>(queue: &mut std::collections::VecDeque<Vec<&'a Item>>, group: &[&'a Item]) {
    let (left, right) = group.split_at(group.len() / 2);
    queue.push_front(right.to_vec());
    queue.push_front(left.to_vec());
}

enum Granted {
    Yes,
    No(String),
}

struct Sweep<'a> {
    clients: &'a SeamClients<'a>,
    world: &'a BundleWorld,
    index: crate::content::item_ref::ItemDefinitionIndex,
    /// Every Item by its reference on the wire: a worn ring has another one.
    forms: BTreeMap<NonZeroU32, &'a Item>,
    tally: Tally,
    /// The naked character has dropped its first kit.
    kit: Option<()>,
    /// The street along which the tested Items are left behind.
    path: Vec<StepDirection>,
    walked: usize,
    /// No step leads on from where the character stands: the next login starts in the town.
    strayed: bool,
    /// This login's character has eaten.
    fed: bool,
    /// The foods that a full character has left for a later login.
    hungry: Vec<u32>,
}

/// The answer to a USE that is no failure in itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Used {
    Done,
    /// "You are full."
    Full,
}

impl Sweep<'_> {
    /// Get the Items, come back with little health and mana, and test each of them.
    async fn login(&mut self, group: &[&Item]) -> TestResult<Granted> {
        let grants: Vec<_> = group.iter().map(|item| (item.id, item.count())).collect();
        if self.strayed {
            character_prep::place_released_character(
                self.clients,
                CHARACTER,
                "item_sweep",
                TOWN,
                "back-to-the-street",
            )
            .await?;
            self.strayed = false;
            self.path.clear();
            self.walked = 0;
        }
        let mut client = self.connect().await?;
        if self.kit.is_none() {
            self.undress(&mut client).await?;
            self.kit = Some(());
        }
        // A login that broke off left its Items in the backpack.
        self.drop_all(&mut client).await?;
        let granted = character_prep::grant_items(&client, &grants).await;
        harness_support::seed_logout(&mut client).await?;
        drop(client);
        if let Err(error) = granted {
            return Ok(Granted::No(error.to_string()));
        }
        self.weaken().await?;
        self.fed = false;
        self.hungry.clear();
        let mut client = self.connect().await?;
        // The Items of the login before lie where the character stands.
        self.next_tile(&mut client).await?;
        for item in group {
            self.try_item(&mut client, item).await?;
        }
        self.next_tile(&mut client).await?;
        self.drop_all(&mut client).await?;
        harness_support::seed_logout(&mut client).await?;
        Ok(Granted::Yes)
    }

    async fn connect(&self) -> TestResult<DevClientSession> {
        connect_character(self.clients, 0x15, CHARACTER).await
    }

    /// A released character with little health and mana, so that a potion shows its whole effect.
    async fn weaken(&self) -> TestResult {
        wait_character_released(self.clients, CHARACTER).await?;
        let mut database = sqlx::PgConnection::connect(self.clients.url).await?;
        let changed = sqlx::query(
            "UPDATE game_character_last_positions SET health = 50, mana = 0,
                 rest = CASE WHEN rest IS NULL THEN NULL
                     ELSE ARRAY[rest[1], 0, rest[3], rest[4]] END,
                 write_sequence = write_sequence + 1
             WHERE character_id = encode($1, 'hex')::uuid AND world_id = encode($2, 'hex')::uuid",
        )
        .bind(self.clients.characters[CHARACTER].as_slice())
        .bind(self.clients.world.as_slice())
        .execute(&mut database)
        .await?
        .rows_affected();
        full_row_a17::require(changed == 1, ("weakened characters", changed))
    }

    async fn try_item(&mut self, client: &mut DevClientSession, item: &Item) -> TestResult {
        let key = provisioning::item_reference(&self.index, item.id)?;
        let Some(entry) = self.tally.row(
            item.id,
            "carried",
            carried(client, key)
                .filter(|entry| {
                    let held = entry.count.get();
                    // Potions drunk earlier in this session leave their flasks on this stack.
                    held == item.count() || (FLASKS.contains(&item.id) && held > item.count())
                })
                .ok_or_else(|| format!("not carried: {:?}", carried(client, key)).into()),
        ) else {
            return Ok(());
        };
        if item.charges != 0 && item.slot.is_some() {
            let inspected = step(async {
                use oteryn_protocol_oteryn::timed_item::{TimedAction, TimedDisposition};
                let fresh =
                    full_row_i05::timed_command(client, TimedAction::Inspect, entry.handle, 0)
                        .await?;
                full_row_a17::require(
                    fresh.disposition == TimedDisposition::Ok
                        && !fresh.retired
                        && fresh.charges.map(u64::from) == Some(item.charges),
                    ("fresh charges", item.charges, fresh),
                )
            })
            .await?;
            self.tally.row(item.id, "charges", inspected);
        }
        let looked = step(look(client, item, entry.handle, entry.count.get())).await?;
        self.tally.row(item.id, "look", looked);
        if item.capacity != 0 {
            let opened = step(async {
                let view = full_e2ef3::e2ei_a::open_container(client, entry.handle).await?;
                full_row_a17::require(
                    u64::from(view.capacity) == item.capacity,
                    ("container size", view.capacity, item.capacity),
                )
            })
            .await?;
            self.tally.row(item.id, "open", opened);
        }
        if let Some(slot) = item.slot {
            let worn = step(wear(client, item, &self.forms, key, slot)).await?;
            self.tally.row(item.id, "wear", worn);
        }
        if item.id == FRAGILE {
            let used = step(use_it(client, item, key, entry.handle, &self.index)).await?;
            self.tally.row(
                item.id,
                "use",
                used.and_then(|used| full_row_a17::require(used == Used::Done, used)),
            );
            let entry = carried(client, key).ok_or("fragile Item gone after its USE")?;
            let broken = step(shatter(client, &entry)).await?;
            self.tally.row(item.id, "shatter", broken);
            return Ok(());
        }
        // An Item that nobody can move has no way to the ground.
        if item.movable
            && let Some(entry) = carried(client, key)
        {
            self.on_the_ground(client, item, entry).await?;
        }
        // Wearing and the ground can give the Item another handle or form.
        let Some(entry) = carried(client, key) else {
            self.tally.row::<()>(
                item.id,
                "kept",
                Err("the Item is gone after wearing or the ground".into()),
            );
            return Ok(());
        };
        let used = step(use_it(client, item, key, entry.handle, &self.index)).await?;
        if matches!(used, Ok(Used::Full)) && self.fed {
            // The foods before it filled this login's stomach: eat it in a later one.
            self.hungry.push(item.id);
            return Ok(());
        }
        self.fed |= item.food;
        self.tally.row(
            item.id,
            "use",
            used.and_then(|used| full_row_a17::require(used == Used::Done, used)),
        );
        Ok(())
    }

    /// What a player does with an Item on the ground, and back into the backpack: a USE can
    /// consume or change it, so this comes before the USE.
    async fn on_the_ground(
        &mut self,
        client: &mut DevClientSession,
        item: &Item,
        entry: ItemEntry,
    ) -> TestResult {
        let here = client.world_spatial().actor_position;
        let at = WorldTilePosition {
            x: here.x,
            y: here.y,
            floor: here.floor,
        };
        let before: Vec<ItemHandle> = ground(client, at)
            .into_iter()
            .map(|(handle, _)| handle)
            .collect();
        let held = quantity(inventory(client)?, entry.item_definition_ref);
        let dropped = step(drop_at(client, &entry, at, &before)).await?;
        let stack = (entry.item_definition_ref, held);
        let Some(handle) = self.tally.row(item.id, "ground", dropped) else {
            // It can lie there all the same: the later steps need it back.
            if ground(client, at)
                .iter()
                .any(|(handle, _)| !before.contains(handle))
            {
                let taken = step(pick_up(client, at, &before, stack)).await?;
                self.tally.row(item.id, "pickup", taken);
            }
            return Ok(());
        };
        let looked = step(ground_look(client, item, handle, entry.count.get())).await?;
        self.tally.row(item.id, "ground-look", looked);
        let listed = step(browse_lists(client, at, &entry)).await?;
        self.tally.row(item.id, "browse", listed);
        if item.rotated.is_some() {
            match rotation_cycle(&self.forms, item, entry.item_definition_ref) {
                Some(cycle) => {
                    let turned = step(turn_around(client, at, handle, &cycle)).await?;
                    self.tally.row(item.id, "rotate", turned);
                }
                // The authored rotation does not lead back, so it cannot be undone here.
                None => evidence(&format!(
                    "item_sweep rotate todo id={} cause=no-authored-way-back",
                    item.id
                )),
            }
        }
        let taken = step(pick_up(client, at, &before, stack)).await?;
        self.tally.row(item.id, "pickup", taken);
        Ok(())
    }

    /// Take the first kit off and leave it behind: the combat pages then show one Item alone.
    async fn undress(&mut self, client: &mut DevClientSession) -> TestResult {
        let worn: Vec<_> = inventory(client)?
            .equipment
            .iter()
            .map(|entry| entry.item.handle)
            .collect();
        for handle in worn {
            let outcome = put(client, handle, ItemMoveDestination::MainBackpack).await?;
            full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("undress", outcome))?;
        }
        Ok(())
    }

    /// Leave every carried Item on the character's own tile.
    async fn drop_all(&mut self, client: &mut DevClientSession) -> TestResult {
        let here = client.world_spatial().actor_position;
        let at = WorldTilePosition {
            x: here.x,
            y: here.y,
            floor: here.floor,
        };
        let entries = inventory(client)?.entries.clone();
        let mut kept = 0;
        for entry in entries {
            let outcome = put(client, entry.handle, ItemMoveDestination::Ground(at)).await?;
            if outcome == ItemMoveOutcome::Moved {
                self.tally.pass += 1;
                continue;
            }
            kept += 1;
            let key = entry.item_definition_ref;
            let id = self.forms.get(&key).map_or(0, |item| item.id);
            evidence(&format!(
                "item_sweep drop status=FAIL id={id} ref={key} observed={outcome:?}"
            ));
            self.tally.failed.entry("drop").or_default().push(id);
        }
        // Eight new Items must fit into the next login's backpack.
        full_row_a17::require(kept + LOGIN < 20, ("the backpack fills up", kept))
    }

    /// One step further down the street, so that the ground does not fill up.
    async fn next_tile(&mut self, client: &mut DevClientSession) -> TestResult {
        for _ in 0..8 {
            if self.walked == self.path.len() {
                let from = tile(client.world_spatial().actor_position)?;
                let standing = visible_blocking_tiles(client);
                self.path = [40_u16, 20, 10, 5]
                    .into_iter()
                    .find_map(|far| {
                        route_avoiding(
                            self.world,
                            from,
                            |at| {
                                at.floor == from.floor
                                    && at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) == far
                            },
                            |at| !standing.contains(&at),
                        )
                    })
                    .ok_or("no way on from here")?;
                self.walked = 0;
            }
            let direction = self.path[self.walked];
            let outcome = client.step(direction).await?;
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
            if outcome.disposition == StepDisposition::Moved {
                self.walked += 1;
                return Ok(());
            }
            // Somebody stands in the way: look for another one.
            self.path.clear();
            self.walked = 0;
        }
        self.strayed = true;
        let at = client.world_spatial().actor_position;
        Err(format!("eight steps in a row were refused at {at:?}").into())
    }
}

/// A failed step keeps the session; a step without an answer in time ends it, because its late
/// reply could be read as the answer to the next one.
async fn step<T>(action: impl Future<Output = TestResult<T>>) -> TestResult<TestResult<T>> {
    match tokio::time::timeout(STEP, action).await {
        Ok(result) => Ok(result),
        Err(_) => Err(format!("no answer within {}s", STEP.as_secs()).into()),
    }
}

fn inventory(client: &DevClientSession) -> TestResult<&CharacterInventory> {
    client.inventory().ok_or_else(|| "no inventory".into())
}

fn carried(client: &DevClientSession, key: NonZeroU32) -> Option<ItemEntry> {
    client
        .inventory()?
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == key)
        .cloned()
}

async fn put(
    client: &mut DevClientSession,
    source: ItemHandle,
    destination: ItemMoveDestination,
) -> TestResult<ItemMoveOutcome> {
    let intent = ItemMoveIntent {
        source,
        destination,
    };
    let (reply, _, _) = character_prep::move_item_unless_busy(client, &intent).await?;
    Ok(reply.outcome)
}

/// The Items on one tile that a player can take, as the map shows them.
fn ground(client: &mut DevClientSession, at: WorldTilePosition) -> Vec<(ItemHandle, MapItem)> {
    client
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|map| map.tiles)
        .filter(|tile| {
            (tile.position.x, tile.position.y, tile.position.floor) == (at.x, at.y, at.floor)
        })
        .flat_map(|tile| tile.items)
        .filter_map(|item| match item.origin {
            MapOrigin::Handle(handle) => Some((handle, item)),
            MapOrigin::BaseOrdinal { .. } | MapOrigin::DisplayOnly => None,
        })
        .collect()
}

/// The whole stack leaves the backpack and lies on the tile. `before` was there already.
async fn drop_at(
    client: &mut DevClientSession,
    entry: &ItemEntry,
    at: WorldTilePosition,
    before: &[ItemHandle],
) -> TestResult<ItemHandle> {
    let key = entry.item_definition_ref;
    let count = entry.count.get();
    let left = quantity(inventory(client)?, key).saturating_sub(u64::from(count));
    let outcome = put(client, entry.handle, ItemMoveDestination::Ground(at)).await?;
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("drop", outcome))?;
    let (handle, shown) =
        character_prep::await_state(client, "dropped Item on its tile", |client, _| {
            ground(client, at).into_iter().find(|(handle, shown)| {
                !before.contains(handle) && shown.definition == MapDefinition::Item(key)
            })
        })
        .await?;
    full_row_a17::require(shown.count == count, ("ground count", count, shown))?;
    character_prep::await_state(
        client,
        "dropped Item gone from the backpack",
        |client, _| (quantity(client.inventory()?, key) == left).then_some(()),
    )
    .await?;
    Ok(handle)
}

/// A fragile Item leaves the backpack and never lies on the tile.
async fn shatter(client: &mut DevClientSession, entry: &ItemEntry) -> TestResult {
    let here = client.world_spatial().actor_position;
    let at = WorldTilePosition {
        x: here.x,
        y: here.y,
        floor: here.floor,
    };
    let key = entry.item_definition_ref;
    let lies = |client: &mut DevClientSession| {
        ground(client, at)
            .iter()
            .filter(|(_, shown)| shown.definition == MapDefinition::Item(key))
            .count()
    };
    let before = lies(client);
    let outcome = put(client, entry.handle, ItemMoveDestination::Ground(at)).await?;
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("shatter", outcome))?;
    character_prep::await_state(
        client,
        "fragile Item gone from the backpack",
        |client, _| (quantity(client.inventory()?, key) == 0).then_some(()),
    )
    .await?;
    client.service_liveness(Duration::from_secs(1)).await?;
    let after = lies(client);
    full_row_a17::require(after == before, ("fragile Item on the tile", before, after))
}

async fn ground_look(
    client: &mut DevClientSession,
    item: &Item,
    handle: ItemHandle,
    count: u32,
) -> TestResult {
    let text = look_sweep::text(
        client,
        oteryn_protocol_oteryn::item_look::ItemLookTarget::Item(handle),
    )
    .await?;
    let missing: Vec<_> = item
        .look_parts(count)
        .into_iter()
        .filter(|part| !text.contains(part.as_str()))
        .collect();
    full_row_a17::require(missing.is_empty(), ("missing", missing, text))
}

/// Browse Field of the tile lists the dropped stack (Crystal `container.cpp:68-78`: every movable
/// Item), and its window closes again.
async fn browse_lists(
    client: &mut DevClientSession,
    at: WorldTilePosition,
    dropped: &ItemEntry,
) -> TestResult {
    let entries = look_sweep::browse(client, at).await?;
    full_row_a17::require(
        entries.iter().any(|entry| {
            entry.item_definition_ref == dropped.item_definition_ref && entry.count == dropped.count
        }),
        ("not in Browse Field", dropped, entries),
    )
}

/// The definitions that Rotate leads through, ending with the first one; `None` without a way
/// back to it.
fn rotation_cycle(
    forms: &BTreeMap<NonZeroU32, &Item>,
    first: &Item,
    key: NonZeroU32,
) -> Option<Vec<NonZeroU32>> {
    let mut cycle = Vec::new();
    let mut current = first;
    // Four directions are the most a figure has.
    for _ in 0..4 {
        let next = current.rotated?;
        let (reference, form) = forms.iter().find(|(_, form)| form.id == next)?;
        cycle.push(*reference);
        if *reference == key {
            return Some(cycle);
        }
        current = *form;
    }
    None
}

/// Rotate the Item on the ground once for each definition of `cycle`.
async fn turn_around(
    client: &mut DevClientSession,
    at: WorldTilePosition,
    handle: ItemHandle,
    cycle: &[NonZeroU32],
) -> TestResult {
    let others: Vec<ItemHandle> = ground(client, at)
        .into_iter()
        .map(|(other, _)| other)
        .filter(|other| *other != handle)
        .collect();
    let mut handle = handle;
    for expected in cycle {
        let payload = rotate::encode(&UseTarget::Item(handle))
            .map_err(|error| format!("rotate encoding: {error:?}"))?;
        let mut attempts = 0;
        loop {
            attempts += 1;
            // The use cooldown is 200 ms.
            client.service_liveness(Duration::from_millis(250)).await?;
            let reply = character_prep::command_unless_busy(
                client,
                rotate::CAPABILITY_ITEM_ROTATE_V1,
                rotate::COMMAND_TYPE_ITEM_ROTATE,
                &payload,
            )
            .await?;
            let answer = rotate::decode_use_result(&reply.payload)
                .map_err(|error| format!("rotate result: {error:?} reply={reply:?}"))?;
            if answer == UseDisposition::Exhausted && attempts < 8 {
                continue;
            }
            full_row_a17::require(
                reply.status == CommandStatus::Accepted && answer == UseDisposition::Committed,
                ("rotate", answer, reply.status),
            )?;
            break;
        }
        handle = character_prep::await_state(client, "rotated Item on its tile", |client, _| {
            ground(client, at)
                .into_iter()
                .find(|(other, shown)| {
                    !others.contains(other) && shown.definition == MapDefinition::Item(*expected)
                })
                .map(|(handle, _)| handle)
        })
        .await?;
    }
    Ok(())
}

/// Everything that is new on the tile since `before` goes back into the backpack, which then
/// holds the `held` count again.
async fn pick_up(
    client: &mut DevClientSession,
    at: WorldTilePosition,
    before: &[ItemHandle],
    held: (NonZeroU32, u64),
) -> TestResult {
    let new: Vec<ItemHandle> = ground(client, at)
        .into_iter()
        .map(|(handle, _)| handle)
        .filter(|handle| !before.contains(handle))
        .collect();
    full_row_a17::require(!new.is_empty(), "nothing to pick up")?;
    for handle in new {
        let outcome = put(client, handle, ItemMoveDestination::MainBackpack).await?;
        full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("pickup", outcome))?;
    }
    character_prep::await_state(client, "picked up Item in the backpack", |client, _| {
        (quantity(client.inventory()?, held.0) == held.1).then_some(())
    })
    .await?;
    character_prep::await_state(client, "picked up Item gone from the tile", |client, _| {
        ground(client, at)
            .iter()
            .all(|(handle, _)| before.contains(handle))
            .then_some(())
    })
    .await
}

async fn look(
    client: &mut DevClientSession,
    item: &Item,
    handle: ItemHandle,
    count: u32,
) -> TestResult {
    let text = full_row_a04::item_text(client, handle).await?;
    let missing: Vec<_> = item
        .look_parts(count)
        .into_iter()
        .filter(|part| !text.contains(part.as_str()))
        .collect();
    full_row_a17::require(missing.is_empty(), ("missing", missing, text))
}

/// Armour, attack, defence and the seven protections as the Cyclopedia shows them.
async fn combat(client: &mut DevClientSession) -> TestResult<BTreeMap<u8, i64>> {
    let offence = open_tab(client, CharacterTab::Offence).await?;
    let defence = open_tab(client, CharacterTab::Defence).await?;
    let mut page = BTreeMap::from([(
        Stat::AttackEquipment as u8,
        offence.get(Stat::AttackEquipment).unwrap_or(0),
    )]);
    for stat in [Stat::Armor, Stat::DefenceEquipment]
        .into_iter()
        .chain(ABSORBS)
    {
        page.insert(stat as u8, defence.get(stat).unwrap_or(0));
    }
    Ok(page)
}

/// The numbers that a player reads elsewhere: skills, speed and the other combat pages.
async fn readable(client: &mut DevClientSession) -> TestResult<BTreeMap<&'static str, i64>> {
    use oteryn_protocol_oteryn::{cyclopedia_character as wire, skill_display};
    let offence = open_tab(client, CharacterTab::Offence).await?;
    let defence = open_tab(client, CharacterTab::Defence).await?;
    let shown = |stat: Stat| offence.get(stat).or_else(|| defence.get(stat)).unwrap_or(0);
    let mut page: BTreeMap<_, _> = COMBAT_BONUSES
        .iter()
        .map(|(kind, stat)| (*kind, shown(*stat)))
        .collect();
    let (range, damage) = (1_i64..)
        .zip(PERFECT_SHOTS.map(shown))
        .find(|(_, damage)| *damage != 0)
        .unwrap_or((0, 0));
    page.insert("PERFECT_SHOT_DAMAGE", damage);
    page.insert(PERFECT_SHOT_RANGE, range);
    // The live levels are an optional part of the reply: the server leaves them out while the
    // character's state is held, so only an answer that stays without them is a defect.
    let mut asked = 0;
    let levels = loop {
        let reply = client
            .session_mut()
            .settled_reply(
                skill_display::CAPABILITY_SKILL_DISPLAY_V1,
                skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
                &[],
            )
            .await?;
        // Under load the query is also refused without a word, as the combat pages are.
        let display = skill_display::SkillDisplay::decode(&reply.payload);
        if let Some(levels) = display.as_ref().and_then(|display| display.current_levels) {
            break levels;
        }
        asked += 1;
        evidence(&format!(
            "item_sweep skills refused attempt={asked} status={:?} empty={}",
            reply.status,
            reply.payload.is_empty()
        ));
        if asked == 6 {
            return Err(format!("no live skills in {asked} answers").into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    page.extend(SKILL_BONUSES.into_iter().zip(levels.map(i64::from)));
    // The speed is left out of a reply in the same way.
    asked = 0;
    let speed = loop {
        let reply = client
            .session_mut()
            .settled_reply(
                wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[CharacterTab::GeneralStats as u8, 0, 0, 1],
            )
            .await?;
        let suffix = reply.payload.len().checked_sub(5);
        let speed = suffix
            .filter(|_| general_stats::selected(client).movement_speed)
            .and_then(|from| wire::MovementSpeed::decode_suffix(&reply.payload[from..]).ok()?);
        if let Some(speed) = speed {
            break speed;
        }
        asked += 1;
        evidence(&format!(
            "item_sweep speed refused attempt={asked} status={:?} bytes={}",
            reply.status,
            reply.payload.len()
        ));
        if asked == 6 {
            return Err(format!("no live speed in {asked} answers").into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    page.insert(SPEED, i64::from(speed.current));
    Ok(page)
}

/// The status bar entries of worn Items, with the milliseconds they have left.
async fn worn_status(client: &mut DevClientSession) -> TestResult<BTreeMap<u8, i64>> {
    use oteryn_protocol_oteryn::condition_status as wire;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CONDITION_STATUS_V1,
            wire::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    let status = wire::ConditionStatus::decode(&reply.payload)
        .ok_or_else(|| format!("no status bar: {:?}", reply.status))?;
    Ok(status
        .conditions
        .into_iter()
        .filter(|entry| {
            matches!(entry.icon, INVISIBLE | MANA_SHIELD | REGENERATING) && entry.sub_id == 0
        })
        .map(|entry| (entry.icon, entry.remaining_ms))
        .collect())
}

/// Health and mana that come back during two ticks of the worn Item.
async fn restored(client: &mut DevClientSession, ticks: u64) -> TestResult<[u64; 2]> {
    let before = pool(client)?;
    client
        .service_liveness(Duration::from_millis(2 * ticks + 500))
        .await?;
    let after = pool(client)?;
    Ok([0, 1].map(|resource| after[resource].saturating_sub(before[resource])))
}

async fn wear(
    client: &mut DevClientSession,
    item: &Item,
    forms: &BTreeMap<NonZeroU32, &Item>,
    key: NonZeroU32,
    slot: EquipmentSlot,
) -> TestResult {
    let bare = combat(client).await?;
    let plain = readable(client).await?;
    let source = carried(client, key).ok_or("not carried")?.handle;
    let outcome = put(client, source, ItemMoveDestination::Equipment(slot)).await?;
    // Items for a character without a vocation are refused to everyone who has one.
    if item.level > u64::from(LEVEL) || item.for_none_only() {
        return full_row_a17::require(
            outcome == ItemMoveOutcome::RequirementNotMet,
            ("level", item.level, &item.vocations, outcome),
        );
    }
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, (slot, outcome))?;
    // The Item can take another form while it is worn (rings, soft boots).
    let worn = character_prep::await_state(client, "item in its slot", |client, _| {
        client
            .inventory()?
            .equipment
            .iter()
            .find(|entry| entry.slot == slot)
            .map(|entry| (entry.item.handle, entry.item.item_definition_ref))
    })
    .await?;
    let (worn, form) = worn;
    let dressed = combat(client).await;
    let gained = readable(client).await;
    let form = forms.get(&form).copied().unwrap_or(item);
    let status = worn_status(client).await;
    let ticks = form.regeneration.iter().flatten().map(|(_, ticks)| *ticks);
    let ticks = ticks.max().filter(|ticks| *ticks <= 10_000);
    let restoring = match ticks {
        Some(ticks) => Some(restored(client, ticks).await),
        None => None,
    };
    let outcome = put(client, worn, ItemMoveDestination::MainBackpack).await?;
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("take off", outcome))?;
    character_prep::await_state(client, "item back in the backpack", |client, _| {
        carried(client, key)
    })
    .await?;
    let dressed = dressed?;
    let shown = |stat: Stat| *dressed.get(&(stat as u8)).unwrap_or(&0);
    let added = |stat: Stat| shown(stat) - bare.get(&(stat as u8)).unwrap_or(&0);
    // Crystal's Player::getArmor counts no armour of an Item in a hand.
    let hand = matches!(slot, EquipmentSlot::RightHand | EquipmentSlot::LeftHand);
    let armor = if hand { 0 } else { item.armor };
    let mut values = vec![(Stat::Armor, added(Stat::Armor), armor)];
    // The hands show the Item itself: bare fists have an attack and a defence of their own.
    if slot == EquipmentSlot::RightHand && item.melee {
        let attack = item.attack + item.elemental;
        values.push((Stat::AttackEquipment, shown(Stat::AttackEquipment), attack));
    }
    if hand {
        let defence = item.defense + item.extra_defense;
        // A weapon without defence takes the one of the bare fists away.
        let seen = if item.armed || defence != 0 {
            shown(Stat::DefenceEquipment)
        } else {
            added(Stat::DefenceEquipment)
        };
        values.push((Stat::DefenceEquipment, seen, defence));
    }
    for stat in ABSORBS {
        let authored = item.absorb.get(&(stat as u8)).copied().unwrap_or(0);
        values.push((stat, added(stat), authored));
    }
    values.retain(|(_, shown, authored)| shown != authored);
    full_row_a17::require(values.is_empty(), ("stat, shown, authored", &values))?;
    let after = combat(client).await?;
    full_row_a17::require(after == bare, ("stats stay after taking off", bare, after))?;
    let mut expected = BTreeSet::new();
    if form.mana_shield {
        expected.insert(MANA_SHIELD);
        let removed = worn_status(client).await?;
        full_row_a17::require(
            !removed.contains_key(&MANA_SHIELD),
            ("mana shield after removal", removed),
        )?;
    }
    if form.invisible {
        expected.insert(INVISIBLE);
    }
    if form.regeneration != [None, None] {
        expected.insert(REGENERATING);
    }
    let status = status?;
    full_row_a17::require(
        status.keys().copied().collect::<BTreeSet<_>>() == expected,
        ("status bar", &status, &expected),
    )?;
    for left in status.into_values() {
        // The step itself takes less than its budget.
        let full = i64::try_from(form.duration)?;
        let least = full - i64::try_from(STEP.as_millis())?;
        full_row_a17::require(
            if full == 0 {
                left == -1
            } else {
                (least..=full).contains(&left)
            },
            ("time left", left, full),
        )?;
    }
    if let (Some(worn), Some(ticks)) = (restoring, ticks) {
        let (worn, alone) = (worn?, restored(client, ticks).await?);
        for ((gain, worn), alone) in form.regeneration.iter().zip(worn).zip(alone) {
            // Two ticks were due; the first can have come before the measurement.
            let gain = gain.map_or(0, |(gain, _)| gain);
            full_row_a17::require(
                worn >= alone + gain,
                ("regeneration", gain, worn, "alone", alone),
            )?;
        }
    }
    let gained = gained?;
    let wrong: Vec<_> = gained
        .iter()
        .map(|(kind, value)| {
            let shown = value - plain.get(kind).unwrap_or(&0);
            (*kind, shown, form.bonuses.get(kind).copied().unwrap_or(0))
        })
        .filter(|(_, shown, authored)| shown != authored)
        .collect();
    full_row_a17::require(
        wrong.is_empty(),
        ("bonus, shown, authored", form.id, &wrong),
    )?;
    let after = readable(client).await?;
    full_row_a17::require(
        after == plain,
        ("bonuses stay after taking off", plain, after),
    )
}

fn pool(client: &DevClientSession) -> TestResult<[u64; 2]> {
    Ok(client
        .actor_vitals()
        .map(|vitals| [u64::from(vitals.health), u64::from(vitals.mana)])
        .ok_or("no vitals")?)
}

/// The own natural regeneration while one potion is drunk.
const REGENERATION: u64 = 60;

fn quantity(inventory: &CharacterInventory, key: NonZeroU32) -> u64 {
    inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == key)
        .map(|entry| u64::from(entry.count.get()))
        .sum()
}

fn food_gain_matches(before: i32, after: i32, seconds: u64, elapsed: Duration) -> bool {
    let full = i128::from(before) + i128::from(seconds) * 1_000;
    let spent = full - i128::from(after);
    spent >= 0
        && spent <= i128::from(elapsed.as_secs()) * 1_000 + i128::from(elapsed.subsec_millis()) + 1
}

async fn use_it(
    client: &mut DevClientSession,
    item: &Item,
    key: NonZeroU32,
    handle: ItemHandle,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<Used> {
    let output = item
        .transform
        .or(item.flask)
        .map(|target| provisioning::item_reference(index, target))
        .transpose()?;
    let held = inventory(client)?;
    let source_count = quantity(held, key);
    let output_count = output.map(|target| quantity(held, target));
    let started = tokio::time::Instant::now();
    let food = if item.food_seconds.is_some() {
        Some(full_row_c09::food_remaining(client, None).await?)
    } else {
        None
    };
    let before = pool(client)?;
    // Only what this USE shows may count.
    while client.session_mut().clear_oldest_chat_line() {}
    client.take_events();
    let mut effects = Vec::new();
    let (mut reply, mut disposition, _) =
        character_prep::use_item_unless_busy(client, handle, Duration::from_secs(10)).await?;
    if disposition == UseDisposition::Exhausted {
        client
            .service_liveness(Duration::from_millis(1_100))
            .await?;
        (reply, disposition, _) =
            character_prep::use_item_unless_busy(client, handle, Duration::from_secs(10)).await?;
    }
    // A lamp may name a USE target. The profiles give no separate light level or colour on USE.
    if !item.food && item.potion.is_none() && item.transform.is_none() {
        full_row_a17::require(
            !(item.action || item.rune) || acts(disposition),
            ("Crystal has an action for it", disposition, reply.status),
        )?;
        return Ok(Used::Done);
    }
    if item.food && disposition == UseDisposition::Full {
        return Ok(Used::Full);
    }
    full_row_a17::require(disposition == UseDisposition::Committed, disposition)?;
    if let Some((target, count)) = output.zip(output_count) {
        let what = format!(
            "one {:?} produced by USE of {}",
            item.transform.or(item.flask),
            item.id
        );
        character_prep::await_state(client, &what, |client, events| {
            note_effects(client, events, &mut effects);
            let held = client.inventory()?;
            (quantity(held, target) == count + 1 && quantity(held, key) + 1 == source_count)
                .then_some(())
        })
        .await?;
    }
    if item.transform.is_some() && !item.food && item.potion.is_none() {
        return Ok(Used::Done);
    }
    let left = item.count() - 1;
    character_prep::await_state(client, "one piece consumed", |client, events| {
        note_effects(client, events, &mut effects);
        (carried(client, key).map_or(0, |entry| entry.count.get()) == left).then_some(())
    })
    .await?;
    if let Some((seconds, previous)) = item.food_seconds.zip(food) {
        let remaining = full_row_c09::food_remaining(client, Some(reply.server_sequence)).await?;
        full_row_a17::require(
            food_gain_matches(previous, remaining, seconds, started.elapsed()),
            ("food seconds", seconds, "remaining ms", previous, remaining),
        )?;
    }
    let shown = shown_by_use(client, item, &reply.payload, &mut effects).await;
    let Some(restores) = item.potion else {
        shown?;
        return Ok(Used::Done);
    };
    let after = character_prep::await_state(client, "potion health and mana", |client, _| {
        let now = pool(client).ok()?;
        restores
            .iter()
            .zip(before)
            .zip(now)
            .all(|((range, old), current)| current >= old + range.map_or(0, |(low, _)| low))
            .then_some(now)
    })
    .await?;
    for (resource, ((restore, before), after)) in ["health", "mana"]
        .into_iter()
        .zip(restores.into_iter().zip(before).zip(after))
    {
        let gained = after.saturating_sub(before);
        let (low, high) = restore.unwrap_or((0, 0));
        full_row_a17::require(
            (low..=high + REGENERATION).contains(&gained),
            ("restored", resource, gained, "authored", low, high),
        )?;
    }
    shown?;
    Ok(Used::Done)
}

/// The words that Crystal shows over a character who eats this food.
fn food_speech(id: u32) -> Option<&'static str> {
    FOOD_SPEECH.lines().find_map(|line| {
        let (food, speech) = line.split_once('\t')?;
        (food.parse() == Ok(id)).then_some(speech)
    })
}

/// Adds the magic effects on the own tile.
fn note_effects(client: &DevClientSession, events: Vec<SessionEvent>, effects: &mut Vec<u32>) {
    let here = client.world_spatial().actor_position;
    for event in events {
        let (SessionEvent::Presentation(delta) | SessionEvent::ItemEffects(delta)) = event else {
            continue;
        };
        effects.extend(delta.value.iter().filter_map(|event| match event.kind {
            PresentationEventKind::MagicEffect {
                position,
                effect_id,
                ..
            } if position == here => Some(effect_id),
            _ => None,
        }));
    }
}

/// What the player sees of a meal or a drink: the words over the character and, for a potion that
/// restores health or mana, the blue sparkles. Everything that is missing is in one error.
async fn shown_by_use(
    client: &mut DevClientSession,
    item: &Item,
    reply: &[u8],
    effects: &mut Vec<u32>,
) -> TestResult {
    let words = if item.potion.is_some() {
        Some("Aaaah...")
    } else {
        food_speech(item.id)
    };
    let sparkle = item
        .potion
        .is_some_and(|restores| restores.iter().any(Option::is_some));
    // The client draws a potion's words from the answer, a meal's words from the local chat.
    let answered = client
        .session_mut()
        .decode_use_receipt(reply)
        .ok()
        .and_then(|receipt| receipt.utterance)
        .map(|utterance| utterance.text().to_owned());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut spoken;
    loop {
        let events = client.take_events();
        note_effects(client, events, effects);
        spoken = client
            .chat_log()
            .into_iter()
            .flat_map(|log| log.lines())
            .filter_map(|line| match line {
                ChatLine::Local {
                    mode: ChatSpeechMode::MonsterSay,
                    text,
                    position,
                    ..
                } if *position == client.world_spatial().actor_position => Some(text.clone()),
                _ => None,
            })
            .chain(answered.clone())
            .collect::<Vec<_>>();
        let said = words.is_none_or(|words| spoken.iter().any(|text| text == words));
        if said && (!sparkle || effects.contains(&POTION_EFFECT)) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "USE shows no feedback: words={words:?} spoken={spoken:?} effect={:?} effects={effects:?}",
                sparkle.then_some(POTION_EFFECT)
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// The answer to a USE of an Item that does something: also the one that asks for a target or
/// for a condition that this character does not meet.
fn acts(disposition: UseDisposition) -> bool {
    !matches!(
        disposition,
        UseDisposition::NothingToUse | UseDisposition::Rejected | UseDisposition::StaleState
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantity_counts_only_the_requested_stacks() {
        let entry = ItemEntry {
            appearance_id: 0,
            handle: ItemHandle::MIN,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        let held = CharacterInventory {
            entries: vec![
                entry,
                ItemEntry {
                    handle: ItemHandle::MAX,
                    ..entry
                },
            ],
            ..CharacterInventory::default()
        };
        assert_eq!(quantity(&held, NonZeroU32::MIN), 2);
        assert_eq!(quantity(&held, NonZeroU32::MAX), 0);
    }

    #[test]
    fn food_time_accounts_for_elapsed_time_only() {
        let elapsed = Duration::from_millis(250);
        assert!(food_gain_matches(500, 180_250, 180, elapsed));
        assert!(!food_gain_matches(500, 179_500, 180, elapsed));
        assert!(!food_gain_matches(500, 180_501, 180, elapsed));
    }

    #[test]
    fn only_use_selects_a_transform() {
        let facts = serde_json::json!({"use_transform":{"state":"KNOWN","value":{"targets":[
            {"kind":"EQUIP","target":{"state":"KNOWN","value":{"key":"oteryn:item.tibia.i3051"}}},
            {"kind":"USE","target":{"state":"KNOWN","value":{"key":"oteryn:item.tibia.i3088"}}}
        ]}}});
        assert_eq!(transform_target(&facts, "USE"), Some(3088));
        assert_eq!(transform_target(&Value::Null, "USE"), None);
    }

    fn all() -> TestResult<BTreeMap<u32, Item>> {
        census(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/items/definitions"))
    }

    #[test]
    fn every_food_has_its_words() {
        assert_eq!(food_speech(3577), Some("Munch."));
        assert_eq!(food_speech(3606), Some("Gulp."));
        assert_eq!(food_speech(15795), Some("Phew!"));
        assert_eq!(food_speech(266), None);
        assert_eq!(FOOD_SPEECH.lines().count(), 132);
    }

    #[test]
    fn the_census_reads_slots_values_and_effects() -> TestResult {
        let items = all()?;
        assert!(items.len() > 6_000, "{}", items.len());
        let potion = &items[&266];
        assert_eq!(potion.potion, Some([Some((125, 175)), None]));
        assert_eq!(potion.flask, Some(285));
        assert_eq!(items[&3577].food_seconds, Some(180));
        assert!(potion.stackable);
        assert_eq!(items[&3412].slot, Some(EquipmentSlot::LeftHand));
        assert_eq!(items[&2920].slot, Some(EquipmentSlot::Ammo));
        assert!(items[&2920].action, "Crystal lights a torch on USE");
        assert!(items[&3577].food);
        assert!(items[&3155].rune, "sudden death rune");
        // The worn forms of the ring of healing and of the stealth ring.
        assert_eq!(items[&3100].regeneration[0], Some((6, 6_000)));
        assert!(items[&3086].invisible && items[&3086].duration != 0);
        assert!(items[&3088].mana_shield);
        // A torch is lit without a target, a rope needs one.
        assert!(items[&2920].action && !items[&3003].action);
        assert!(items[&2992].armed && !items[&2920].armed);
        // The four telescopes turn into each other; the statue's authored rotation has no way back.
        assert_eq!(items[&9_619].rotated, Some(9_616));
        let mut forms = BTreeMap::new();
        for id in [9_035, 9_040, 9_616, 9_617, 9_618, 9_619] {
            forms.insert(NonZeroU32::new(id).ok_or("zero id")?, &items[&id]);
        }
        let cycle = |id: u32| Some(rotation_cycle(&forms, &items[&id], NonZeroU32::new(id)?));
        assert_eq!(cycle(9_617).flatten().map(|cycle| cycle.len()), Some(4));
        assert_eq!(cycle(9_035), Some(None));
        assert!(items[&12_669].for_none_only() && !items[&11_686].for_none_only());
        let teeth = items[&10_311].look_parts(2);
        assert!(teeth.iter().any(|part| part == "sabr"), "{teeth:?}");
        Ok(())
    }

    #[test]
    fn every_item_belongs_to_one_vocation() -> TestResult {
        let known: BTreeSet<_> = PROFILES.iter().map(|(name, _)| *name).collect();
        for item in all()?.values() {
            assert!(known.contains(item.vocation()), "{item:?}");
        }
        Ok(())
    }

    #[test]
    fn the_batch_is_a_start_and_a_length() -> TestResult {
        assert_eq!(batch(None)?, (0, LOGIN));
        assert_eq!(batch(Some("8:16"))?, (8, 16));
        assert!(batch(Some("8:0")).is_err() && batch(Some("8")).is_err());
        Ok(())
    }
}
