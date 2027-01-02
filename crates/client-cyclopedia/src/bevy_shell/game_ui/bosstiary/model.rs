//! What the pages show, from the server's boss list, slots and tracker.
use super::{super::cyclopedia_frame::covers, *};
use oteryn_client_runtime::boss_encounter::catalogue::Entry;
use oteryn_client_ui::boss_encounter::slot_candidates;

/// Four columns and two rows of cards.
pub(super) const PER_PAGE: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boss {
    pub key: String,
    pub name: String,
    /// 1 Bane, 2 Archfoe, 3 Nemesis.
    pub category: u8,
    pub kills: u32,
    pub goals: [u32; 3],
    pub look: u32,
    pub object: bool,
}
impl Boss {
    fn new(entry: &Entry) -> Self {
        let small = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
        Self {
            key: entry.key.clone(),
            name: entry.name.clone(),
            category: entry.category,
            kills: small(entry.kills),
            goals: entry.thresholds.map(small),
            look: entry.look,
            object: entry.object,
        }
    }
    pub fn known(&self) -> bool {
        self.kills > 0
    }
    /// The body, or its black outline before the first kill.
    pub fn picture(&self) -> Picture {
        match (self.look, self.known(), self.object) {
            (0, ..) => Picture::Unknown,
            (look, false, object) => Picture::Shadow { object, look },
            (look, true, true) => Picture::Object(look),
            (look, true, false) => Picture::Look(look),
        }
    }
    /// The filter box this boss belongs to.
    fn stage(&self) -> usize {
        match self.kills {
            0 => 0,
            kills => 1 + self.goals.iter().filter(|goal| kills >= **goal).count(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Card {
    pub boss: Boss,
    pub tracked: bool,
    /// The server tracks a boss only after its first kill.
    pub trackable: bool,
}
#[derive(Clone, PartialEq)]
pub struct Gallery {
    pub cards: Vec<Card>,
    pub page: usize,
    pub pages: usize,
    /// Shown in place of the cards.
    pub empty: Option<&'static str>,
}
#[derive(Clone, PartialEq)]
pub enum Slot {
    Locked,
    Choose,
    Filled {
        name: String,
        boss: Option<Boss>,
        bonus: u16,
        fee: u64,
        /// Whether the known gold covers the fee.
        affordable: bool,
    },
}
#[derive(Clone, PartialEq)]
pub struct Slots {
    pub points: u32,
    /// The points that raise the bonus by one more percent.
    pub target: u32,
    pub bonus: u16,
    pub boosted: Option<(String, Option<Boss>)>,
    /// What the boosted boss gives: more equipment loot in percent and the kills one counts as.
    pub daily: Option<(u32, u32)>,
    pub slots: [Slot; 2],
}
#[derive(Clone, PartialEq)]
pub enum Model {
    Gallery(Gallery),
    /// Nothing before the server's first answer.
    Slots(Option<Box<Slots>>),
    /// The slots are missing and nothing asks for them any more.
    NoSlots,
    /// The text beside the boss list, and the highest hazard level the player can choose: zero
    /// before the server told it.
    Encounter {
        text: String,
        unlocked: u8,
    },
}

/// One boss of a list.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub category: u8,
    pub picture: Picture,
}

pub(super) fn pl() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

/// The name from the boss list, or the words of the key while the list is still being read.
pub(super) fn boss_name(panel: &BossEncounterPanel, key: &str) -> String {
    if let Some(name) = panel.boss_names.get(key).filter(|name| !name.is_empty()) {
        return name.clone();
    }
    let slug = key.rsplit(['.', ':']).next().unwrap_or_default();
    super::super::bestiary::model::title(&slug.replace('_', " "))
}

fn entries(panel: &BossEncounterPanel) -> impl Iterator<Item = &Entry> {
    panel.catalogue.iter().flat_map(|page| &page.entries)
}

fn found(panel: &BossEncounterPanel, key: &str) -> Option<Boss> {
    entries(panel).find(|entry| entry.key == key).map(Boss::new)
}

/// The bosses with a kill come first, each group by name, as `loadBosstiaryCreatures` sorts them.
fn sorted(panel: &BossEncounterPanel) -> Vec<Boss> {
    let mut bosses: Vec<Boss> = entries(panel).map(Boss::new).collect();
    bosses.sort_by(|a, b| (!a.known(), &a.name).cmp(&(!b.known(), &b.name)));
    bosses
}

fn gallery(panel: &BossEncounterPanel, view: &View, tracking: &Tracking) -> Gallery {
    let search = view.search.to_lowercase();
    let mut bosses = sorted(panel);
    bosses.retain(|boss| {
        let kind = usize::from(boss.category.clamp(1, 3)) - 1;
        view.types[kind]
            && view.stages[boss.stage()]
            && (search.is_empty() || boss.known() && boss.name.to_lowercase().contains(&search))
    });
    let pages = bosses.len().div_ceil(PER_PAGE).max(1);
    let followed = (view.follow.as_ref())
        .and_then(|key| bosses.iter().position(|boss| boss.key == *key))
        .map(|at| at / PER_PAGE);
    // A filter that leaves fewer pages leads back to the first one.
    let page = followed.unwrap_or(view.page);
    let page = if page < pages { page } else { 0 };
    let empty = bosses.is_empty().then(|| {
        if panel.catalogue.is_some() {
            caption(
                "No bosses match the filters.",
                "Brak bossów dla tych filtrów.",
            )
        } else if panel.pending {
            caption("Loading…", "Wczytywanie…")
        } else {
            ""
        }
    });
    Gallery {
        cards: (bosses.into_iter().skip(page * PER_PAGE).take(PER_PAGE))
            .map(|boss| Card {
                tracked: tracking.keys.contains(&boss.key),
                trackable: tracking.ready && boss.known(),
                boss,
            })
            .collect(),
        page,
        pages,
        empty,
    }
}

/// The fewest boss points with this loot bonus. The answer names no target, so this turns the
/// server's `loot_bonus_percent` around (gameplay/domain bosstiary.rs).
fn points_for(bonus: u16) -> u32 {
    let bonus = u32::from(bonus);
    match bonus {
        0..=25 => 0,
        26..=50 => (bonus - 25) * 10,
        51..=100 => 250 + (bonus - 50) * 20,
        _ => {
            let above = bonus - 100;
            (above * (above + 9) / 2)
                .saturating_mul(5)
                .saturating_add(1250)
        }
    }
}

#[test]
fn each_loot_bonus_names_the_points_of_the_next_one() {
    // The server gives 26% from 10 points, 51% from 270, 101% from 1275 and 106% from 1475.
    for (bonus, points) in [
        (26, 10),
        (50, 250),
        (51, 270),
        (100, 1250),
        (101, 1275),
        (106, 1475),
    ] {
        assert_eq!(points_for(bonus), points, "{bonus}%");
    }
}

fn slots(panel: &BossEncounterPanel, gold: Option<u64>) -> Option<Slots> {
    let reply = panel.slots.as_ref()?;
    let details = reply.details.as_ref();
    let slot = |at: usize| {
        let key = &reply.bosses[at];
        if reply.unlocked & (1 << at) == 0 {
            Slot::Locked
        } else if key.is_empty() {
            Slot::Choose
        } else {
            Slot::Filled {
                name: boss_name(panel, key),
                boss: found(panel, key),
                bonus: details.map_or(reply.bonus, |details| details.bonuses[at]),
                fee: reply.remove_fee,
                affordable: covers(gold, reply.remove_fee),
            }
        }
    };
    let bonus = details.map_or(reply.bonus, |details| details.base_bonus);
    Some(Slots {
        points: reply.points,
        target: match details.and_then(|details| details.progress) {
            // Without a next step the bonus is at its highest.
            Some(progress) => progress.next.map_or(reply.points, |(points, _)| points),
            None => points_for(bonus.saturating_add(1)),
        },
        daily: details
            .and_then(|details| details.progress)
            .map(|progress| {
                (
                    progress.boosted_loot.into(),
                    progress.kill_multiplier.into(),
                )
            }),
        bonus,
        boosted: (details.map(|details| &details.boosted))
            .filter(|key| !key.is_empty())
            .map(|key| (boss_name(panel, key), found(panel, key))),
        slots: [slot(0), slot(1)],
    })
}

fn encounter(panel: &BossEncounterPanel) -> String {
    let mut lines = Vec::new();
    let boss = &panel.fields[0];
    if !boss.is_empty() {
        let name = boss_name(panel, boss);
        lines.push(format!(
            "{}: {name}",
            caption("Selected boss", "Wybrany boss")
        ));
        if let Some(pity) = panel.pity_windows.get(boss) {
            lines.push(oteryn_client_ui::boss_difficulty_pity::tracker_text(pity));
        }
    }
    if let Some((unlocked, selected)) = panel.hazard {
        lines.push(format!(
            "{}: {selected} ({} {unlocked})",
            caption("Hazard level", "Poziom zagrożenia"),
            caption("unlocked", "odblokowano")
        ));
    }
    if !panel.summary.is_empty() {
        lines.push(panel.summary.clone());
    }
    lines.join("\n")
}

pub fn model(
    panel: &BossEncounterPanel,
    view: &View,
    tracking: &Tracking,
    (tab, gold): (BossTab, Option<u64>),
) -> Model {
    match tab {
        BossTab::Catalogue => Model::Gallery(gallery(panel, view, tracking)),
        BossTab::Slots => Model::Slots(slots(panel, gold).map(Box::new)),
        BossTab::Encounter => Model::Encounter {
            text: encounter(panel),
            unlocked: panel.hazard.map_or(0, |(unlocked, _)| unlocked),
        },
    }
}

/// The bosses of the three lists with the selected one.
pub fn rows(panel: &BossEncounterPanel, view: &View) -> [(Vec<Row>, Option<usize>); 3] {
    let list = |all: Vec<&Entry>, find: &str, chosen: Option<&str>| {
        let find = find.to_lowercase();
        let mut rows: Vec<Row> = all
            .into_iter()
            .filter(|entry| entry.name.to_lowercase().contains(&find))
            .map(|entry| {
                let boss = Boss::new(entry);
                Row {
                    picture: boss.picture(),
                    key: boss.key,
                    name: boss.name,
                    category: boss.category,
                }
            })
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        let at = chosen.and_then(|key| rows.iter().position(|row| row.key == key));
        (rows, at)
    };
    let [one, two, three] = &view.finds;
    let [first, second] = &view.picks;
    [
        list(slot_candidates(panel), one, first.as_deref()),
        list(slot_candidates(panel), two, second.as_deref()),
        list(
            entries(panel).collect(),
            three,
            Some(panel.fields[0].as_str()),
        ),
    ]
}

/// What the server or the client refused.
pub(super) fn notice(panel: &BossEncounterPanel, tracking: &Tracking, tab: BossTab) -> String {
    let status = match (&panel.slots, tab) {
        (Some(slots), BossTab::Slots) => match slots.status {
            0 => "",
            1 => caption(
                "Slot locked or boss ineligible.",
                "Miejsce zablokowane lub boss niedostępny.",
            ),
            2 => caption(
                "Slot occupied or boss already assigned.",
                "Miejsce zajęte lub boss już przypisany.",
            ),
            3 => caption(
                "Wait before changing slots.",
                "Poczekaj przed kolejną zmianą.",
            ),
            4 => caption("Not enough gold.", "Za mało złota."),
            _ => caption(
                "The change could not be applied.",
                "Nie udało się zastosować zmiany.",
            ),
        },
        _ => "",
    };
    let tracked = (tracking.feedback).filter(|_| tab == BossTab::Catalogue);
    [Some(status), panel.feedback, tracked]
        .into_iter()
        .flatten()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, category: u8, kills: u64) -> Entry {
        Entry {
            key: format!("oteryn:creature.{}", name.to_lowercase()),
            name: name.into(),
            category,
            kills,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }
    }

    fn panel(entries: Vec<Entry>) -> BossEncounterPanel {
        BossEncounterPanel {
            catalogue: Some(oteryn_client_runtime::boss_encounter::catalogue::Page {
                next: None,
                points: 0,
                entries,
            }),
            ..BossEncounterPanel::default()
        }
    }

    fn names(gallery: &Gallery) -> Vec<&str> {
        (gallery.cards.iter())
            .map(|card| card.boss.name.as_str())
            .collect()
    }

    #[test]
    fn the_gallery_sorts_filters_and_searches_like_the_bosstiary_page() {
        let panel = panel(vec![
            entry("Zeta", 1, 0),
            entry("Beta", 2, 4),
            entry("Alpha", 3, 0),
            entry("Delta", 1, 20),
        ]);
        let tracking = Tracking::default();
        let mut view = View::default();
        let all = gallery(&panel, &view, &tracking);
        assert_eq!(names(&all), ["Beta", "Delta", "Alpha", "Zeta"]);

        // A search finds only bosses with a kill.
        view.search = "ta".into();
        assert_eq!(names(&gallery(&panel, &view, &tracking)), ["Beta", "Delta"]);
        view.search.clear();
        view.types[1] = false;
        view.stages[0] = false;
        assert_eq!(names(&gallery(&panel, &view, &tracking)), ["Delta"]);
        view.stages[4] = false;
        let none = gallery(&panel, &view, &tracking);
        assert_eq!((none.page, none.pages), (0, 1));
        assert_eq!(none.empty, Some("No bosses match the filters."));
    }

    #[test]
    fn a_boss_from_a_tracker_opens_the_page_that_holds_it() {
        let panel = panel(
            (0..20)
                .map(|id| entry(&format!("Boss{id:02}"), 1, 1))
                .collect(),
        );
        let view = View {
            follow: Some("oteryn:creature.boss17".into()),
            ..View::default()
        };
        let shown = gallery(&panel, &view, &Tracking::default());
        assert_eq!((shown.page, shown.pages, shown.cards.len()), (2, 3, 4));
    }

    #[test]
    fn a_boss_without_a_loaded_name_shows_the_words_of_its_key() {
        let mut panel = BossEncounterPanel::default();
        let id = "oteryn:creature.fiona_firstdream";
        assert_eq!(boss_name(&panel, id), "Fiona Firstdream");
        panel.boss_names.insert(id.into(), "Fiona I".into());
        assert_eq!(boss_name(&panel, id), "Fiona I");
    }
}
