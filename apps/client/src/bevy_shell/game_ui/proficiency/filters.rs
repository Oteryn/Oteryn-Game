//! The four toggles and the category of the weapon list. The catalogue names no category, level
//! or vocation, so the server is asked to describe each weapon a filter needs, one at a time.
use super::*;
use oteryn_client_ui::inspection::{InspectedItem, Request};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Level,
    Vocation,
    OneHand,
    TwoHands,
    /// The option of the combo box.
    Category(usize),
}
impl Change {
    /// The toggles with their captions and hover texts, from the left.
    pub const TOGGLES: [(Self, &str, &str); 4] = [
        (
            Self::Level,
            "Level",
            "Restrict list to objects that match your level",
        ),
        (
            Self::Vocation,
            "Voc.",
            "Restrict list to objects that match your vocation",
        ),
        (Self::OneHand, "1H", "Restrict list to one-handed weapons"),
        (Self::TwoHands, "2H", "Restrict list to two-handed weapons"),
    ];
}

/// The options of the combo box and the server's word for each. The last one lists all.
pub(super) const CATEGORIES: [(&str, &str); 7] = [
    ("Weapons: Axes", "axe"),
    ("Weapons: Clubs", "club"),
    ("Weapons: Distance", "distance"),
    ("Weapons: Fist", "fist"),
    ("Weapons: Swords", "sword"),
    ("Weapons: Wands", "wand"),
    ("Weapons: All", ""),
];
const ALL: usize = CATEGORIES.len() - 1;
/// A refused question is asked again after this time.
const RETRY: Duration = Duration::from_secs(10);

/// The player's choice stays while the window is closed.
pub(super) struct Filters {
    pub category: usize,
    level: bool,
    vocation: bool,
    /// Whether only two-handed weapons are listed, or only one-handed ones.
    two_hands: Option<bool>,
    /// The catalogue rows that pass, ascending.
    pub rows: Vec<usize>,
    /// How many weapons a filter still hides because the server has not described them.
    pub unknown: usize,
    /// Whether the character can use the shown weapon, once that is known.
    pub usable: Option<bool>,
    details: BTreeMap<u32, InspectedItem>,
    attempted: BTreeMap<u32, Duration>,
    activity: Option<u64>,
    character_refresh: Option<Duration>,
}
impl Default for Filters {
    fn default() -> Self {
        Self {
            category: ALL,
            level: false,
            vocation: false,
            two_hands: None,
            rows: Vec::new(),
            unknown: 0,
            usable: None,
            details: BTreeMap::new(),
            attempted: BTreeMap::new(),
            activity: None,
            character_refresh: None,
        }
    }
}
/// The level and vocation of the character, as far as the server told them.
type Character<'a> = (Option<u32>, Option<&'a str>);

impl Filters {
    pub fn change(&mut self, change: Change) {
        match change {
            Change::Category(category) => self.category = category.min(ALL),
            Change::Level => self.level = !self.level,
            Change::Vocation => self.vocation = !self.vocation,
            // One hand and two hands exclude each other.
            Change::OneHand => {
                self.two_hands = (self.two_hands != Some(false)).then_some(false);
            }
            Change::TwoHands => self.two_hands = (self.two_hands != Some(true)).then_some(true),
        }
        self.attempted.clear();
    }
    pub fn pressed(&self, change: Change) -> bool {
        match change {
            Change::Category(category) => self.category == category,
            Change::Level => self.level,
            Change::Vocation => self.vocation,
            Change::OneHand => self.two_hands == Some(false),
            Change::TwoHands => self.two_hands == Some(true),
        }
    }
    fn active(&self) -> bool {
        self.category != ALL || self.level || self.vocation || self.two_hands.is_some()
    }
    /// Another session describes its weapons anew; the choice of the player stays.
    pub fn forget(&mut self) {
        self.details.clear();
        self.attempted.clear();
        self.activity = None;
        self.character_refresh = None;
    }

    /// Takes over new descriptions and asks for the next one. Returns whether the window changes.
    pub fn update(
        &mut self,
        link: &crate::play::PlayLink,
        panel: &WeaponProficiencyPanel,
        now: Duration,
    ) -> bool {
        let Some(catalogue) = &panel.catalogue else {
            return false;
        };
        let activity = Some(link.activity_generation());
        if self.activity != activity {
            self.forget();
            self.activity = activity;
        }
        let available = link.with_inspected_items(|details| {
            for item in &details.inspected_items {
                if self.details.get(&item.definition_ref) != Some(item)
                    && catalogue
                        .entries
                        .iter()
                        .any(|entry| entry.definition == item.definition_ref)
                {
                    self.attempted.remove(&item.definition_ref);
                    self.details.insert(item.definition_ref, item.clone());
                }
            }
            !details.open && !details.catalogue_open && !details.pending
        });
        let character = link.weapon_filter_character();
        let shown = self.details.get(&panel.weapon);
        let usable = shown.and_then(|item| usable(item, character));
        let needs_level = self.level || shown.is_some();
        let needs_vocation = self.vocation || shown.is_some();
        if ((needs_level && character.0.is_none()) || (needs_vocation && character.1.is_none()))
            && self
                .character_refresh
                .is_none_or(|last| now.saturating_sub(last) >= RETRY)
        {
            link.refresh_skills_character();
            self.character_refresh = Some(now);
        }

        let active = self.active();
        let mut rows = Vec::with_capacity(catalogue.entries.len());
        let mut unknown = 0;
        let mut next: Option<(bool, Option<Duration>, u32)> = None;
        for (index, entry) in catalogue.entries.iter().enumerate() {
            let chosen = entry.definition == panel.weapon;
            let known = self.details.get(&entry.definition);
            if known.map_or(!active, |item| self.matches(item, character)) {
                rows.push(index);
            }
            if known.is_some() || entry.definition == 0 || !(active || chosen) {
                continue;
            }
            unknown += usize::from(active);
            let attempted = self.attempted.get(&entry.definition).copied();
            // The shown weapon goes first, then the one that waits longest.
            if attempted.is_none_or(|last| now.saturating_sub(last) >= RETRY)
                && next.is_none_or(|(other, prior, _)| (!chosen, attempted) < (other, prior))
            {
                next = Some((!chosen, attempted, entry.definition));
            }
        }
        if available
            && let Some((_, _, definition)) = next
            && link.inspect(Request::Catalogue(definition))
        {
            self.attempted.insert(definition, now);
        }
        let changed = self.rows != rows || self.unknown != unknown || self.usable != usable;
        self.rows = rows;
        self.unknown = unknown;
        self.usable = usable;
        changed
    }

    fn matches(&self, item: &InspectedItem, character: Character<'_>) -> bool {
        let words = || weapon(item).split(',').map(str::trim);
        (self.category == ALL
            || words()
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case(CATEGORIES[self.category].1)))
            && self.two_hands.is_none_or(|two| {
                !weapon(item).is_empty() && words().any(|word| word == "two-handed") == two
            })
            && (!self.level || level_fits(item, character.0) == Some(true))
            && (!self.vocation || vocation_fits(item, character.1) == Some(true))
    }
}

fn attribute<'a>(item: &'a InspectedItem, name: &str) -> Option<&'a str> {
    item.attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}
/// "sword, two-handed", or nothing.
fn weapon(item: &InspectedItem) -> &str {
    attribute(item, "Weapon Type").unwrap_or_default()
}
fn level_fits(item: &InspectedItem, level: Option<u32>) -> Option<bool> {
    let level = level?;
    Some(attribute(item, "Required Level").is_none_or(|required| {
        required
            .parse::<u32>()
            .is_ok_and(|required| required <= level)
    }))
}
/// OTClient goes by the vocations the item names, else by those that fight with its kind.
fn vocation_fits(item: &InspectedItem, vocation: Option<&str>) -> Option<bool> {
    let vocation = vocation?;
    let base = vocation.split_whitespace().last().unwrap_or(vocation);
    let plain = |name: &str| name.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if let Some(names) = attribute(item, "Professions") {
        return Some(names.split(',').any(|name| {
            let name = plain(name.trim());
            name == plain(vocation) || name == plain(base)
        }));
    }
    let kind = weapon(item).split(',').next().unwrap_or_default().trim();
    let fighters: &[&str] = match kind.to_ascii_lowercase().as_str() {
        "axe" | "club" | "sword" => &["knight"],
        "distance" => &["paladin"],
        "wand" => &["sorcerer", "druid"],
        "fist" => &["monk"],
        _ => return Some(true),
    };
    Some(fighters.contains(&plain(base).as_str()))
}
fn usable(item: &InspectedItem, (level, vocation): Character<'_>) -> Option<bool> {
    Some(level_fits(item, level)? && vocation_fits(item, vocation)?)
}
