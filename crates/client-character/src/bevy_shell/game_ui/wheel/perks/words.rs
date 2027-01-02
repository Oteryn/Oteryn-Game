//! The server's lines about the perks in the words of the game. A line that is not known here is
//! shown as it came.
use super::{wording::GRADES, *};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as words;

/// A line of a list: what it is, how much of it at the right end, and what it means.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub name: String,
    pub value: String,
    pub about: String,
}
impl Row {
    pub fn new(name: impl Into<String>, value: String, about: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value,
            about: about.into(),
        }
    }
}

/// What a line of the server gives, in thousandths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Gain<'a> {
    pub name: &'a str,
    pub milli: u64,
    percent: bool,
}
/// The four gains of points, in the order of the original list.
pub(super) const DEDICATION: [(&str, bool); 4] = [
    ("Maximum health", false),
    ("Maximum mana", false),
    ("Capacity", false),
    ("Mitigation multiplier", true),
];

/// "12.75" as 12750.
fn thousandths(text: &str) -> Option<u64> {
    let (whole, rest) = text.split_once('.').unwrap_or((text, ""));
    if rest.len() > 3 {
        return None;
    }
    let rest = format!("{rest:0<3}").parse::<u64>().ok()?;
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(rest)
}
pub(super) fn decimal(milli: u64) -> String {
    let mut text = (milli / 1000).to_string();
    if !milli.is_multiple_of(1000) {
        text.push_str(format!(".{:03}", milli % 1000).trim_end_matches('0'));
    }
    text
}

impl<'a> Gain<'a> {
    pub fn read(line: &'a str) -> Option<Self> {
        let (name, value) = line.split_once(": +")?;
        let (number, unit) = value.split_once(' ').unwrap_or((value, ""));
        let percent = match unit {
            "" => false,
            "percentage points" => true,
            _ => return None,
        };
        label(name)?;
        Some(Self {
            name,
            milli: thousandths(number)?,
            percent,
        })
    }
    /// The gain of points that were not spent yet.
    pub fn nothing((name, percent): (&'a str, bool)) -> Self {
        Self {
            name,
            milli: 0,
            percent,
        }
    }
    pub fn dedicated(&self) -> bool {
        DEDICATION.iter().any(|(name, _)| *name == self.name)
    }
    fn value(&self) -> String {
        let sign = if self.percent { "%" } else { "" };
        // Nothing gained is a plain zero.
        let plus = if self.milli > 0 { "+" } else { "" };
        format!("{plus}{}{sign}", decimal(self.milli))
    }
    /// The entry of a list: "Hit Points" and "+40".
    pub fn entry(&self) -> Row {
        let multiplier = self.name == "Mitigation multiplier";
        let name = if multiplier {
            // The list has no room for the whole word.
            words("Mitigation Mult.", "Mnożnik mityg.")
        } else {
            label(self.name).unwrap_or("")
        };
        Row::new(
            name,
            self.value(),
            if multiplier { mitigation_help() } else { "" },
        )
    }
    /// What a slice gives: "+40 Hit Points".
    pub fn text(&self) -> String {
        format!("{} {}", self.value(), label(self.name).unwrap_or(""))
    }
}

fn label(name: &str) -> Option<&'static str> {
    Some(match name {
        "Maximum health" => tr!("Hit Points"),
        "Maximum mana" => tr!("Mana"),
        "Capacity" => tr!("Capacity"),
        "Mitigation multiplier" => tr!("Mitigation Multiplier"),
        "Life leech" => tr!("Life Leech"),
        "Mana leech" => tr!("Mana Leech"),
        "distance skill" => tr!("Distance Fighting"),
        "magic skill" => tr!("Magic Level"),
        "fist fighting skill" => tr!("Fist Fighting"),
        "weapon skill" => words(
            "Sword, Axe and Club Fighting",
            "Walka mieczem, toporem i obuchem",
        ),
        _ => return None,
    })
}

/// What `points` in a slice give together, from the line for one point.
pub(super) fn total(line: &str, points: u16) -> String {
    Gain::read(line).map_or_else(
        || line.to_owned(),
        |gain| {
            Gain {
                milli: gain.milli.saturating_mul(u64::from(points)),
                ..gain
            }
            .text()
        },
    )
}
/// What one point gives.
pub(super) fn each(line: &str) -> String {
    total(line, 1)
}

/// The name of a perk as the game writes it, from a key of the server.
fn proper(key: &str) -> String {
    art::perk_named(key).map_or_else(
        || {
            key.split(' ')
                .map(|word| {
                    let (first, rest) = word.split_at_checked(1).unwrap_or((word, ""));
                    format!("{}{rest}", first.to_uppercase())
                })
                .collect::<Vec<_>>()
                .join(" ")
        },
        str::to_owned,
    )
}

/// An entry of the list of conviction perks and its explanation; `None` where another box tells it.
pub(super) fn conviction(line: &str) -> Option<Row> {
    if line.starts_with("Gem Vessel nodes: ") {
        return None;
    }
    if let Some(gain) = Gain::read(line) {
        return Some(gain.entry());
    }
    if let Some(key) = line.strip_prefix("Conditional perk available: ") {
        let name = proper(key);
        let about = about(&name).to_owned();
        return Some(Row::new(name, String::new(), about));
    }
    if let Some((key, rest)) = line.split_once(": augment stage ") {
        let name = proper(key);
        let stage = rest.split(';').next().unwrap_or_default().trim();
        let stage = stage.parse::<usize>().unwrap_or(1).clamp(1, GRADES.len());
        let about = augment(&name).map_or_else(String::new, |stages| {
            (0..stage.min(2))
                .map(|index| format!("{}: {}", GRADES[index], stages[index]))
                .collect::<Vec<_>>()
                .join("\n")
        });
        return Some(Row::new(name, GRADES[stage - 1].into(), about));
    }
    Some(Row::new(line, String::new(), ""))
}

/// What the full slices with vessels add, in thousandths.
pub(super) fn vessel_damage(line: &str) -> Option<u64> {
    let (_, bonus) = line.strip_prefix("Gem Vessel nodes: ")?.split_once("(+")?;
    thousandths(bonus.split(' ').next()?)
}
/// What the stages of the revelation perks add, in thousandths.
pub(super) fn revelation_damage(line: &str) -> Option<u64> {
    let (_, value) = line.split_once(" · flat damage bonus: ")?;
    thousandths(value.split(' ').next()?)
}
pub(super) fn damage_and_healing(milli: u64) -> String {
    words("Damage and Healing +{}", "Obrażenia i leczenie +{}").replace("{}", &decimal(milli))
}

/// What a full slice gives beside its points.
pub(super) fn full(line: &str) -> Option<String> {
    if let Some(gain) = Gain::read(line) {
        return (!gain.dedicated()).then(|| gain.text());
    }
    if let Some(points) = line.strip_prefix("Domain Revelation progress: +") {
        return Some(
            words(
                "Adds {} points to the Revelation Perk of this domain.",
                "Dodaje {} punktów do atutu objawienia tej domeny.",
            )
            .replace("{}", points),
        );
    }
    let row = conviction(line)?;
    Some(if row.about.is_empty() {
        row.name
    } else {
        row.about
    })
}

/// "7200" seconds as "120 min".
fn duration(milli: u64) -> String {
    let seconds = milli / 1000;
    if !milli.is_multiple_of(1000) {
        format!("{} s", decimal(milli))
    } else if seconds >= 10_800 && seconds.is_multiple_of(3600) {
        format!("{} h", seconds / 3600)
    } else if seconds >= 60 && seconds.is_multiple_of(60) {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}

/// What a stage of a revelation perk gives, without the numbers that only the rules need.
pub fn stage_effects(effects: &[String]) -> Vec<String> {
    effects
        .iter()
        .filter(|line| !line.contains(": revelation stage "))
        .filter_map(|line| effect(line).unwrap_or_else(|| Some(line.clone())))
        .collect()
}
/// `None` for a line that is not an effect, `Some(None)` for an effect that is not told.
fn effect(line: &str) -> Option<Option<String>> {
    let (_, rest) = line.split_once(" · ")?;
    let (kind, value) = rest.split_once(": ")?;
    let (number, unit) = value.split_once(' ')?;
    let milli = thousandths(number)?;
    if matches!(kind, "flat healing bonus" | "reference base spell power") {
        return Some(None);
    }
    if kind == "flat damage bonus" {
        return Some(Some(damage_and_healing(milli)));
    }
    let value = match unit {
        "percent points" => format!("{}%", decimal(milli)),
        "seconds" => duration(milli),
        "multiplier" => format!("x{}", decimal(milli)),
        "flat" | "targets" | "mana" | "tiles" => decimal(milli),
        _ => return None,
    };
    let name = match kind {
        "restored max health" => words("Restored Hit Points", "Przywrócone punkty życia"),
        "restored max mana" => words("Restored Mana", "Przywrócona mana"),
        "exclusive overkill limit" => words("Overkill below", "Nadmiar obrażeń poniżej"),
        "spell cooldown reduction" => words(
            "All spell cooldowns reduced by",
            "Odnowienie czarów krótsze o",
        ),
        "cooldown" | "battle sign cooldown" | "shared cooldown" => tr!("Cooldown"),
        "duration" => words("Duration", "Czas trwania"),
        "additional targets" => words("Additional targets", "Dodatkowe cele"),
        "low health damage bonus" => words(
            "Extra damage to targets with low hit points",
            "Dodatkowe obrażenia celom z małym życiem",
        ),
        "high health damage bonus" => words(
            "Extra damage to targets with high hit points",
            "Dodatkowe obrażenia celom z dużym życiem",
        ),
        "exclusive target health limit" => {
            words("Target's hit points below", "Punkty życia celu poniżej")
        }
        "exclusive low target health limit" => words(
            "Strongest below hit points of",
            "Najsilniejsze przy punktach życia poniżej",
        ),
        "exclusive minimum target health" => {
            words("Target's hit points above", "Punkty życia celu powyżej")
        }
        "reference spell mana cost" => words("Mana Cost", "Koszt many"),
        "reference cast range" => words("Range", "Zasięg"),
        "reference chain jump range" => words("Jump range", "Zasięg skoku"),
        "reference explosion radius" => words("Explosion radius", "Promień wybuchu"),
        "explosion delay" => words("Explodes after", "Wybucha po"),
        "base damage bonus" => words("Base Damage", "Obrażenia bazowe"),
        "damage bonus" => words("Extra damage", "Dodatkowe obrażenia"),
        "field side length" => words("Field size", "Wielkość pola"),
        "missing health step" => words(
            "For each part of missing hit points",
            "Za każdą część brakującego życia",
        ),
        "damage reduction per step" | "damage reduction" => {
            words("Damage reduction", "Zmniejszenie obrażeń")
        }
        "damage bonus per step" => words("Extra damage", "Dodatkowe obrażenia"),
        "shield defensive multiplier" => words(
            "Damage reduction with a shield",
            "Zmniejszenie obrażeń z tarczą",
        ),
        "two handed offensive multiplier" => words(
            "Extra damage with a two-handed weapon",
            "Dodatkowe obrażenia z bronią dwuręczną",
        ),
        "critical hit chance" => words("Critical hit chance", "Szansa na trafienie krytyczne"),
        "critical extra damage" => tr!("Critical Extra Damage"),
        "flanking damage" => words("Damage beside the beam", "Obrażenia obok promienia"),
        "damage bonus per central target" => words(
            "Extra damage for each target in the beam",
            "Dodatkowe obrażenia za cel w promieniu",
        ),
        "central target cap" => words("Counted targets at most", "Najwięcej liczonych celów"),
        "other spell cooldown reduction per target" => words(
            "Other spells' cooldown reduced for each target by",
            "Odnowienie innych czarów krótsze za cel o",
        ),
        "other spell cooldown reduction cap" => words("Reduced at most by", "Krótsze najwyżej o"),
        "active energy beam length" => words("Energy Beam length", "Długość Energy Beam"),
        "active great energy beam length" => {
            words("Great Energy Beam length", "Długość Great Energy Beam")
        }
        "mastery flames fire damage bonus" => words(
            "Fire damage with Mastery: Flames",
            "Obrażenia od ognia z Mastery: Flames",
        ),
        "mastery thunder critical chance" => words(
            "Critical hit chance with Mastery: Thunder",
            "Szansa krytyczna z Mastery: Thunder",
        ),
        "mastery decay critical extra damage" => words(
            "Critical extra damage with Mastery: Decay",
            "Dodatkowe obrażenia krytyczne z Mastery: Decay",
        ),
        "healing bonus" => words("Extra healing", "Dodatkowe leczenie"),
        "low health healing multiplier" => words(
            "Extra healing at low hit points",
            "Dodatkowe leczenie przy małym życiu",
        ),
        "full harmony repeat delay" => words(
            "With full Harmony repeats after",
            "Przy pełnej Harmony powtarza się po",
        ),
        "full harmony repeat damage" => words("Repeated damage", "Powtórzone obrażenia"),
        "harmony base bonus" => words("Harmony base bonus", "Bazowa premia Harmony"),
        "autoattack mantra damage" => words(
            "Mantra added to auto attacks",
            "Mantra dodana do zwykłych ataków",
        ),
        _ => return None,
    };
    Some(Some(format!("{name}: {value}")))
}

/// What a perk does in one or two sentences; empty for a perk that is not known.
pub fn about(name: &str) -> &'static str {
    let (english, polish) = match name {
        "Gift of Life" => (
            "Allows you to survive an otherwise fatal blow.",
            "Pozwala przeżyć cios, który by cię zabił.",
        ),
        "Executioner's Throw" => (
            "A throwing attack that deals massive damage to enemies with low hit points.",
            "Rzut bronią, który zadaje ogromne obrażenia wrogom z małym życiem.",
        ),
        "Combat Mastery" => (
            "Improves your combat prowess based on the equipment you use and on your missing hit points.",
            "Poprawia walkę zależnie od używanego wyposażenia i brakującego życia.",
        ),
        "Divine Grenade" => (
            "Deploys a powerful delayed effect that deals holy damage.",
            "Zostawia ładunek, który po chwili zadaje obrażenia od świętości.",
        ),
        "Divine Empowerment" => (
            "This support spell creates a field that increases your dealt damage.",
            "Ten czar tworzy pole, które zwiększa zadawane obrażenia.",
        ),
        "Beam Mastery" => (
            "Boosts all of your beam spells and unlocks a beam spell that deals death damage.",
            "Wzmacnia wszystkie promienie i odblokowuje promień, który zadaje obrażenia od śmierci.",
        ),
        "Lord of Destruction" => (
            "Improves your mastery of fire, energy and death.",
            "Wzmacnia twoje mistrzostwo ognia, energii i śmierci.",
        ),
        "Twin Bursts" => (
            "Powerful ring spells that deal ice or earth damage and are enhanced against targets with high hit points.",
            "Potężne czary wokół ciebie od lodu lub ziemi, silniejsze przeciw celom z dużym życiem.",
        ),
        "Blessing of the Grove" => (
            "Increases your healing if the target's hit points are below certain thresholds.",
            "Zwiększa leczenie, gdy życie celu spadnie poniżej progów.",
        ),
        "Spiritual Outburst" => (
            "A powerful spell that consumes Harmony to release a massive chain attack.",
            "Potężny czar, który zużywa Harmony i przeskakuje między wrogami.",
        ),
        "Ascetic" => (
            "Improves all spenders and allows mantra to improve the damage of your attacks.",
            "Wzmacnia czary zużywające Harmony, a mantra zwiększa obrażenia ataków.",
        ),
        name if name.starts_with("Avatar of ") => (
            "Transforms you into a powerful form that reduces damage taken and increases damage dealt.",
            "Zmienia cię w potężną postać, która otrzymuje mniej obrażeń i zadaje więcej.",
        ),
        "Battle Instinct" => (
            "Gain +6 shielding and +1 sword/axe/club fighting when 5 creatures are on adjacent squares. For each additional creature, up to a maximum of 8, you get +6 shielding and +1 sword/axe/club fighting more.",
            "Daje +6 obrony tarczą i +1 walki mieczem, toporem i obuchem, gdy na sąsiednich polach stoi 5 stworzeń. Każde kolejne stworzenie, najwyżej 8, daje kolejne +6 i +1.",
        ),
        "Battle Healing" => (
            "Healing spells have 10% increased healing. This bonus is doubled when wearing a shield.",
            "Czary leczące leczą o 10% więcej. Z tarczą premia jest podwójna.",
        ),
        "Positional Tactics" => (
            "Gain +3 distance fighting while no monster is within 1 square. Otherwise gain +3 holy magic level and +3 healing magic level.",
            "Daje +3 walki dystansowej, gdy żaden potwór nie stoi na sąsiednim polu. W przeciwnym razie daje +3 poziomu magii świętej i leczącej.",
        ),
        "Ballistic Mastery" => (
            "The critical extra damage for attacks with a crossbow is increased by 10%. While wielding a bow your attacks and spells have +4% physical and holy pierce.",
            "Dodatkowe obrażenia krytyczne ataków z kuszy rosną o 10%. Z łukiem ataki i czary mają +4% przebicia fizycznego i świętego.",
        ),
        "Runic Mastery" => (
            "If you use a rune, you have a 25% chance of increasing your magic level by 10%, or by 20% if you use a rune that can be created by your vocation.",
            "Gdy użyjesz runy, masz 25% szansy na poziom magii wyższy o 10%, a o 20%, jeśli runę może stworzyć twoja profesja.",
        ),
        "Focus Mastery" => (
            "Increases the damage of your next damage spell by 35% within 12 seconds after casting a focus spell. Reduces the group cooldown of focus spells by 2 seconds.",
            "Zwiększa o 35% obrażenia następnego czaru w ciągu 12 sekund od czaru skupienia. Skraca odnowienie grupy czarów skupienia o 2 sekundy.",
        ),
        "Healing Link" => (
            "If you heal someone with Nature's Embrace or Heal Friend, you also heal yourself for 25% of the applied healing.",
            "Gdy leczysz kogoś czarem Nature's Embrace lub Heal Friend, leczysz też siebie za 25% tej wartości.",
        ),
        "Guiding Presence" => (
            "Gain an aura that shares your mantra with members of your group and increases your passive party bonuses by 33%.",
            "Daje aurę, która dzieli twoją mantrę z drużyną i zwiększa twoje stałe premie drużynowe o 33%.",
        ),
        "Sanctuary" => (
            "Your damage and healing with attacks, spells and runes is increased by 10% when hitting adjacent targets. Consuming Harmony creates a field lasting 5 seconds, increasing your damage and healing done by 2% for each Harmony consumed.",
            "Obrażenia i leczenie z ataków, czarów i run rosną o 10% przy sąsiednich celach. Zużycie Harmony tworzy pole na 5 sekund, które zwiększa obrażenia i leczenie o 2% za każdą zużytą Harmony.",
        ),
        _ => return "",
    };
    words(english, polish)
}

/// What the first and the second full slice of an augment perk give, in English and Polish.
pub type Stages = [(&'static str, &'static str); 2];
pub const AUGMENTS: [(&str, Stages); 25] = [
    (
        "Augmented Front Sweep",
        [
            ("+40% Base Damage", "+40% obrażeń bazowych"),
            ("Expanded Shape", "Większy obszar"),
        ],
    ),
    (
        "Augmented Shield Slam",
        [
            ("Adds 15% life leech to this spell", "Czar wysysa 15% życia"),
            (
                "-25% damage from the next hostile auto attack",
                "-25% obrażeń od następnego zwykłego ataku wroga",
            ),
        ],
    ),
    (
        "Augmented Groundshaker",
        [
            ("-2s Cooldown", "-2 s odnowienia"),
            ("+12.5% Base Damage", "+12.5% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Intense Wound Cleansing",
        [
            ("+125% Base Healing", "+125% leczenia bazowego"),
            ("-60s Cooldown", "-60 s odnowienia"),
        ],
    ),
    (
        "Augmented Fierce Berserk",
        [
            ("-30 Mana Cost", "-30 kosztu many"),
            ("+10% Base Damage", "+10% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Ethereal Barrage",
        [
            ("Adds 10% life leech to this spell", "Czar wysysa 10% życia"),
            (
                "Adds 10% critical hit chance for this spell.",
                "+10% szansy na trafienie krytyczne tym czarem",
            ),
        ],
    ),
    (
        "Augmented Strong Ethereal Spear",
        [
            ("-2s Cooldown", "-2 s odnowienia"),
            ("+380% Base Damage", "+380% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Divine Dazzle",
        [
            (
                "Jumps to +2 additional targets",
                "Przeskakuje na 2 cele więcej",
            ),
            (
                "Duration increased; -8s Cooldown",
                "Dłuższy czas trwania; -8 s odnowienia",
            ),
        ],
    ),
    (
        "Augmented Divine Barrage",
        [
            ("+8% Base Damage", "+8% obrażeń bazowych"),
            ("+12% Base Damage", "+12% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Divine Caldera",
        [
            ("-20 Mana Cost", "-20 kosztu many"),
            ("+10% Base Damage", "+10% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Focus Spells",
        [
            (
                "+5% Base Damage for Hell's Core and Rage of the Skies",
                "+5% obrażeń bazowych Hell's Core i Rage of the Skies",
            ),
            (
                "-4s Cooldown; Focus secondary group cooldown -4s for Hell's Core and Rage of the Skies",
                "-4 s odnowienia i -4 s odnowienia grupy skupienia dla Hell's Core i Rage of the Skies",
            ),
        ],
    ),
    (
        "Augmented Special Spells",
        [
            (
                "-4s Cooldown for Lightning, Strong Energy Strike and Strong Flame Strike",
                "-4 s odnowienia Lightning, Strong Energy Strike i Strong Flame Strike",
            ),
            (
                "+50% Base Damage for Lightning, Strong Energy Strike and Strong Flame Strike",
                "+50% obrażeń bazowych Lightning, Strong Energy Strike i Strong Flame Strike",
            ),
        ],
    ),
    (
        "Augmented Death Echo",
        [
            ("-2s Cooldown", "-2 s odnowienia"),
            ("+12% Base Damage", "+12% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Energy Wave",
        [
            ("Affected area enlarged", "Większy obszar działania"),
            ("+10% Base Damage", "+10% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Great Fire Wave",
        [
            (
                "Adds 15% critical extra damage for this spell.",
                "+15% dodatkowych obrażeń krytycznych tego czaru",
            ),
            ("+5% Base Damage", "+5% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Forked Spells",
        [
            (
                "-2s Cooldown for Forked Thorns and Forked Glacier",
                "-2 s odnowienia Forked Thorns i Forked Glacier",
            ),
            (
                "Jumps to +1 additional target for Forked Thorns and Forked Glacier",
                "Forked Thorns i Forked Glacier przeskakują na 1 cel więcej",
            ),
        ],
    ),
    (
        "Augmented Mass Healing",
        [
            ("+4% Base Healing", "+4% leczenia bazowego"),
            ("Affected area enlarged", "Większy obszar działania"),
        ],
    ),
    (
        "Augmented Heal Friend",
        [
            ("+4% Base Healing", "+4% leczenia bazowego"),
            ("+6% Base Healing", "+6% leczenia bazowego"),
        ],
    ),
    (
        "Augmented Terra Wave",
        [
            ("+6.5% Base Damage", "+6.5% obrażeń bazowych"),
            ("Adds 10% life leech to this spell", "Czar wysysa 10% życia"),
        ],
    ),
    (
        "Augmented Strong Ice Wave",
        [
            ("+6% Base Damage", "+6% obrażeń bazowych"),
            ("Expanded Shape", "Większy obszar"),
        ],
    ),
    (
        "Augmented Chained Penance",
        [
            (
                "Jumps to +1 additional target",
                "Przeskakuje na 1 cel więcej",
            ),
            ("+18% Base Damage", "+18% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Mass Spirit Mend",
        [
            ("+8% Base Healing", "+8% leczenia bazowego"),
            ("-4s Cooldown", "-4 s odnowienia"),
        ],
    ),
    (
        "Augmented Mystic Repulse",
        [
            ("-4s Cooldown", "-4 s odnowienia"),
            ("+60% Base Damage", "+60% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Flurry of Blows",
        [
            ("Affected area enlarged", "Większy obszar działania"),
            ("+15% Base Damage", "+15% obrażeń bazowych"),
        ],
    ),
    (
        "Augmented Thousand Fist Blows",
        [
            (
                "Adds 40% critical extra damage for this spell.",
                "+40% dodatkowych obrażeń krytycznych tego czaru",
            ),
            ("-4s Cooldown", "-4 s odnowienia"),
        ],
    ),
];
/// The levels I and II of an augment perk.
pub(super) fn augment(name: &str) -> Option<[&'static str; 2]> {
    AUGMENTS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, stages)| stages.map(|(english, polish)| words(english, polish)))
}

pub(super) fn damage_and_healing_row(milli: u64) -> Row {
    let name = words("Damage and Healing", "Obrażenia i leczenie");
    Row::new(name, format!("+{}", decimal(milli)), "")
}
pub(super) fn stage(stage: usize) -> String {
    words("Stage {}", "Etap {}").replace("{}", &stage.to_string())
}
pub(super) fn mitigation_help() -> &'static str {
    words(
        "The mitigation multiplier increases your mitigation multiplicatively.",
        "Mnożnik mitygacji zwiększa mitygację przez mnożenie.",
    )
}
/// Why the wheel of this character cannot be changed.
pub(super) fn not_eligible() -> &'static str {
    words(
        "Only a promoted character with Premium and at least level 51 can use the Wheel of Destiny.",
        "Z koła przeznaczenia korzysta tylko postać z promocją, Premium i co najmniej 51 poziomem.",
    )
}

/// What the headings of the lists mean.
pub(super) fn dedication_help() -> &'static str {
    words(
        "Every promotion point you spend in a slice gives its dedication perk at once.\nThe mitigation multiplier increases your mitigation multiplicatively.",
        "Każdy punkt awansu w polu od razu daje jego atut oddania.\nMnożnik mitygacji zwiększa mitygację przez mnożenie.",
    )
}
pub(super) fn conviction_help() -> &'static str {
    words(
        "A conviction perk is active when its slice is full.\nA spell augment has two levels: the first full slice gives level I, the second level II.",
        "Atut przekonania działa, gdy jego pole jest pełne.\nWzmocnienie czaru ma dwa poziomy: pierwsze pełne pole daje poziom I, drugie poziom II.",
    )
}
pub(super) fn vessel_help() -> &'static str {
    words(
        "Full Gem Vessel slices open vessels for gems. Every mod of a gem in an open vessel is active.",
        "Pełne pola Gem Vessel otwierają naczynia na klejnoty. Każdy mod klejnotu w otwartym naczyniu działa.",
    )
}
pub(super) fn revelation_help() -> &'static str {
    words(
        "To unlock a Revelation Perk, spend promotion points in its domain. Stage 1 needs 250 points, stage 2 needs 500 and stage 3 needs 1000.\nEach stage also raises your damage and healing: by 4, 9 or 20.",
        "Aby odblokować atut objawienia, wydaj punkty awansu w jego domenie. Stopień 1 wymaga 250 punktów, stopień 2 wymaga 500, a stopień 3 wymaga 1000.\nKażdy stopień zwiększa też obrażenia i leczenie: o 4, 9 lub 20.",
    )
}
/// The keys that change how much a right-click adds.
pub(super) fn keys() -> &'static str {
    words(
        "Hold Alt to add 1 point, Shift to add 50 or Ctrl to add 100.",
        "Alt dodaje 1 punkt, Shift dodaje 50, a Ctrl dodaje 100.",
    )
}
/// Why the buttons that take points back do nothing.
pub(super) fn removal_refused() -> &'static str {
    words(
        "You cannot remove promotion points while you are in a fight.\nGo to a protection zone or wait until the fight is over.",
        "Nie możesz zabrać punktów awansu podczas walki.\nWejdź do strefy ochronnej albo poczekaj do końca walki.",
    )
}
pub(super) fn vessel_slice(bonus: u32) -> String {
    words(
        "Each node grants +{} Damage / Healing and unlocks a vessel in the Gem Atelier.",
        "Każde pełne pole daje +{} do obrażeń i leczenia i otwiera naczynie w pracowni klejnotów.",
    )
    .replace("{}", &bonus.to_string())
}
