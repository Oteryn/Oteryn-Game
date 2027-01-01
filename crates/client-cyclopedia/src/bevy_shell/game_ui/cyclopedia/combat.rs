//! The Offence, Defence and Misc. pages: totals with their sources under them, in two columns,
//! without the rows that are zero (`tab/character/character.lua`, `renderAndSkipZeroStats`).
use super::{
    CharacterTab, CyclopediaCharacterPanel,
    draw::{Draw, grey, label_ink, value_ink},
    live::Live,
    rows, stats,
    widgets::{Scene, localized},
};
use crate::bevy_shell::{
    game_ui::parts::{self, HoverText, LocalPicture, Picture, Tile},
    ui::sheet,
};
use bevy::prelude::*;
use oteryn_client_runtime::cyclopedia_character::combat::{
    CombatStat, CombatStatUnit, CombatStats,
};
use oteryn_client_ui::cyclopedia_character as model;

const GOOD: Color = Color::srgb_u8(68, 173, 37);
const BAD: Color = Color::srgb_u8(255, 153, 0);

/// The server's `element_id` in its order, with the picture of each damage type.
const ELEMENTS: [(&str, &str, &str); 7] = [
    (
        "Physical",
        "Fizyczne",
        "images/monster-icon-physical-resist.png",
    ),
    ("Fire", "Ogień", "images/monster-icon-fire-resist.png"),
    ("Earth", "Ziemia", "images/monster-icon-earth-resist.png"),
    ("Energy", "Energia", "images/monster-icon-energy-resist.png"),
    ("Ice", "Lód", "images/monster-icon-ice-resist.png"),
    ("Holy", "Świętość", "images/monster-icon-holy-resist.png"),
    ("Death", "Śmierć", "images/monster-icon-death-resist.png"),
];
/// The resistances in the order of `ELEMENTS`.
const RESISTANCES: [CombatStat; 7] = [
    CombatStat::AbsorbPhysical,
    CombatStat::AbsorbFire,
    CombatStat::AbsorbEarth,
    CombatStat::AbsorbEnergy,
    CombatStat::AbsorbIce,
    CombatStat::AbsorbHoly,
    CombatStat::AbsorbDeath,
];

/// One line of a page.
#[derive(Debug, PartialEq)]
struct Line {
    label: String,
    /// Empty for a heading.
    value: String,
    /// It is a source of the total above it.
    part: bool,
    ink: Color,
    /// The damage type whose picture stands at the end of the line.
    element: Option<usize>,
}
type Columns = [Vec<Line>; 2];
/// A value and the words of the line that shows it.
type Entry = (CombatStat, &'static str);

/// `setSkillValueWithTooltips` and `renderCharacterStat`: a zero or unknown value has no line,
/// a percentage has at most two decimals and a positive one a plus sign.
fn amount(stats: &CombatStats, key: CombatStat) -> Option<String> {
    let raw = stats.get(key)?;
    if key.unit() != CombatStatUnit::PartsPerMillion {
        return (raw != 0).then(|| raw.to_string());
    }
    let hundredths = raw.div_euclid(100);
    let sign = if raw > 0 { "+ " } else { "" };
    (hundredths != 0).then(|| format!("{sign}{}%", hundredths as f64 / 100.))
}

fn heading(text: &str) -> Line {
    Line {
        label: text.to_owned(),
        value: String::new(),
        part: false,
        ink: value_ink(),
        element: None,
    }
}

/// A total and the sources it is made of.
fn group(lines: &mut Vec<Line>, stats: &CombatStats, total: Entry, parts: &[Entry]) {
    let entries = std::iter::once((total, false)).chain(parts.iter().map(|part| (*part, true)));
    for ((key, label), part) in entries {
        if let Some(value) = amount(stats, key) {
            lines.push(Line {
                label: label.to_owned(),
                value,
                part,
                ink: value_ink(),
                element: None,
            });
        }
    }
}

/// A heading with the lines under it; without lines there is no heading.
fn section(lines: &mut Vec<Line>, title: &str, entries: impl IntoIterator<Item = Line>) {
    let mut entries = entries.into_iter().peekable();
    if entries.peek().is_some() {
        lines.push(heading(title));
        lines.extend(entries);
    }
}

/// The skill the server names by its number, as a source.
fn skill_source(id: Option<i64>) -> &'static str {
    match id {
        Some(6) => localized("From Shielding", "Z obrony tarczą"),
        Some(7) => localized("From Distance Fighting", "Z walki dystansowej"),
        Some(8) => localized("From Sword Fighting", "Z walki mieczem"),
        Some(9) => localized("From Club Fighting", "Z walki obuchem"),
        Some(10) => localized("From Axe Fighting", "Z walki toporem"),
        Some(11) => localized("From Fist Fighting", "Z walki wręcz"),
        _ => localized("From Skill", "Z umiejętności"),
    }
}

/// The numbered lines of the seven distances.
fn ranges(stats: &CombatStats, keys: [CombatStat; 7]) -> Vec<Line> {
    (1..)
        .zip(keys)
        .filter_map(|(range, key)| {
            Some(Line {
                label: format!("{} {range}", localized("Range", "Odległość")),
                value: amount(stats, key)?,
                part: true,
                ink: value_ink(),
                element: None,
            })
        })
        .collect()
}

fn offence(stats: &CombatStats) -> Columns {
    use CombatStat::*;
    let equipment = localized("From Equipment", "Z ekwipunku");
    let imbuement = localized("From Imbuements", "Z nasyceń");
    let wheel = localized("From Wheel of Destiny", "Z Koła Przeznaczenia");
    let base = localized("From Flat Bonus", "Z podstawy");
    let concoction = localized("From Concoctions", "Z mikstur");
    let amplification = localized("From Amplification", "Ze wzmocnienia");
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let flat = localized("Flat Damage and Healing", "Stałe obrażenia i leczenie");
    group(&mut left, stats, (FlatDamageHealing, flat), &[]);
    let element = |key| {
        stats
            .get(key)
            .and_then(|id| usize::try_from(id).ok())
            .filter(|id| *id < ELEMENTS.len())
    };
    for (total, kind, parts) in [
        (
            (AttackTotal, localized("Attack Value", "Wartość ataku")),
            AttackElement,
            &[
                (AttackEquipment, equipment),
                (AttackSkill, skill_source(stats.get(AttackSkillId))),
                (
                    AttackFightMode,
                    localized("From Combat Tactics", "Z taktyki walki"),
                ),
            ][..],
        ),
        (
            (
                ConvertedDamage,
                localized("Converted Damage", "Przemienione obrażenia"),
            ),
            ConvertedElement,
            &[],
        ),
    ] {
        let at = left.len();
        group(&mut left, stats, total, parts);
        if let Some(line) = left.get_mut(at).filter(|line| !line.part) {
            line.element = element(kind);
        }
    }
    let life = localized("Life Leech", "Kradzież życia");
    group(
        &mut left,
        stats,
        (LifeLeech, life),
        &[
            (LifeLeechEquipment, equipment),
            (LifeLeechImbuement, imbuement),
            (LifeLeechWheel, wheel),
        ],
    );
    let mana = localized("Mana Leech", "Kradzież many");
    group(
        &mut left,
        stats,
        (ManaLeech, mana),
        &[
            (ManaLeechEquipment, equipment),
            (ManaLeechImbuement, imbuement),
            (ManaLeechWheel, wheel),
        ],
    );
    group(
        &mut left,
        stats,
        (Onslaught, localized("Onslaught", "Natarcie")),
        &[
            (OnslaughtEquipment, equipment),
            (OnslaughtAmplification, amplification),
        ],
    );
    let mut critical = Vec::new();
    group(
        &mut critical,
        stats,
        (CriticalChance, localized("Chance", "Szansa")),
        &[
            (CriticalChanceBase, base),
            (CriticalChanceEquipment, equipment),
            (CriticalChanceImbuement, imbuement),
            (CriticalChanceWheel, wheel),
            (CriticalChanceConcoction, concoction),
        ],
    );
    group(
        &mut critical,
        stats,
        (
            CriticalDamage,
            localized("Extra Damage", "Dodatkowe obrażenia"),
        ),
        &[
            (CriticalDamageBase, base),
            (CriticalDamageEquipment, equipment),
            (CriticalDamageImbuement, imbuement),
            (CriticalDamageWheel, wheel),
        ],
    );
    section(
        &mut right,
        localized("Critical Hit", "Trafienie krytyczne"),
        critical,
    );
    group(
        &mut right,
        stats,
        (Cleave, localized("Cleave", "Rozcięcie")),
        &[],
    );
    section(
        &mut right,
        localized("Distance Fighting Accuracy", "Celność w walce dystansowej"),
        ranges(
            stats,
            [
                Accuracy1, Accuracy2, Accuracy3, Accuracy4, Accuracy5, Accuracy6, Accuracy7,
            ],
        ),
    );
    section(
        &mut right,
        localized(
            "Perfect Shot Damage Bonus",
            "Premia obrażeń idealnego strzału",
        ),
        ranges(
            stats,
            [
                PerfectShot1,
                PerfectShot2,
                PerfectShot3,
                PerfectShot4,
                PerfectShot5,
                PerfectShot6,
                PerfectShot7,
            ],
        ),
    );
    [left, right]
}

fn defence(stats: &CombatStats) -> Columns {
    use CombatStat::*;
    let equipment = localized("From Equipment", "Z ekwipunku");
    let wheel = localized("From Wheel of Destiny", "Z Koła Przeznaczenia");
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for (total, parts) in [
        (
            (DefenceTotal, localized("Defence Value", "Wartość obrony")),
            &[
                (DefenceEquipment, equipment),
                (DefenceWheel, wheel),
                (ShieldingSkill, skill_source(stats.get(DefenceSkillId))),
            ][..],
        ),
        ((Armor, localized("Armor Value", "Wartość pancerza")), &[]),
        ((Mantra, localized("Mantra Value", "Wartość mantry")), &[]),
        (
            (Mitigation, localized("Mitigation", "Redukcja obrażeń")),
            &[
                (
                    MitigationSkill,
                    localized("From Shielding", "Z obrony tarczą"),
                ),
                (MitigationEquipment, equipment),
                (MitigationWheel, wheel),
            ],
        ),
        (
            (Dodge, localized("Dodge", "Unik")),
            &[
                (DodgeEquipment, equipment),
                (
                    DodgeAmplification,
                    localized("From Amplification", "Ze wzmocnienia"),
                ),
                (DodgeWheel, wheel),
            ],
        ),
        (
            (
                MagicShieldCapacity,
                localized("Magic Shield Capacity", "Pojemność magicznej tarczy"),
            ),
            &[
                (MagicShieldCapacityFlat, localized("Flat", "Wartość stała")),
                (MagicShieldCapacityBonus, localized("Percent", "Procentowo")),
            ],
        ),
        (
            (
                PhysicalReflection,
                localized("Reflect Physical", "Odbicie obrażeń fizycznych"),
            ),
            &[],
        ),
    ] {
        group(&mut left, stats, total, parts);
    }
    let resistances = RESISTANCES.into_iter().enumerate().filter_map(|(at, key)| {
        let raw = stats.get(key)?;
        let (en, pl, _) = ELEMENTS[at];
        Some(Line {
            label: localized(en, pl).to_owned(),
            value: format!("{:+.2}%", raw as f64 / 10_000.),
            part: true,
            ink: match raw.signum() {
                1 => GOOD,
                -1 => BAD,
                _ => Color::WHITE,
            },
            element: Some(at),
        })
    });
    // These have no picture of their own.
    let more = [
        (AbsorbDrown, localized("Drowning", "Utonięcie")),
        (AbsorbLifeDrain, localized("Life Drain", "Wysysanie życia")),
        (AbsorbManaDrain, localized("Mana Drain", "Wysysanie many")),
        (AbsorbHealing, localized("Healing", "Leczenie")),
    ];
    let more = more.into_iter().filter_map(|(key, label)| {
        let raw = stats.get(key)?;
        Some(Line {
            label: label.to_owned(),
            value: format!("{:+.2}%", raw as f64 / 10_000.),
            part: true,
            ink: match raw.signum() {
                1 => GOOD,
                -1 => BAD,
                _ => Color::WHITE,
            },
            element: None,
        })
    });
    section(
        &mut right,
        localized("Resistances", "Odporności"),
        resistances.chain(more),
    );
    [left, right]
}

fn misc(panel: &CyclopediaCharacterPanel, stats: &CombatStats) -> Columns {
    use CombatStat::*;
    let equipment = localized("From Equipment", "Z ekwipunku");
    let amplification = localized("From Amplification", "Ze wzmocnienia");
    let mut left = Vec::new();
    group(
        &mut left,
        stats,
        (Momentum, localized("Momentum", "Impet")),
        &[
            (MomentumEquipment, equipment),
            (MomentumAmplification, amplification),
            (
                MomentumWheel,
                localized("From Wheel of Destiny", "Z Koła Przeznaczenia"),
            ),
        ],
    );
    group(
        &mut left,
        stats,
        (Transcendence, localized("Transcendence", "Transcendencja")),
        &[
            (TranscendenceEquipment, equipment),
            (TranscendenceAmplification, amplification),
        ],
    );
    group(
        &mut left,
        stats,
        (Amplification, localized("Amplification", "Wzmocnienie")),
        &[],
    );
    if let (Some(held), Some(most)) = (stats.get(Blessings), stats.get(MaximumBlessings)) {
        left.push(Line {
            value: format!("{held}/{most}"),
            ..heading(localized("Blessings", "Błogosławieństwa"))
        });
    }
    // Another character's potions are only known from this page.
    if panel.target.is_some()
        && let Some(seconds) = stats.get(WealthDuplexSeconds).filter(|left| *left > 0)
    {
        left.push(Line {
            value: format!("{}:{:02}", seconds / 60, seconds % 60),
            ..heading(localized("Wealth Duplex", "Podwójne bogactwo"))
        });
    }
    left.extend(model::misc_cards(panel).into_iter().map(|card| {
        let (label, value) = rows::card(card);
        Line {
            value,
            ..heading(&label)
        }
    }));
    [left, Vec::new()]
}

fn draw_line(draw: &mut Draw, column: Entity, line: &Line) {
    if line.value.is_empty() {
        draw.text(column, line.label.as_str(), value_ink());
        return;
    }
    let row = draw.node(
        column,
        sheet::named(if line.part {
            "cyclopedia.stat.part"
        } else {
            "cyclopedia.pair"
        }),
    );
    let ink = if line.part { label_ink() } else { grey(192) };
    draw.text(row, line.label.as_str(), ink);
    draw.text(row, line.value.as_str(), line.ink);
    if let Some(&(en, pl, picture)) = line.element.and_then(|at| ELEMENTS.get(at)) {
        parts::icon(
            draw.commands,
            draw.skins,
            row,
            LocalPicture::whole(picture, 9, 9),
            9.,
        );
        draw.commands
            .entity(row)
            .try_insert((HoverText(localized(en, pl).to_owned()), Pickable::default()));
    }
}

/// The running potions as pictures with the time they have left.
fn concoctions(draw: &mut Draw, column: Entity, scene: &Scene) {
    let running = &scene.facts.concoctions;
    if running.is_empty() {
        return;
    }
    let title = localized("Active Concoctions", "Działające mikstury");
    draw.text(column, title, value_ink());
    let grid = draw.node(column, sheet::named("cyclopedia.concoctions"));
    for potion in running {
        let cell = draw.node(grid, sheet::named("cyclopedia.concoction"));
        parts::tile(
            draw.commands,
            draw.skins,
            cell,
            Tile {
                picture: Picture::item_key(&format!("oteryn:item.tibia.i{}", potion.item), 1),
                hover: potion.name.to_owned(),
                ..default()
            },
        );
        let left = Live::Until(potion.ends);
        let time = draw.text(cell, left.clock(std::time::Instant::now()), value_ink());
        draw.commands.entity(time).try_insert(left);
    }
}

/// Returns whether the server has answered the page.
pub(super) fn page(
    draw: &mut Draw,
    parent: Entity,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) -> bool {
    let Some(stats) = panel.combat.as_ref().filter(|s| s.tab() == panel.tab) else {
        return false;
    };
    let lines = match panel.tab {
        CharacterTab::Offence => offence(stats),
        CharacterTab::Defence => defence(stats),
        _ => misc(panel, stats),
    };
    let columns = draw.node(parent, sheet::named("cyclopedia.general"));
    let left = stats::half(draw, columns);
    parts::mark(
        draw.commands,
        columns,
        sheet::layout("cyclopedia.divider", Node::default()),
        grey(20),
    );
    let right = stats::half(draw, columns);
    for (column, lines) in [left, right].into_iter().zip(&lines) {
        for line in lines {
            draw_line(draw, column, line);
        }
    }
    if panel.tab == CharacterTab::Misc {
        concoctions(draw, right, scene);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::{Language, with_language};

    fn observed(
        tab: CharacterTab,
        values: &[(CombatStat, i64)],
    ) -> Result<CombatStats, &'static str> {
        let mut stats = CombatStats::new(tab, 1, 1, 1).map_err(|_| "combat tab")?;
        for (key, value) in values {
            stats.set(*key, *value).map_err(|_| "combat value")?;
        }
        Ok(stats)
    }
    fn read(lines: &[Line]) -> Vec<(&str, &str, bool)> {
        lines
            .iter()
            .map(|line| (line.label.as_str(), line.value.as_str(), line.part))
            .collect()
    }

    #[test]
    fn offence_names_skills_and_sources_and_leaves_out_zero_and_unknown() -> Result<(), &'static str>
    {
        use CombatStat::*;
        let stats = observed(
            CharacterTab::Offence,
            &[
                (AttackTotal, 50),
                (AttackEquipment, 40),
                (AttackSkillId, 8),
                (AttackSkill, 13),
                (AttackFightMode, -3),
                (AttackElement, 0),
                (ConvertedDamage, 200_000),
                (ConvertedElement, 4),
                (LifeLeech, 0),
                (CriticalChance, 50_000),
                (CriticalChanceBase, 50_000),
                (Accuracy2, 900_000),
                (PerfectShot1, 0),
                (PerfectShot3, 25),
            ],
        )?;
        with_language(Language::En, || {
            let [left, right] = offence(&stats);
            assert_eq!(
                read(&left),
                [
                    ("Attack Value", "50", false),
                    ("From Equipment", "40", true),
                    ("From Sword Fighting", "13", true),
                    ("From Combat Tactics", "-3", true),
                    ("Converted Damage", "+ 20%", false),
                ]
            );
            assert_eq!((left[0].element, left[4].element), (Some(0), Some(4)));
            assert_eq!(
                read(&right),
                [
                    ("Critical Hit", "", false),
                    ("Chance", "+ 5%", false),
                    ("From Flat Bonus", "+ 5%", true),
                    ("Distance Fighting Accuracy", "", false),
                    ("Range 2", "+ 90%", true),
                    ("Perfect Shot Damage Bonus", "", false),
                    ("Range 3", "25", true),
                ]
            );
        });
        with_language(Language::Pl, || {
            let [left, _] = offence(&stats);
            assert_eq!(read(&left)[3], ("Z taktyki walki", "-3", true));
        });
        Ok(())
    }

    #[test]
    fn known_resistances_show_even_at_zero_with_picture_and_colour() -> Result<(), &'static str> {
        use CombatStat::*;
        let stats = observed(
            CharacterTab::Defence,
            &[
                (MitigationWheel, 2_500),
                (AbsorbPhysical, 0),
                (AbsorbFire, -12_500),
                (AbsorbDeath, 80_000),
            ],
        )?;
        with_language(Language::En, || {
            let [left, right] = defence(&stats);
            assert_eq!(read(&left), [("From Wheel of Destiny", "+ 0.25%", true)]);
            assert_eq!(
                read(&right),
                [
                    ("Resistances", "", false),
                    ("Physical", "+0.00%", true),
                    ("Fire", "-1.25%", true),
                    ("Death", "+8.00%", true),
                ]
            );
            let looks: Vec<_> = right[1..]
                .iter()
                .map(|line| (line.element, line.ink))
                .collect();
            assert_eq!(
                looks,
                [(Some(0), Color::WHITE), (Some(1), BAD), (Some(6), GOOD),]
            );
        });
        Ok(())
    }

    #[test]
    fn the_blessings_are_one_line() -> Result<(), &'static str> {
        let stats = observed(
            CharacterTab::Misc,
            &[
                (CombatStat::Blessings, 0),
                (CombatStat::MaximumBlessings, 8),
            ],
        )?;
        with_language(Language::En, || {
            let [left, _] = misc(&CyclopediaCharacterPanel::default(), &stats);
            assert_eq!(read(&left), [("Blessings", "0/8", false)]);
        });
        Ok(())
    }
}
