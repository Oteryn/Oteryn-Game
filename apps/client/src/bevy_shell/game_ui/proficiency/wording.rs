//! What the server's perk descriptions and results say, in the words of OTClient's
//! `game_proficiency`. The server sends `kind (field: value, ...)`; anything else is shown as is.
use bevy::prelude::Color;

/// A perk as the player reads it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Perk {
    pub name: String,
    pub text: String,
    /// The letters of the drawn icon and its ground.
    pub letters: &'static str,
    pub ground: Color,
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
struct Fields<'a>(Vec<(&'a str, &'a str)>);
impl<'a> Fields<'a> {
    fn get(&self, key: &str) -> Option<&'a str> {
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
        "magic" | "magic level" => "Magic Level".into(),
        "shield" | "shielding" => "Shielding".into(),
        "distance" => "Distance Fighting".into(),
        "sword" | "club" | "axe" | "fist" => format!("{} Fighting", titled(name)),
        other => titled(other),
    }
}

pub(super) fn perk(description: &str) -> Perk {
    known(description).unwrap_or_else(|| Perk {
        name: description.into(),
        text: description.into(),
        letters: "*",
        ground: GREY,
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
    let element = || fields.get("element").map(titled);
    let skilled = || fields.get("skill").map(skill);
    let of_skill = |end: &str| {
        Some(format!(
            "{} of your {} {end}",
            fields.percent()?,
            skilled()?
        ))
    };
    let share = |end: &str| Some(format!("{} {end}", fields.percent()?));
    let plain = |end: &str| Some(format!("{} {end}", fields.flat()?));
    let (name, text, letters, ground) = match kind {
        "attack damage" => ("Attack Damage", plain("attack")?, "ATK", RED),
        "defence" => ("Defence", plain("defence")?, "DEF", BLUE),
        "weapon shield defence" => ("Weapon Shield Mod", plain("defence modifier")?, "MOD", BLUE),
        "skill bonus" => ("Skill Bonus", plain(&skilled()?)?, "SKL", GREEN),
        "specialized magic level" => (
            "Special Magic Boost",
            plain(&format!("{} Magic Level", element()?))?,
            "ML",
            PURPLE,
        ),
        "spell augment" => ("Spell Augment", augment(&fields)?, "SPL", PURPLE),
        "bestiary class damage" => (
            "Bestiary Damage",
            share(&format!(
                "damage against {}",
                fields.get("bestiary class name")?
            ))?,
            "BST",
            GREEN,
        ),
        "boss damage" => (
            "Powerful Foe Bonus",
            share("damage against bosses and Sinister Embraced")?,
            "BOS",
            RED,
        ),
        "critical hit chance" => (
            "Critical Hit Chance",
            share("critical hit chance")?,
            "CRT",
            GOLD,
        ),
        "elemental critical hit chance" => (
            "Element Critical Hit Chance",
            share(&format!(
                "critical hit chance for {} spells and runes",
                element()?
            ))?,
            "CRT",
            PURPLE,
        ),
        "rune critical hit chance" => (
            "Rune Critical Hit Chance",
            share("critical hit chance for offensive runes")?,
            "CRT",
            BLUE,
        ),
        "auto attack critical hit chance" => (
            "Auto-Attack Critical Hit Chance",
            share("critical hit chance for auto-attacks")?,
            "CRT",
            RED,
        ),
        "critical extra damage" => (
            "Critical Extra Damage",
            share("critical extra damage")?,
            "CXD",
            GOLD,
        ),
        "elemental critical extra damage" => (
            "Element Critical Extra Damage",
            share(&format!(
                "critical extra damage for {} spells and runes",
                element()?
            ))?,
            "CXD",
            PURPLE,
        ),
        "rune critical extra damage" => (
            "Rune Critical Extra Damage",
            share("critical extra damage for offensive runes")?,
            "CXD",
            BLUE,
        ),
        "auto attack critical extra damage" => (
            "Auto-Attack Critical Extra Damage",
            share("critical extra damage for auto-attacks")?,
            "CXD",
            RED,
        ),
        "life leech" => ("Life Leech", share("life leech")?, "HP", RED),
        "mana leech" => ("Mana Leech", share("mana leech")?, "MP", BLUE),
        "life on hit" => ("Life Gain on Hit", plain("hit points on hit")?, "HP", RED),
        "mana on hit" => ("Mana Gain on Hit", plain("mana on hit")?, "MP", BLUE),
        "life on kill" => ("Life Gain on Kill", plain("hit points on kill")?, "HP", RED),
        "mana on kill" => ("Mana Gain on Kill", plain("mana on kill")?, "MP", BLUE),
        "damage at range" => (
            "Perfect Shot Damage",
            plain(&format!("damage at range {}", fields.get("range")?))?,
            "PSD",
            GREEN,
        ),
        "ranged hit chance" => ("Ranged Hit Chance", share("hit chance")?, "HIT", GREEN),
        "attack range" => ("Attack Range", plain("range")?, "RNG", GREEN),
        "skill scaled auto attack damage" => (
            "Skill Percentage Auto-Attack Damage",
            of_skill("as extra damage for auto-attacks")?,
            "S%",
            RED,
        ),
        "skill scaled spell damage" => (
            "Skill Percentage Spell Damage",
            of_skill("as extra damage for your spells")?,
            "S%",
            PURPLE,
        ),
        "skill scaled healing" => (
            "Skill Percentage Spell Healing",
            of_skill("as extra healing for your spells")?,
            "S%",
            GREEN,
        ),
        "armor penetration" => (
            "Armor Penetration",
            share("armor penetration")?,
            "PEN",
            GOLD,
        ),
        "elemental pierce" => (
            "Elemental Pierce",
            share(&format!("{} pierce", element()?))?,
            "PRC",
            PURPLE,
        ),
        "alpha strike damage" => (
            "Damage vs Full HP",
            share("damage against targets with full hit points")?,
            "MAX",
            RED,
        ),
        "omega strike damage" => (
            "Damage vs Low HP",
            share("damage against targets below 30% hit points")?,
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
    })
}

fn augment(fields: &Fields) -> Option<String> {
    let spell = fields
        .get("spell client id")
        .and_then(|id| id.parse::<u32>().ok())
        .and_then(|id| SPELLS.iter().find(|(known, _)| *known == id))
        .map_or("a spell", |(_, name)| *name);
    let effect = match fields.get("augment")? {
        "cooldown" => return Some(format!("{}s cooldown for {spell}", fields.flat()?)),
        "healing" => "healing",
        "base damage" => "base damage",
        "life leech" => "life leech",
        "mana leech" => "mana leech",
        "critical extra damage" => "critical extra damage",
        "critical hit chance" => "critical hit chance",
        _ => return None,
    };
    Some(format!("{} {effect} for {spell}", fields.percent()?))
}

/// The spells of the perks by their client ids (`SpellAugmentIcons` of `const.lua`).
const SPELLS: [(u32, &str); 65] = [
    (1, "Light Healing"),
    (2, "Intense Healing"),
    (13, "Energy Wave"),
    (19, "Fire Wave"),
    (22, "Energy Beam"),
    (23, "Great Energy Beam"),
    (24, "Hell's Core"),
    (43, "Strong Ice Wave"),
    (56, "Wrath of Nature"),
    (57, "Strong Ethereal Spear"),
    (59, "Front Sweep"),
    (61, "Brutal Strike"),
    (62, "Annihilation"),
    (80, "Berserk"),
    (84, "Heal Friend"),
    (87, "Death Strike"),
    (88, "Energy Strike"),
    (89, "Flame Strike"),
    (105, "Fierce Berserk"),
    (106, "Groundshaker"),
    (107, "Whirlwind Throw"),
    (112, "Ice Strike"),
    (113, "Terra Strike"),
    (118, "Eternal Winter"),
    (119, "Rage of the Skies"),
    (120, "Terra Wave"),
    (121, "Ice Wave"),
    (122, "Divine Missile"),
    (123, "Wound Cleansing"),
    (124, "Divine Caldera"),
    (125, "Divine Healing"),
    (141, "Inflict Wound"),
    (148, "Physical Strike"),
    (150, "Strong Flame Strike"),
    (153, "Strong Terra Strike"),
    (154, "Ultimate Flame Strike"),
    (155, "Ultimate Energy Strike"),
    (156, "Ultimate Ice Strike"),
    (157, "Ultimate Terra Strike"),
    (158, "Intense Wound Cleansing"),
    (169, "Apprentice's Strike"),
    (173, "Chill Out"),
    (177, "Buzz"),
    (178, "Scorch"),
    (238, "Divine Dazzle"),
    (240, "Great Fire Wave"),
    (258, "Divine Grenade"),
    (260, "Great Death Beam"),
    (261, "Executioner Throw"),
    (263, "Ice Burst"),
    (264, "Avatar of Steel"),
    (265, "Avatar of Light"),
    (266, "Avatar of Storm"),
    (267, "Avatar of Nature"),
    (268, "Divine Empowerment"),
    (270, "Lesser Ethereal Spear"),
    (271, "Lesser Front Sweep"),
    (283, "Avatar of Balance"),
    (287, "Flurry of Blows"),
    (288, "Chained Penance"),
    (289, "Greater Flurry of Blows"),
    (290, "Mystic Repulse"),
    (292, "Greater Tiger Clash"),
    (293, "Devastating Knockout"),
    (294, "Sweeping Takedown"),
];

/// The word of the server on the last change. The panel holds the result's name between a
/// caption and the numbers of the slot.
pub(super) fn outcome(result: &str) -> &str {
    let name = result
        .split_once(':')
        .and_then(|(_, rest)| rest.split(';').next())
        .map_or(result, str::trim);
    match name {
        "Accepted" => ACCEPTED,
        "Rejected" | "NotAdmitted" => "The server does not offer this change for the weapon.",
        "UnknownTrack" => "You have no proficiency with this weapon yet.",
        "NotUnlocked" => "This level is not unlocked yet.",
        "InvalidPerk" => "The weapon does not have this perk.",
        "NotInProtectionZone" => "You can change perks only in a protection zone.",
        "ModifiedLevel" => "Clear the slot that shapes this level first.",
        "Busy" => "The server is busy. Try again.",
        "RateLimited" => "You are changing perks too fast. Try again in a moment.",
        "Conflict" | "StaleRevision" | "RevisionChanged" | "ShapingOutdated" => {
            "The weapon changed on the server. Try again."
        }
        "NoSelection" => "Choose a perk for this level first.",
        "SlotOccupied" => "This slot already shapes a level.",
        "LevelTaken" => "The other slot already shapes this level.",
        "NotModified" => "This slot is empty.",
        "RankMax" => "This slot has the highest rank.",
        "OfferPending" => "Choose or decline the offered perks first.",
        "NoOffer" => "The server has no offer for this slot.",
        "PoolTooSmall" => "There are not enough perks to offer.",
        "InsufficientDust" => "You do not have enough dust.",
        "NoOrb" => "You do not have an orb.",
        _ if result.contains(';') => "The server refused the change.",
        _ => result,
    }
}
pub(super) const ACCEPTED: &str = "The server made the change.";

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
