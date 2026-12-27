//! The rows that the native quest mechanics read, from
//! `content/quests/mechanic-tables/r4_<name>.json`. Each mechanic keeps its rules in its own module.
use super::{
    KEY_PREFIX, callback_gates, callback_permits, carried_step, creature_steps, elemental_arrival,
    elemental_spheres, entry_cooldowns, fire_feathered_native, harm_wards, koshei_amulet,
    lions_rock, live_targets, quest_scripts, rotten_blood, rottin_walls, shared_switches,
    side_passages, source_world_objects, staggers, step_hazards, threatened_dreams, use_starts,
    valid_quest_key, world_callbacks::ground_add,
};
use crate::r4_entries::{R4_MECHANIC_TABLES, parse_rows};
use serde::{Deserialize, Deserializer};
use std::{collections::BTreeSet, sync::OnceLock};

/// A text that lives as long as the process. The alias keeps serde from borrowing it from the
/// document, so a field of this type names `leaked` or `leaked_option`.
pub(super) type Key = &'static str;

fn leak(text: String) -> Key {
    Box::leak(text.into_boxed_str())
}

fn leak_rows<T: 'static>(rows: Vec<T>) -> &'static [T] {
    rows.leak()
}

pub(super) fn leaked<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Key, D::Error> {
    String::deserialize(deserializer).map(leak)
}

pub(super) fn leaked_option<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Key>, D::Error> {
    leaked(deserializer).map(Some)
}

pub(super) fn leaked_rows<'de, D: Deserializer<'de>, T: Deserialize<'de> + 'static>(
    deserializer: D,
) -> Result<&'static [T], D::Error> {
    Vec::deserialize(deserializer).map(leak_rows)
}

/// The key lists that a mechanic asks for by name.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum List {
    /// The creatures whose think applies the Rotten Blood area icons, sorted.
    RottenAreaMinions,
    /// Tracks that the published Rottin Wood definition did not have.
    RottinLaterTracks,
    /// The speakers of the Threatened Dreams dialogue.
    ThreatenedDreamsNpcs,
    /// Transitions that the authored Threatened Dreams journey shares with the native dialogue.
    ThreatenedDreamsShared,
    /// Threatened Dreams tracks without a row read as -1.
    ThreatenedDreamsUnset,
}

impl List {
    const ALL: [Self; 5] = [
        Self::RottenAreaMinions,
        Self::RottinLaterTracks,
        Self::ThreatenedDreamsNpcs,
        Self::ThreatenedDreamsShared,
        Self::ThreatenedDreamsUnset,
    ];

    fn family(self) -> &'static str {
        match self {
            Self::RottenAreaMinions => "creature.",
            Self::RottinLaterTracks | Self::ThreatenedDreamsUnset => "quest-progress/",
            Self::ThreatenedDreamsNpcs => "npc.",
            Self::ThreatenedDreamsShared => "quest-transition/",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyList {
    list: List,
    keys: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Row {
    CallbackGate(callback_gates::CallbackGate),
    CallbackPermit(callback_permits::CallbackPermit),
    CarriedStep(carried_step::Recipe),
    CreatureStep(creature_steps::CreatureStep),
    EntryCooldown(entry_cooldowns::EntryCooldown),
    FireFeatheredOrb(fire_feathered_native::Orb),
    GroundAdd(Box<ground_add::GroundAdd>),
    HarmWard(harm_wards::HarmWard),
    KeyList(KeyList),
    KosheiStatue(koshei_amulet::Statue),
    LightVessel(threatened_dreams::LightVessel),
    LionObject(source_world_objects::LionObject),
    LionTrial(lions_rock::Trial),
    LiveTarget(live_targets::LiveTarget),
    OverlordAltar(elemental_spheres::Altar),
    QuestScript(Box<quest_scripts::Script>),
    ReadyObject(source_world_objects::ReadyObject),
    RottenEssence(rotten_blood::EssenceSource),
    RottenFlame(rotten_blood::flames::FlameSource),
    RottinWall(rottin_walls::Wall),
    SharedGate(shared_switches::Gate),
    SharedSwitch(shared_switches::Recipe),
    SidePassage(side_passages::SidePassage),
    Stagger(staggers::Stagger),
    StepHazard(step_hazards::StepHazard),
    TimedToggle(creature_steps::TimedToggle),
    UseStart(use_starts::UseStart),
}

/// The validated rows by kind, each in the order of the files and their rows.
pub(super) struct Table {
    pub(super) altar_recipes: Vec<elemental_arrival::Recipe>,
    pub(super) altar_rules: Vec<elemental_spheres::SummonRule>,
    pub(super) callback_gates: Vec<callback_gates::CallbackGate>,
    pub(super) callback_permits: Vec<callback_permits::CallbackPermit>,
    pub(super) carried_steps: Vec<carried_step::Recipe>,
    pub(super) creature_steps: Vec<creature_steps::CreatureStep>,
    pub(super) entry_cooldowns: Vec<entry_cooldowns::EntryCooldown>,
    pub(super) fire_feathered_orbs: Vec<fire_feathered_native::Orb>,
    pub(super) ground_adds: Vec<ground_add::GroundAdd>,
    pub(super) harm_wards: Vec<harm_wards::HarmWard>,
    pub(super) koshei_statues: Vec<koshei_amulet::Statue>,
    pub(super) light_vessels: Vec<threatened_dreams::LightVessel>,
    pub(super) lion_objects: Vec<source_world_objects::LionObject>,
    pub(super) lion_trials: Vec<lions_rock::Trial>,
    pub(super) live_targets: Vec<live_targets::LiveTarget>,
    pub(super) quest_scripts: Vec<quest_scripts::Script>,
    pub(super) ready_objects: Vec<source_world_objects::ReadyObject>,
    pub(super) rotten_essences: Vec<rotten_blood::EssenceSource>,
    pub(super) rotten_flames: Vec<rotten_blood::flames::FlameSource>,
    pub(super) rottin_walls: Vec<rottin_walls::Wall>,
    pub(super) shared_gates: Vec<shared_switches::Gate>,
    pub(super) shared_switches: Vec<shared_switches::Recipe>,
    pub(super) side_passages: Vec<side_passages::SidePassage>,
    pub(super) staggers: Vec<staggers::Stagger>,
    pub(super) step_hazards: Vec<step_hazards::StepHazard>,
    pub(super) timed_toggles: Vec<creature_steps::TimedToggle>,
    pub(super) use_starts: Vec<use_starts::UseStart>,
    lists: Vec<(List, Vec<Key>)>,
}

impl Table {
    const fn empty() -> Self {
        Self {
            altar_recipes: Vec::new(),
            altar_rules: Vec::new(),
            callback_gates: Vec::new(),
            callback_permits: Vec::new(),
            carried_steps: Vec::new(),
            creature_steps: Vec::new(),
            entry_cooldowns: Vec::new(),
            fire_feathered_orbs: Vec::new(),
            ground_adds: Vec::new(),
            harm_wards: Vec::new(),
            koshei_statues: Vec::new(),
            light_vessels: Vec::new(),
            lion_objects: Vec::new(),
            lion_trials: Vec::new(),
            live_targets: Vec::new(),
            quest_scripts: Vec::new(),
            ready_objects: Vec::new(),
            rotten_essences: Vec::new(),
            rotten_flames: Vec::new(),
            rottin_walls: Vec::new(),
            shared_gates: Vec::new(),
            shared_switches: Vec::new(),
            side_passages: Vec::new(),
            staggers: Vec::new(),
            step_hazards: Vec::new(),
            timed_toggles: Vec::new(),
            use_starts: Vec::new(),
            lists: Vec::new(),
        }
    }

    pub(super) fn list(&self, wanted: List) -> &[Key] {
        self.lists
            .iter()
            .find(|(list, _)| *list == wanted)
            .map(|(_, keys)| keys.as_slice())
            .unwrap_or_default()
    }

    fn insert(&mut self, row: Row) -> Result<(), String> {
        row.check_keys()?;
        match row {
            Row::CallbackGate(row) => {
                row.check()?;
                if self
                    .callback_gates
                    .iter()
                    .any(|known| known.callback == row.callback)
                {
                    return Err(format!("duplicate callback {}", row.callback));
                }
                self.callback_gates.push(row);
            }
            Row::CallbackPermit(row) => {
                row.check()?;
                if self
                    .callback_permits
                    .iter()
                    .any(|known| known.callback == row.callback)
                {
                    return Err(format!("duplicate callback {}", row.callback));
                }
                self.callback_permits.push(row);
            }
            Row::CarriedStep(row) => self.carried_steps.push(row),
            Row::CreatureStep(row) => {
                row.check()?;
                if self.creature_steps.iter().any(|known| known.key == row.key) {
                    return Err(format!("duplicate key {}", row.key));
                }
                self.creature_steps.push(row);
            }
            Row::EntryCooldown(row) => {
                row.check()?;
                if self
                    .entry_cooldowns
                    .iter()
                    .any(|known| known.callback == row.callback || known.boss_key == row.boss_key)
                {
                    return Err(format!("duplicate callback or boss {}", row.callback));
                }
                self.entry_cooldowns.push(row);
            }
            Row::FireFeatheredOrb(row) => self.fire_feathered_orbs.push(row),
            Row::GroundAdd(row) => {
                row.check()?;
                if self.ground_adds.iter().any(|known| known.key == row.key)
                    || self
                        .ground_adds
                        .iter()
                        .any(|known| known.anchor == row.anchor)
                {
                    return Err(format!("duplicate key or place {}", row.key));
                }
                self.ground_adds.push(*row);
            }
            Row::HarmWard(row) => {
                row.check()?;
                if self
                    .harm_wards
                    .iter()
                    .any(|known| known.key == row.key || known.creature == row.creature)
                {
                    return Err(format!("duplicate key or creature {}", row.key));
                }
                self.harm_wards.push(row);
            }
            Row::KeyList(row) => {
                if self.lists.iter().any(|(list, _)| *list == row.list) {
                    return Err(format!("duplicate list {:?}", row.list));
                }
                let keys: Vec<Key> = row.keys.into_iter().map(leak).collect();
                let mut seen = BTreeSet::new();
                if let Some(key) = keys.iter().find(|key| !seen.insert(**key)) {
                    return Err(format!("duplicate key {key}"));
                }
                self.lists.push((row.list, keys));
            }
            Row::KosheiStatue(row) => self.koshei_statues.push(row),
            Row::LightVessel(row) => self.light_vessels.push(row),
            Row::LionObject(row) => self.lion_objects.push(row),
            Row::LionTrial(row) => self.lion_trials.push(row),
            Row::LiveTarget(row) => {
                row.check()?;
                if self
                    .live_targets
                    .iter()
                    .any(|known| known.callback == row.callback)
                {
                    return Err(format!("duplicate callback {}", row.callback));
                }
                self.live_targets.push(row);
            }
            Row::OverlordAltar(row) => {
                self.altar_recipes.push(elemental_arrival::Recipe {
                    altar: row.altar,
                    corpse: row.corpse,
                    charged: row.charged,
                    creature: row.creature,
                    summon: row.spawn,
                    positions: row.positions,
                });
                let item = |id: u16| leak(format!("oteryn:item.tibia.i{id}"));
                self.altar_rules.push(elemental_spheres::SummonRule {
                    key: row.key,
                    altar: item(row.altar),
                    corpse: item(row.corpse),
                    charged: item(row.charged),
                    creature: row.creature,
                    spawn: row.spawn,
                    positions: row.positions,
                });
            }
            Row::QuestScript(row) => {
                row.check()?;
                if self.quest_scripts.iter().any(|known| known.key == row.key) {
                    return Err(format!("duplicate key {}", row.key));
                }
                self.quest_scripts.push(*row);
            }
            Row::ReadyObject(row) => self.ready_objects.push(row),
            Row::RottenEssence(row) => self.rotten_essences.push(row),
            Row::RottenFlame(row) => self.rotten_flames.push(row),
            Row::RottinWall(row) => self.rottin_walls.push(row),
            Row::SharedGate(row) => self.shared_gates.push(row),
            Row::SharedSwitch(row) => self.shared_switches.push(row),
            Row::SidePassage(row) => {
                row.check()?;
                if self
                    .side_passages
                    .iter()
                    .any(|known| known.callback == row.callback)
                {
                    return Err(format!("duplicate callback {}", row.callback));
                }
                self.side_passages.push(row);
            }
            Row::Stagger(row) => {
                row.check()?;
                let taken = |known: &staggers::Stagger| {
                    known.key == row.key
                        || known.positions.iter().any(|at| row.positions.contains(at))
                };
                if self.staggers.iter().any(taken) {
                    return Err(format!("duplicate key or tile {}", row.key));
                }
                self.staggers.push(row);
            }
            Row::StepHazard(row) => {
                row.check()?;
                if self.step_hazards.iter().any(|known| known.key == row.key) {
                    return Err(format!("duplicate key {}", row.key));
                }
                self.step_hazards.push(row);
            }
            Row::TimedToggle(row) => {
                row.check()?;
                if self.timed_toggles.iter().any(|known| known.key == row.key) {
                    return Err(format!("duplicate key {}", row.key));
                }
                self.timed_toggles.push(row);
            }
            Row::UseStart(row) => {
                row.check()?;
                if self
                    .use_starts
                    .iter()
                    .any(|known| known.key == row.key || known.shares_object(&row))
                {
                    return Err(format!("duplicate key or object {}", row.key));
                }
                self.use_starts.push(row);
            }
        }
        Ok(())
    }

    /// A mechanic that addresses its rows by number needs exactly that many, and every kind but
    /// `callback_gate`, `callback_permit`, `creature_step`, `entry_cooldown`, `ground_add`,
    /// `harm_ward`, `live_target`, `quest_script`, `side_passage`, `stagger`, `step_hazard`,
    /// `timed_toggle` and `use_start` and every list needs a row.
    fn check_complete(&self) -> Result<(), String> {
        for (kind, rows, wanted) in [
            (
                "fire_feathered_orb",
                self.fire_feathered_orbs.len(),
                Some(3),
            ),
            ("lion_trial", self.lion_trials.len(), Some(3)),
            ("rotten_essence", self.rotten_essences.len(), Some(4)),
            ("rotten_flame", self.rotten_flames.len(), Some(4)),
            ("carried_step", self.carried_steps.len(), None),
            ("koshei_statue", self.koshei_statues.len(), None),
            ("light_vessel", self.light_vessels.len(), None),
            ("lion_object", self.lion_objects.len(), None),
            ("overlord_altar", self.altar_rules.len(), None),
            ("ready_object", self.ready_objects.len(), None),
            ("rottin_wall", self.rottin_walls.len(), None),
            ("shared_gate", self.shared_gates.len(), None),
            ("shared_switch", self.shared_switches.len(), None),
        ] {
            if wanted.map_or(rows == 0, |wanted| rows != wanted) {
                return Err(format!("{rows} rows of kind {kind}"));
            }
        }
        if let Some(list) = List::ALL
            .into_iter()
            .find(|list| self.list(*list).is_empty())
        {
            return Err(format!("missing list {list:?}"));
        }
        if let Some(flame) = self.rotten_flames.iter().find(|flame| {
            !self
                .rotten_essences
                .iter()
                .any(|essence| essence.track == flame.storage)
        }) {
            return Err(format!("flame without an essence {}", flame.key));
        }
        Ok(())
    }
}

impl Row {
    // Claim definitions across files, never references such as a gate's counter recipe.
    fn claim_keys(&self, seen: &mut BTreeSet<String>) -> Result<(), String> {
        let mut claim = |key: &str| {
            if seen.insert(key.to_owned()) {
                Ok(())
            } else {
                Err(format!("duplicate mechanic key {key}"))
            }
        };
        match self {
            Self::CarriedStep(row) => claim(row.key),
            Self::CreatureStep(row) => claim(&row.key),
            Self::FireFeatheredOrb(row) => claim(row.key),
            Self::GroundAdd(row) => claim(&row.key),
            Self::HarmWard(row) => claim(&row.key),
            Self::LightVessel(row) => {
                claim(row.empty)?;
                claim(row.filled)?;
                row.fillings
                    .iter()
                    .try_for_each(|filling| claim(filling.callback))
            }
            Self::LionTrial(row) => claim(row.key),
            Self::OverlordAltar(row) => claim(row.key),
            Self::QuestScript(row) => claim(&row.key),
            Self::ReadyObject(row) => claim(row.callback),
            Self::RottenEssence(row) => {
                claim(row.item)?;
                claim(row.track)?;
                claim(row.transition)
            }
            Self::RottenFlame(row) => claim(row.key),
            Self::SharedGate(row) => claim(row.key),
            Self::SharedSwitch(row) => claim(row.key),
            Self::Stagger(row) => claim(&row.key),
            Self::StepHazard(row) => claim(&row.key),
            Self::TimedToggle(row) => claim(&row.key),
            Self::UseStart(row) => claim(&row.key),
            // These rows belong to a callback another table defines.
            Self::CallbackGate(_)
            | Self::CallbackPermit(_)
            | Self::EntryCooldown(_)
            | Self::LiveTarget(_)
            | Self::SidePassage(_) => Ok(()),
            Self::KeyList(_)
            | Self::KosheiStatue(_)
            | Self::LionObject(_)
            | Self::RottinWall(_) => Ok(()),
        }
    }

    fn check_keys(&self) -> Result<(), String> {
        const CALLBACK: &str = "quest-callback/";
        const ITEM: &str = "item.tibia.i";
        const PROGRESS: &str = "quest-progress/";
        match self {
            Self::CallbackGate(row) => check_key(row.callback, CALLBACK),
            Self::CallbackPermit(row) => check_key(row.callback, CALLBACK),
            Self::CarriedStep(row) => check_all([(row.key, CALLBACK), (row.item, ITEM)]),
            Self::CreatureStep(row) => check_all([
                (row.key.as_str(), "creature-step/"),
                (row.creature.as_str(), "creature."),
            ]),
            Self::EntryCooldown(row) => check_all([
                (row.callback, CALLBACK),
                (row.boss, "creature."),
                (row.boss_key, "boss."),
            ]),
            Self::FireFeatheredOrb(row) => check_all([
                (row.key, CALLBACK),
                (row.track, PROGRESS),
                (row.input, ITEM),
            ]),
            Self::GroundAdd(row) => check_all([
                (row.key.as_str(), "quest-transition/"),
                (row.quest.as_str(), "quest."),
            ]),
            Self::HarmWard(row) => check_key(&row.key, "harm-ward/"),
            Self::KeyList(row) => row
                .keys
                .iter()
                .try_for_each(|key| check_key(key, row.list.family())),
            Self::KosheiStatue(_) | Self::LionObject(_) | Self::RottinWall(_) => Ok(()),
            Self::LightVessel(row) => {
                check_all([(row.empty, ITEM), (row.filled, ITEM)])?;
                row.fillings.iter().try_for_each(|filling| {
                    check_all([(filling.callback, CALLBACK), (filling.replacement, ITEM)])
                })
            }
            Self::LionTrial(row) => {
                check_all([(row.key, CALLBACK), (row.flag, PROGRESS), (row.item, ITEM)])
            }
            Self::LiveTarget(row) => check_key(row.callback, CALLBACK),
            Self::OverlordAltar(row) => {
                check_all([(row.key, "item-arrival/"), (row.creature, "creature.")])
            }
            Self::QuestScript(row) => check_key(&row.key, "quest-script/"),
            Self::ReadyObject(row) => check_key(row.callback, CALLBACK),
            Self::RottenEssence(row) => check_all([
                (row.item, ITEM),
                (row.track, PROGRESS),
                (row.transition, "quest-transition/"),
            ]),
            Self::RottenFlame(row) => check_all([(row.key, CALLBACK), (row.storage, PROGRESS)]),
            Self::SharedGate(row) => {
                check_all([
                    (row.quest, "quest."),
                    (row.key, CALLBACK),
                    (row.counter_recipe, CALLBACK),
                ])?;
                if let Some(track) = row.personal_completion {
                    check_key(track, PROGRESS)?;
                }
                row.progress
                    .map_or(Ok(()), |progress| check_key(progress.track, "quest-track/"))
            }
            Self::SharedSwitch(row) => {
                check_all([(row.key, CALLBACK), (row.group, "world-counter/")])
            }
            Self::SidePassage(row) => check_key(row.callback, CALLBACK),
            Self::Stagger(row) => check_key(&row.key, "stagger/"),
            Self::StepHazard(row) => check_key(&row.key, "step-hazard/"),
            Self::TimedToggle(row) => check_key(&row.key, "timed-toggle/"),
            Self::UseStart(row) => check_key(&row.key, "use-start/"),
        }
    }
}

fn check_all<const N: usize>(keys: [(&str, &str); N]) -> Result<(), String> {
    keys.into_iter()
        .try_for_each(|(key, family)| check_key(key, family))
}

fn check_key(key: &str, family: &str) -> Result<(), String> {
    let tail = key.strip_prefix(KEY_PREFIX);
    if tail.is_some_and(|tail| tail.starts_with(family)) && valid_quest_key(key) {
        Ok(())
    } else {
        Err(format!("invalid key {key}"))
    }
}

fn parse(documents: &[(&str, &str)]) -> Result<Table, String> {
    let mut table = Table::empty();
    let mut seen = BTreeSet::new();
    for document in documents {
        let rows = parse_rows::<Row>(std::slice::from_ref(document))?;
        for (number, (name, mut row)) in rows.into_iter().enumerate() {
            if let Row::QuestScript(script) = &mut row {
                script.file = name.to_owned();
            }
            row.claim_keys(&mut seen)
                .and_then(|()| table.insert(row))
                .map_err(|error| format!("{name}: {error} at row {}", number + 1))?;
        }
    }
    Ok(table)
}

fn loaded() -> &'static Result<Table, String> {
    static TABLE: OnceLock<Result<Table, String>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let table = parse(R4_MECHANIC_TABLES)?;
        table
            .check_complete()
            .map_err(|error| format!("mechanic-tables: {error}"))?;
        Ok(table)
    })
}

/// The lookups cannot report an invalid document, so the loader refuses it first.
pub(super) fn check() -> Result<(), String> {
    loaded().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub(super) fn get() -> &'static Table {
    static EMPTY: Table = Table::empty();
    loaded().as_ref().unwrap_or(&EMPTY)
}

#[cfg(test)]
#[path = "mechanic_tables_tests.rs"]
mod tests;
