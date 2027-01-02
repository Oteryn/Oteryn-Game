//! What the server's perk descriptions and results say, in the words of OTClient's
//! `game_proficiency`. The server sends `kind (field: value, ...)`; anything else is shown as is.
use super::{art, parts::LocalPicture};
use bevy::prelude::Color;

/// A perk as the player reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Perk {
    pub name: String,
    pub text: String,
    /// The letters of the drawn icon and its ground.
    pub letters: &'static str,
    pub ground: Color,
    /// The player's own picture in the place of the letters.
    pub icon: Option<LocalPicture>,
    /// The cell of the spell that the perk augments, in the sheet of spell pictures.
    pub spell: Option<u8>,
    /// What the perk augments of that spell, over the corner of its picture.
    pub corner: Option<LocalPicture>,
}
impl Perk {
    /// The hover text: the name over what the perk does.
    pub fn hint(&self) -> String {
        if self.name == self.text {
            self.text.clone()
        } else {
            format!("{}\n{}", self.name, self.text)
        }
    }
}

const RED: Color = Color::srgb_u8(110, 42, 38);
const GOLD: Color = Color::srgb_u8(112, 84, 30);
const GREEN: Color = Color::srgb_u8(42, 88, 44);
const BLUE: Color = Color::srgb_u8(38, 62, 110);
const PURPLE: Color = Color::srgb_u8(84, 44, 104);
const GREY: Color = Color::srgb_u8(70, 70, 70);

/// The fields of a description, by their names.
pub struct Fields<'a>(pub Vec<(&'a str, &'a str)>);
impl<'a> Fields<'a> {
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.0
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
    }
    fn number(&self, key: &str) -> Option<f64> {
        let value = self.get(key)?;
        match value.split_once('/') {
            Some((over, under)) => {
                let (over, under) = (over.parse::<f64>().ok()?, under.parse::<f64>().ok()?);
                (under != 0.).then(|| over / under)
            }
            None => value.parse().ok(),
        }
    }
    /// The value with its sign.
    fn flat(&self) -> Option<String> {
        self.number("value").map(|value| signed(trimmed(value)))
    }
    fn percent(&self) -> Option<String> {
        self.number("value")
            .map(|value| format!("{}%", signed(trimmed(value * 100.))))
    }
}
/// At most two decimals.
fn trimmed(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
fn signed(value: String) -> String {
    if value.starts_with('-') {
        value
    } else {
        format!("+{value}")
    }
}
fn titled(value: &str) -> String {
    let mut letters = value.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
fn skill(name: &str) -> String {
    match name {
        "magic" | "magic level" => tr!("Magic Level").into(),
        "shield" | "shielding" => tr!("Shielding").into(),
        "distance" => tr!("Distance Fighting").into(),
        "sword" => tr!("Sword Fighting").into(),
        "club" => tr!("Club Fighting").into(),
        "axe" => tr!("Axe Fighting").into(),
        "fist" => tr!("Fist Fighting").into(),
        other => titled(other),
    }
}

fn element_name(name: &str) -> String {
    match name {
        "physical" => tr!("Physical").into(),
        "fire" => tr!("Fire").into(),
        "energy" => tr!("Energy").into(),
        "earth" => tr!("Earth").into(),
        "ice" => tr!("Ice").into(),
        "holy" => tr!("Holy").into(),
        "death" => tr!("Death").into(),
        other => titled(other),
    }
}

pub fn perk(description: &str) -> Perk {
    known(description).unwrap_or_else(|| Perk {
        name: description.into(),
        text: description.into(),
        letters: "*",
        ground: GREY,
        icon: None,
        spell: None,
        corner: None,
    })
}

fn known(description: &str) -> Option<Perk> {
    let (kind, rest) = description.split_once(" (")?;
    let fields = Fields(
        rest.strip_suffix(')')?
            .split(", ")
            .filter_map(|field| field.split_once(": "))
            .collect(),
    );
    let element = || fields.get("element").map(element_name);
    let skilled = || fields.get("skill").map(skill);
    let of_skill = |end: &str| {
        Some(lfmt!(
            "{} of your {} {end}",
            fields.percent()?,
            skilled()?,
            end = end
        ))
    };
    let share = |end: &str| Some(format!("{} {end}", fields.percent()?));
    let plain = |end: &str| Some(format!("{} {end}", fields.flat()?));
    let (name, text, letters, ground) = match kind {
        "attack damage" => (tr!("Attack Damage"), plain(tr!("attack"))?, "ATK", RED),
        "defence" => (tr!("Defence"), plain(tr!("defence"))?, "DEF", BLUE),
        "weapon shield defence" => (
            tr!("Weapon Shield Mod"),
            plain(tr!("defence modifier"))?,
            "MOD",
            BLUE,
        ),
        "skill bonus" => (tr!("Skill Bonus"), plain(&skilled()?)?, "SKL", GREEN),
        "specialized magic level" => (
            tr!("Special Magic Boost"),
            plain(&lfmt!("{} Magic Level", element()?))?,
            "ML",
            PURPLE,
        ),
        "spell augment" => (tr!("Spell Augment"), augment(&fields)?, "SPL", PURPLE),
        "bestiary class damage" => (
            tr!("Bestiary Damage"),
            share(&lfmt!(
                "damage against {}",
                fields.get("bestiary class name")?
            ))?,
            "BST",
            GREEN,
        ),
        "boss damage" => (
            tr!("Powerful Foe Bonus"),
            share(tr!("damage against bosses and Sinister Embraced"))?,
            "BOS",
            RED,
        ),
        "critical hit chance" => (
            tr!("Critical Hit Chance"),
            share(tr!("critical hit chance"))?,
            "CRT",
            GOLD,
        ),
        "elemental critical hit chance" => (
            tr!("Element Critical Hit Chance"),
            share(&lfmt!(
                "critical hit chance for {} spells and runes",
                element()?
            ))?,
            "CRT",
            PURPLE,
        ),
        "rune critical hit chance" => (
            tr!("Rune Critical Hit Chance"),
            share(tr!("critical hit chance for offensive runes"))?,
            "CRT",
            BLUE,
        ),
        "auto attack critical hit chance" => (
            tr!("Auto-Attack Critical Hit Chance"),
            share(tr!("critical hit chance for auto-attacks"))?,
            "CRT",
            RED,
        ),
        "critical extra damage" => (
            tr!("Critical Extra Damage"),
            share(tr!("critical extra damage"))?,
            "CXD",
            GOLD,
        ),
        "elemental critical extra damage" => (
            tr!("Element Critical Extra Damage"),
            share(&lfmt!(
                "critical extra damage for {} spells and runes",
                element()?
            ))?,
            "CXD",
            PURPLE,
        ),
        "rune critical extra damage" => (
            tr!("Rune Critical Extra Damage"),
            share(tr!("critical extra damage for offensive runes"))?,
            "CXD",
            BLUE,
        ),
        "auto attack critical extra damage" => (
            tr!("Auto-Attack Critical Extra Damage"),
            share(tr!("critical extra damage for auto-attacks"))?,
            "CXD",
            RED,
        ),
        "life leech" => (tr!("Life Leech"), share(tr!("life leech"))?, "HP", RED),
        "mana leech" => (tr!("Mana Leech"), share(tr!("mana leech"))?, "MP", BLUE),
        "life on hit" => (
            tr!("Life Gain on Hit"),
            plain(tr!("hit points on hit"))?,
            "HP",
            RED,
        ),
        "mana on hit" => (
            tr!("Mana Gain on Hit"),
            plain(tr!("mana on hit"))?,
            "MP",
            BLUE,
        ),
        "life on kill" => (
            tr!("Life Gain on Kill"),
            plain(tr!("hit points on kill"))?,
            "HP",
            RED,
        ),
        "mana on kill" => (
            tr!("Mana Gain on Kill"),
            plain(tr!("mana on kill"))?,
            "MP",
            BLUE,
        ),
        "damage at range" => (
            tr!("Perfect Shot Damage"),
            plain(&lfmt!("damage at range {}", fields.get("range")?))?,
            "PSD",
            GREEN,
        ),
        "ranged hit chance" => (
            tr!("Ranged Hit Chance"),
            share(tr!("hit chance"))?,
            "HIT",
            GREEN,
        ),
        "attack range" => (tr!("Attack Range"), plain(tr!("range"))?, "RNG", GREEN),
        "skill scaled auto attack damage" => (
            tr!("Skill Percentage Auto-Attack Damage"),
            of_skill(tr!("as extra damage for auto-attacks"))?,
            "S%",
            RED,
        ),
        "skill scaled spell damage" => (
            tr!("Skill Percentage Spell Damage"),
            of_skill(tr!("as extra damage for your spells"))?,
            "S%",
            PURPLE,
        ),
        "skill scaled healing" => (
            tr!("Skill Percentage Spell Healing"),
            of_skill(tr!("as extra healing for your spells"))?,
            "S%",
            GREEN,
        ),
        "armor penetration" => (
            tr!("Armor Penetration"),
            share(tr!("armor penetration"))?,
            "PEN",
            GOLD,
        ),
        "elemental pierce" => (
            tr!("Elemental Pierce"),
            share(&lfmt!("{} pierce", element()?))?,
            "PRC",
            PURPLE,
        ),
        "alpha strike damage" => (
            tr!("Damage vs Full HP"),
            share(tr!("damage against targets above 95% hit points"))?,
            "MAX",
            RED,
        ),
        "omega strike damage" => (
            tr!("Damage vs Low HP"),
            share(tr!("damage against targets below 30% hit points"))?,
            "LOW",
            RED,
        ),
        _ => return None,
    };
    Some(Perk {
        name: name.into(),
        text,
        letters,
        ground,
        icon: art::perk(kind, &fields),
        spell: spell(&fields).and_then(|(_, _, cell)| *cell),
        corner: fields.get("augment").and_then(art::augment),
    })
}

type Spell = (u32, &'static str, Option<u8>);
fn spell(fields: &Fields) -> Option<&'static Spell> {
    let id = fields.get("spell client id")?.parse::<u32>().ok()?;
    SPELLS.iter().find(|(known, ..)| *known == id)
}
fn augment(fields: &Fields) -> Option<String> {
    let spell = spell(fields).map_or(tr!("a spell"), |(_, name, _)| *name);
    let effect = match fields.get("augment")? {
        "cooldown" => {
            return Some(lfmt!(
                "{}s cooldown for {spell}",
                fields.flat()?,
                spell = spell
            ));
        }
        "healing" => tr!("healing"),
        "base damage" => tr!("base damage"),
        "life leech" => tr!("life leech"),
        "mana leech" => tr!("mana leech"),
        "critical extra damage" => tr!("critical extra damage"),
        "critical hit chance" => tr!("critical hit chance"),
        _ => return None,
    };
    Some(lfmt!(
        "{} {effect} for {spell}",
        fields.percent()?,
        effect = effect,
        spell = spell
    ))
}

/// The spells of the perks by their client ids (`SpellAugmentIcons` of `const.lua`) with their
/// cells in the sheet of spell pictures, which lacks three of them.
const SPELLS: [Spell; 65] = [
    (1, "Light Healing", Some(5)),
    (2, "Intense Healing", Some(6)),
    (13, "Energy Wave", Some(42)),
    (19, "Fire Wave", Some(43)),
    (22, "Energy Beam", Some(40)),
    (23, "Great Energy Beam", Some(41)),
    (24, "Hell's Core", Some(48)),
    (43, "Strong Ice Wave", Some(45)),
    (56, "Wrath of Nature", Some(47)),
    (57, "Strong Ethereal Spear", Some(58)),
    (59, "Front Sweep", Some(19)),
    (61, "Brutal Strike", Some(22)),
    (62, "Annihilation", Some(23)),
    (80, "Berserk", Some(20)),
    (84, "Heal Friend", Some(7)),
    (87, "Death Strike", Some(37)),
    (88, "Energy Strike", Some(28)),
    (89, "Flame Strike", Some(25)),
    (105, "Fierce Berserk", Some(21)),
    (106, "Groundshaker", Some(24)),
    (107, "Whirlwind Throw", Some(18)),
    (112, "Ice Strike", Some(31)),
    (113, "Terra Strike", Some(34)),
    (118, "Eternal Winter", Some(49)),
    (119, "Rage of the Skies", Some(51)),
    (120, "Terra Wave", Some(46)),
    (121, "Ice Wave", Some(44)),
    (122, "Divine Missile", Some(38)),
    (123, "Wound Cleansing", Some(2)),
    (124, "Divine Caldera", Some(39)),
    (125, "Divine Healing", Some(1)),
    (141, "Inflict Wound", Some(56)),
    (148, "Physical Strike", Some(16)),
    (150, "Strong Flame Strike", Some(26)),
    (153, "Strong Terra Strike", Some(35)),
    (154, "Ultimate Flame Strike", Some(27)),
    (155, "Ultimate Energy Strike", Some(30)),
    (156, "Ultimate Ice Strike", Some(33)),
    (157, "Ultimate Terra Strike", Some(36)),
    (158, "Intense Wound Cleansing", Some(3)),
    (169, "Apprentice's Strike", Some(126)),
    (173, "Chill Out", Some(135)),
    (177, "Buzz", Some(132)),
    (178, "Scorch", Some(131)),
    (238, "Divine Dazzle", Some(138)),
    (240, "Great Fire Wave", Some(102)),
    (258, "Divine Grenade", Some(155)),
    (260, "Great Death Beam", Some(157)),
    (261, "Executioner Throw", None),
    (263, "Ice Burst", Some(153)),
    (264, "Avatar of Steel", Some(148)),
    (265, "Avatar of Light", Some(150)),
    (266, "Avatar of Storm", Some(151)),
    (267, "Avatar of Nature", Some(149)),
    (268, "Divine Empowerment", Some(158)),
    (270, "Lesser Ethereal Spear", None),
    (271, "Lesser Front Sweep", None),
    (283, "Avatar of Balance", Some(171)),
    (287, "Flurry of Blows", Some(175)),
    (288, "Chained Penance", Some(176)),
    (289, "Greater Flurry of Blows", Some(177)),
    (290, "Mystic Repulse", Some(178)),
    (292, "Greater Tiger Clash", Some(180)),
    (293, "Devastating Knockout", Some(181)),
    (294, "Sweeping Takedown", Some(182)),
];

/// The word of the server on the last change. The panel holds the result's name between a
/// caption and the numbers of the slot.
pub fn outcome(result: &str) -> &str {
    let name = result
        .split_once(':')
        .and_then(|(_, rest)| rest.split(';').next())
        .map_or(result, str::trim);
    match name {
        "Accepted" => oteryn_client_ui::localization::tr(ACCEPTED),
        "Rejected" | "NotAdmitted" => tr!("The server does not offer this change for the weapon."),
        "UnknownTrack" => tr!("You have no proficiency with this weapon yet."),
        "NotUnlocked" => tr!("This level is not unlocked yet."),
        "InvalidPerk" => tr!("The weapon does not have this perk."),
        "NotInProtectionZone" => tr!("You can change perks only in a protection zone."),
        "ModifiedLevel" => tr!("Clear the slot that shapes this level first."),
        "Busy" => tr!("The server is busy. Try again."),
        "RateLimited" => tr!("You are changing perks too fast. Try again in a moment."),
        "Conflict" | "StaleRevision" | "RevisionChanged" | "ShapingOutdated" => {
            tr!("The weapon changed on the server. Try again.")
        }
        "NoSelection" => tr!("Choose a perk for this level first."),
        "SlotOccupied" => tr!("This slot already shapes a level."),
        "LevelTaken" => tr!("The other slot already shapes this level."),
        "NotModified" => tr!("This slot is empty."),
        "RankMax" => tr!("This slot has the highest rank."),
        "OfferPending" => tr!("Choose or decline the offered perks first."),
        "NoOffer" => tr!("The server has no offer for this slot."),
        "PoolTooSmall" => tr!("There are not enough perks to offer."),
        "InsufficientDust" => tr!("You do not have enough dust."),
        "NoOrb" => tr!("You do not have an orb."),
        _ if result.contains(';') => tr!("The server refused the change."),
        _ => result,
    }
}
pub const ACCEPTED: &str = "The server made the change.";

/// A number with a comma after every three digits, as `comma_value`.
pub(super) fn grouped(value: u32) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
#[test]
fn perks_read_as_in_otclient() {
    for (sent, name, text) in [
        (
            "skill bonus (skill: sword, value: 1)",
            "Skill Bonus",
            "+1 Sword Fighting",
        ),
        ("life leech (value: 1/100)", "Life Leech", "+1% life leech"),
        (
            "spell augment (augment: cooldown, spell client id: 80, value: -2)",
            "Spell Augment",
            "-2s cooldown for Berserk",
        ),
        (
            "spell augment (augment: base damage, spell client id: 9999, value: 3/200)",
            "Spell Augment",
            "+1.5% base damage for a spell",
        ),
        (
            "skill scaled spell damage (skill: magic level, value: 1/20)",
            "Skill Percentage Spell Damage",
            "+5% of your Magic Level as extra damage for your spells",
        ),
        (
            "elemental critical hit chance (element: fire, value: 1/50)",
            "Element Critical Hit Chance",
            "+2% critical hit chance for Fire spells and runes",
        ),
        ("Attack +1", "Attack +1", "Attack +1"),
        (
            "life leech (value: ?)",
            "life leech (value: ?)",
            "life leech (value: ?)",
        ),
    ] {
        let perk = perk(sent);
        assert_eq!((perk.name.as_str(), perk.text.as_str()), (name, text));
    }
    assert_eq!(grouped(1_234_567), "1,234,567");
    assert_eq!(grouped(100), "100");
    assert_eq!(
        outcome("Modification: NoOrb; slot: None"),
        "You do not have an orb."
    );
    assert_eq!(
        outcome("The shaping revision changed."),
        "The shaping revision changed."
    );
}
