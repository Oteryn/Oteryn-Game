//! What the pages show, computed from the retained panel (OTClient tab/bestiary, tab/charms).
use super::{super::cyclopedia_frame::covers, *};
pub use crate::bevy_shell::game_ui::shared::{shorten, thousands, title};
use oteryn_client_runtime::charm_progression::{
    bestiary::BestiaryRaceProgress, catalogue::Card, charm::CharmKind,
};
use oteryn_client_ui::charm_progression::catalogue::{Catalogue, LOOT_HEADER};

/// Five columns of three rows, as `maxCategoriesPerPage`.
pub(super) const PER_PAGE: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub enum Model {
    Grid(Grid),
    Detail(Box<Detail>),
    Charms(Box<Charms>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub cells: Vec<GridCell>,
    pub page: usize,
    pub pages: usize,
    pub back: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GridCell {
    Category {
        name: String,
        picture: Picture,
        /// Known only after the last page of the list.
        counts: Option<(usize, usize)>,
    },
    Creature {
        race: u16,
        name: String,
        picture: Picture,
        /// `None` before the first kill.
        stage: Option<u8>,
        /// What the Animus Mastery of the creature yields, once it is unlocked.
        mastery: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootItem {
    pub name: String,
    pub counts: (u32, u32),
    pub definition: Option<u32>,
    /// The colour of its value, by the prices the client holds.
    pub mark: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub race: u16,
    pub name: String,
    pub picture: Picture,
    pub kills: u32,
    pub thresholds: Option<[u32; 3]>,
    /// Health, experience, speed, armor and defense.
    pub values: [Option<String>; 5],
    /// The damage a creature takes, in percent, by `RESISTANCES`; `None` while undiscovered.
    pub resistances: Option<[i64; 7]>,
    /// Each line with the text that explains it on hover.
    pub traits: Vec<(String, Option<String>)>,
    /// Common to very rare; a group is `None` while undiscovered.
    pub loot: [Option<Vec<LootItem>>; 5],
    pub tracking: Option<Tracking>,
}

/// The server's damage type and its English and Polish names, in OTClient's order.
pub(super) const RESISTANCES: [(&str, &str, &str); 7] = [
    ("physical", "physical", "fizyczne"),
    ("earth", "earth", "ziemia"),
    ("fire", "fire", "ogień"),
    ("death", "death", "śmierć"),
    ("energy", "energy", "energia"),
    ("holy", "holy", "święte"),
    ("ice", "ice", "lód"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct CharmTile {
    pub id: u32,
    pub name: String,
    pub stage: u8,
    pub creature: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Charms {
    pub tiles: Vec<CharmTile>,
    pub minor: bool,
    pub points: u32,
    pub echoes: u32,
    /// What the character earned so far of the points and of the echoes, and the most of each.
    pub earned: Option<[(u32, u32); 2]>,
    pub slots: (usize, Option<u32>),
    pub chosen: Option<Chosen>,
    /// The price of a reset, once the character's level is known.
    pub reset: Option<u64>,
    /// Whether the known gold covers the price of a reset.
    pub reset_affordable: bool,
    pub reset_possible: bool,
    pub busy: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub index: usize,
    pub id: u32,
    pub name: String,
    pub description: String,
    pub stage: u8,
    pub price: u32,
    /// The chance or bonus of the next stage, as `10%`.
    pub next: Option<String>,
    pub affordable: bool,
    pub assigned: Option<(String, Picture)>,
    pub picked: Option<Picture>,
    pub clear: Option<u64>,
    /// Whether the known gold covers the price of a removal.
    pub clear_affordable: bool,
    pub active: bool,
}

pub fn picture(card: &Card) -> Picture {
    match card.object_look_type.filter(|look| *look != 0) {
        Some(look) => Picture::Object(look),
        None if card.outfit_look_type != 0 => Picture::Look(card.outfit_look_type),
        None => Picture::Unknown,
    }
}

fn shadow(card: &Card) -> Picture {
    match card.object_look_type.filter(|look| *look != 0) {
        Some(look) => Picture::Shadow { object: true, look },
        None if card.outfit_look_type != 0 => Picture::Shadow {
            object: false,
            look: card.outfit_look_type,
        },
        None => Picture::Unknown,
    }
}

pub(super) fn progress_of(panel: &Panel, race: u16) -> Option<&BestiaryRaceProgress> {
    panel
        .reply
        .as_ref()?
        .bestiary
        .iter()
        .find(|entry| entry.race.get() == u32::from(race))
}

/// The unlocked stage, or `None` for a creature without a kill.
fn stage(panel: &Panel, race: u16) -> Option<u8> {
    progress_of(panel, race)
        .filter(|entry| entry.kill_count > 0)
        .map(BestiaryRaceProgress::unlocked_stage)
}

/// The creatures a search finds; `exact` is one name another window asked for.
pub(super) fn found<'a>(
    catalogue: &'a Catalogue,
    text: &str,
    exact: bool,
) -> impl Iterator<Item = &'a Card> + use<'a> {
    let text = text.to_lowercase();
    catalogue.cards.iter().filter(move |card| {
        let name = card.name.to_lowercase();
        if exact {
            name == text
        } else {
            name.contains(&text)
        }
    })
}

/// OTClient's explanation of an unlocked Animus Mastery; the number of masteries is known only
/// after their window was opened. `animus_mastery_bonus_basis_points` of the server has the rule.
fn mastery(bonus: u16, masteries: Option<u16>) -> String {
    let rule = localized(
        "The Animus Mastery for this creature is unlocked.\nIt yields 2% bonus experience points, plus an additional 0.1% for every 10 Animus Masteries unlocked, up to a maximum of 4%.",
        "Mistrzostwo Animus tego stworzenia jest odblokowane.\nDaje 2% dodatkowych punktów doświadczenia i jeszcze 0.1% za każde 10 odblokowanych Mistrzostw Animus, najwyżej 4%.",
    );
    let now = localized("You currently benefit from", "Obecnie zyskujesz");
    let gain = localized("bonus experience points", "punktów doświadczenia");
    let known = masteries.map_or_else(String::new, |known| {
        let count = localized(
            "Animus Masteries unlocked",
            "Odblokowane Mistrzostwa Animus",
        );
        format!("\n{count}: {known}")
    });
    let (whole, tenth) = (bonus / 100, bonus % 100 / 10);
    format!("{rule}\n{now} {whole}.{tenth}% {gain}.{known}")
}

pub fn grid(panel: &Panel, view: &View, masteries: Option<u16>) -> Grid {
    let catalogue = &panel.catalogue;
    if view.stage == Stage::Categories {
        let (page, pages, shown) = page(&catalogue.categories, view.page);
        let cells = shown
            .iter()
            .map(|name| {
                let members = || (catalogue.cards.iter()).filter(|card| card.category == *name);
                GridCell::Category {
                    name: name.clone(),
                    picture: members().next().map_or(Picture::None, picture),
                    counts: catalogue.complete.then(|| {
                        let known = members().filter(|card| stage(panel, card.race).is_some());
                        (members().count(), known.count())
                    }),
                }
            })
            .collect();
        return Grid {
            cells,
            page,
            pages,
            back: false,
        };
    }
    let cards: Vec<&Card> = match &view.stage {
        Stage::Category(name) => (catalogue.cards.iter())
            .filter(|card| card.category == *name)
            .collect(),
        Stage::Search { text, exact } => found(catalogue, text, *exact).collect(),
        Stage::Categories | Stage::Creature(_) => Vec::new(),
    };
    let (page, pages, shown) = page(&cards, view.page);
    let cells = shown
        .iter()
        .map(|card| {
            let stage = stage(panel, card.race);
            GridCell::Creature {
                race: card.race,
                name: if stage.is_some() {
                    shorten(&title(&card.name), 18)
                } else {
                    localized("Unknown", "Nieznane").into()
                },
                picture: if stage.is_some() {
                    picture(card)
                } else {
                    shadow(card)
                },
                stage,
                mastery: stage
                    .and_then(|_| catalogue.animus_list.marks.get(&card.race))
                    .map(|bonus| mastery(*bonus, masteries)),
            }
        })
        .collect();
    Grid {
        cells,
        page,
        pages,
        back: true,
    }
}

/// The page nearest to the wanted one, the number of pages and what the page holds.
fn page<T>(all: &[T], wanted: usize) -> (usize, usize, &[T]) {
    let pages = all.len().div_ceil(PER_PAGE).max(1);
    let page = wanted.min(pages - 1);
    let shown = all.chunks(PER_PAGE).nth(page).unwrap_or_default();
    (page, pages, shown)
}

pub fn detail(
    panel: &Panel,
    race: u16,
    tracking: Option<Tracking>,
    masteries: Option<u16>,
) -> Detail {
    let catalogue = &panel.catalogue;
    let card = (catalogue.detail_card.as_ref()).filter(|card| card.race == race);
    let listed = catalogue.card(race);
    let progress = progress_of(panel, race);
    let stage = progress.map_or(0, BestiaryRaceProgress::unlocked_stage);
    let text = card.map_or("", |card| card.detail.as_str());
    let (text, _) = text.split_once(LOOT_HEADER).unwrap_or((text, ""));
    let value = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
            .map(str::to_owned)
    };
    let field = |name| value(name).filter(|_| stage >= 1);
    let mut traits: Vec<_> = text
        .lines()
        .filter(|line| {
            ["Healed by ", "Condition immunity:", "Immune to "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .map(|line| (line.to_owned(), None))
        .collect();
    let key = race.to_string();
    if card.is_some()
        && let Some(line) = catalogue.animus_bonus(&key)
    {
        let unlocked = catalogue
            .animus_bonus_basis_points
            .filter(|bonus| *bonus > 0);
        traits.push((line, unlocked.map(|bonus| mastery(bonus, masteries))));
    }
    if let Some((done, _)) = catalogue.echo_warden_progress(&key) {
        traits.push((
            if done == 0 {
                localized("Echo Warden: not defeated", "Strażnik ech: niepokonany")
            } else {
                localized("Echo Warden: defeated", "Strażnik ech: pokonany")
            }
            .into(),
            None,
        ));
    }
    Detail {
        race,
        name: catalogue.name(race).map(title).unwrap_or_default(),
        picture: listed.or(card).map_or(Picture::Unknown, picture),
        kills: progress.map_or(0, |entry| entry.kill_count),
        thresholds: progress
            .map(|entry| entry.kill_thresholds)
            .or_else(|| thresholds(&value("Discovery thresholds")?)),
        values: ["Health", "Experience", "Speed", "Armor", "Defense"].map(field),
        resistances: (card.is_some() && stage >= 2).then(|| {
            RESISTANCES.map(|(kind, ..)| {
                value(&format!("Resistance {kind}")).map_or(100, |text| 100 - protection(&text))
            })
        }),
        traits,
        loot: loot(panel, card.map_or(0, |_| discovered(stage))),
        tracking,
    }
}

fn thresholds(text: &str) -> Option<[u32; 3]> {
    let numbers: Vec<u32> = text
        .trim_matches(['[', ']'])
        .split(',')
        .map(|number| number.trim().parse().ok())
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// `10/1%`: how much of this damage the creature does not take.
fn protection(text: &str) -> i64 {
    let ratio = text.trim_end_matches('%').split_once('/');
    ratio
        .and_then(|(part, whole)| {
            let whole = whole.parse::<i64>().ok().filter(|whole| *whole != 0)?;
            Some(part.parse::<i64>().ok()? / whole)
        })
        .unwrap_or(0)
}

/// Canary's `calculateDifficult` on a chance in parts per million.
fn rarity(chance: u32) -> usize {
    match chance {
        250_000.. => 0,
        50_000.. => 1,
        10_000.. => 2,
        2_000.. => 3,
        _ => 4,
    }
}

/// How many groups of loot a stage tells: the common one, then the uncommon one, then all.
fn discovered(stage: u8) -> usize {
    match stage {
        0..=2 => stage.into(),
        _ => 5,
    }
}

fn loot(panel: &Panel, discovered: usize) -> [Option<Vec<LootItem>>; 5] {
    let mut groups: [Vec<LootItem>; 5] = Default::default();
    // The group of each container; a row without its own chance joins that of its container.
    let mut parents: Vec<usize> = Vec::new();
    for row in &panel.catalogue.drops {
        let Some(loot) = row.loot() else {
            continue;
        };
        parents.truncate(loot.depth);
        let group = loot
            .chance
            .map(rarity)
            .or(parents.last().copied())
            .unwrap_or(0);
        parents.push(group);
        if let Some(group) = groups.get_mut(group) {
            group.push(LootItem {
                name: loot.name.into(),
                counts: loot.counts,
                definition: row.definition.map(std::num::NonZeroU32::get),
                mark: None,
            });
        }
    }
    let mut index = 0;
    groups.map(|group| {
        index += 1;
        (index <= discovered).then_some(group)
    })
}

fn charm_card(panel: &Panel, id: u32) -> Option<&Card> {
    panel.charm_browser.cards.get(&u16::try_from(id).ok()?)
}

/// The value of a stage in the text of a charm, without the zeros after the point:
/// `Stage 2: Trigger chance 10.00%; cost ...` gives `10%`.
pub fn stage_value(detail: &str, stage: u8) -> Option<String> {
    let start = format!("Stage {stage}: ");
    let line = detail.lines().find_map(|line| line.strip_prefix(&start))?;
    let value = line.split(';').next()?.split_whitespace().last()?;
    let value = value.strip_suffix('%')?;
    let value = if value.contains('.') {
        value.trim_end_matches('0').trim_end_matches('.')
    } else {
        value
    };
    Some(format!("{value}%"))
}

fn creature(panel: &Panel, race: u32) -> (String, Picture) {
    let race = u16::try_from(race).ok();
    let card = race.and_then(|race| panel.catalogue.card(race));
    (
        race.and_then(|race| panel.catalogue.name(race))
            .map(title)
            .unwrap_or_default(),
        card.map_or(Picture::Unknown, picture),
    )
}

/// The charms of one page: the highest stage first, then by name.
pub fn charms(panel: &Panel, view: &View, (level, gold): (Option<u32>, Option<u64>)) -> Charms {
    let empty = oteryn_client_runtime::charm_progression::charm::CharmView::default();
    let charms = panel.reply.as_ref().map_or(&empty, |reply| &reply.charms);
    let kind = if view.minor {
        CharmKind::Minor
    } else {
        CharmKind::Major
    };
    let mut tiles: Vec<CharmTile> = charms
        .charms
        .iter()
        .filter(|charm| charm.kind == kind)
        .map(|charm| CharmTile {
            id: charm.charm.get(),
            name: charm_card(panel, charm.charm.get())
                .map(|card| card.name.clone())
                .unwrap_or_default(),
            stage: charm.unlocked_stage,
            creature: charm
                .assigned_race
                .map(|race| creature(panel, race.get()).1),
        })
        .collect();
    tiles.sort_by_cached_key(|tile| (std::cmp::Reverse(tile.stage), tile.name.to_lowercase()));
    let index = view
        .charm
        .and_then(|id| tiles.iter().position(|tile| tile.id == id))
        .unwrap_or(0);
    let expansion = charms.assignment_slot_limit.is_none();
    let totals = panel.reply.as_ref().and_then(|reply| reply.totals.as_ref());
    let free = totals.is_some_and(|totals| totals.first_reset_free);
    let price = |intent| match intent {
        // The server takes nothing for the first reset of a character.
        Intent::ResetAll if free => Some(0),
        _ => fee(intent, level?, expansion).filter(|_| panel.reply.is_some()),
    };
    let affordable = |intent| price(intent).is_none_or(|price| covers(gold, price));
    let chosen = tiles.get(index).and_then(|tile| {
        let charm = (charms.charms.iter()).find(|charm| charm.charm.get() == tile.id)?;
        let balance = if view.minor {
            charms.minor_charm_echoes_available
        } else {
            charms.charm_points_available
        };
        Some(Chosen {
            index,
            id: tile.id,
            name: tile.name.clone(),
            description: charm_card(panel, tile.id)
                .map(|card| card.detail.clone())
                .unwrap_or_default(),
            stage: charm.unlocked_stage,
            price: charm.next_stage_cost,
            next: charm_card(panel, tile.id)
                .and_then(|card| stage_value(&card.detail, charm.unlocked_stage + 1)),
            affordable: charm.next_stage_cost <= balance,
            assigned: charm.assigned_race.map(|race| creature(panel, race.get())),
            picked: view
                .creature
                .filter(|_| charm.assigned_race.is_none())
                .map(|race| creature(panel, u32::from(race)).1),
            clear: price(Intent::Remove),
            clear_affordable: affordable(Intent::Remove),
            active: charm.effect_active,
        })
    });
    Charms {
        minor: view.minor,
        points: charms.charm_points_available,
        echoes: charms.minor_charm_echoes_available,
        earned: totals.map(|totals| {
            [
                (totals.points_earned, totals.bestiary_max),
                (totals.echoes_earned, totals.echoes_max),
            ]
        }),
        slots: (
            (charms.charms.iter())
                .filter(|charm| charm.assigned_race.is_some())
                .count(),
            charms.assignment_slot_limit.map(std::num::NonZeroU32::get),
        ),
        chosen,
        reset: price(Intent::ResetAll),
        reset_affordable: affordable(Intent::ResetAll),
        reset_possible: (charms.charms.iter()).any(|charm| charm.unlocked_stage > 0),
        busy: panel.pending || !panel.selected,
        tiles,
    }
}

/// The creatures the player can give the chosen charm to, by name, that contain the typed text.
pub(super) fn targets(panel: &Panel, charm: Option<u32>, text: &str) -> Vec<(u16, String)> {
    let Some(reply) = &panel.reply else {
        return Vec::new();
    };
    let charms = &reply.charms.charms;
    let Some(charm) = charm.and_then(|id| charms.iter().find(|charm| charm.charm.get() == id))
    else {
        return Vec::new();
    };
    if charm.assigned_race.is_some() {
        return Vec::new();
    }
    let needed = match charm.kind {
        CharmKind::Major => oteryn_client_ui::bestiary_charms::MAJOR_CHARM_RACE_STAGE,
        CharmKind::Minor => oteryn_client_ui::bestiary_charms::MINOR_CHARM_RACE_STAGE,
    };
    let text = text.to_lowercase();
    let mut found: Vec<(u16, String)> = reply
        .bestiary
        .iter()
        .filter(|entry| {
            entry.unlocked_stage() >= needed
                && !charms.iter().any(|other| {
                    other.kind == charm.kind && other.assigned_race == Some(entry.race)
                })
        })
        .filter_map(|entry| {
            let race = u16::try_from(entry.race.get()).ok()?;
            Some((race, title(panel.catalogue.name(race)?)))
        })
        .filter(|(_, name)| name.to_lowercase().contains(&text))
        .collect();
    found.sort_by_cached_key(|(_, name)| name.to_lowercase());
    found
}
