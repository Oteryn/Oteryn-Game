//! Which of the player's own pictures stands for a perk, a star, a lock or a price. A perk whose
//! picture is not certain has none and keeps its letters.
use super::{parts::LocalPicture, wording::Fields};
use crate::bevy_shell::local_art::Art;

/// The perks that need no further field, a cell each.
pub const PERKS: Art = Art::new("images/proficiency/icons-weaponmastery.png", 704, 32);
/// A perk of an element, a skill or a class of creatures has a strip of its own.
pub const ELEMENT_CHANCE: Art = Art::new(
    "images/proficiency/icons-weaponmastery-criticalHitChanceElement.png",
    224,
    32,
);
const ELEMENT_DAMAGE: Art = Art::new(
    "images/proficiency/icons-weaponmastery-criticalExtraDamageElement.png",
    224,
    32,
);
const PIERCE: Art = Art::new(
    "images/proficiency/icons-weaponmastery-elementalPiercing.png",
    224,
    32,
);
const MAGIC: Art = Art::new(
    "images/proficiency/icon-weaponsmastery-specializedMagicLevel.png",
    224,
    32,
);
const SKILL: Art = Art::new(
    "images/proficiency/icons-weaponmastery-offensiveBonusSkill.png",
    256,
    32,
);
const SKILL_ATTACK: Art = Art::new(
    "images/proficiency/icons-weaponmastery-gainExtraDamageAutoAttack.png",
    288,
    32,
);
const SKILL_SPELL: Art = Art::new(
    "images/proficiency/icons-weaponmastery-gainExtraDamageSpells.png",
    288,
    32,
);
const SKILL_HEALING: Art = Art::new(
    "images/proficiency/icons-weaponmastery-gainExtraHealingSpells.png",
    288,
    32,
);
/// The file's name is spelled like this.
const BESTIARY: Art = Art::new(
    "images/proficiency/icons-weaponmastery-damagaAgainstBestiary.png",
    672,
    32,
);

const ELEMENTS: [&str; 7] = [
    "physical", "fire", "energy", "earth", "ice", "death", "holy",
];
const MAGICS: [&str; 7] = ["fire", "ice", "earth", "energy", "death", "holy", "healing"];
const SKILLS: [&str; 8] = [
    "sword", "axe", "club", "fist", "magic", "shield", "distance", "fishing",
];
const CLASSES: [&str; 21] = [
    "amphibic",
    "aquatic",
    "bird",
    "construct",
    "demon",
    "dragon",
    "elemental",
    "fey",
    "giant",
    "human",
    "humanoid",
    "lycanthrope",
    "magical",
    "mammal",
    "plant",
    "reptile",
    "slime",
    "undead",
    "vermin",
    "extra dimensional",
    "inkborn",
];

/// The edge of the picked perk and of the others.
pub const EDGES: [LocalPicture; 2] = [
    LocalPicture::whole(
        "images/proficiency/border-weaponmasterytreeicons-inactive.png",
        38,
        38,
    ),
    LocalPicture::whole(
        "images/proficiency/border-weaponmasterytreeicons-active.png",
        38,
        38,
    ),
];
pub const LOCK: LocalPicture = LocalPicture::whole("images/icon-lock-grey.png", 9, 14);
pub(super) const DUST: LocalPicture = LocalPicture::whole("images/icon-currency-dust.png", 9, 6);
pub(super) const ORB: LocalPicture =
    LocalPicture::whole("images/icon_lunar_ascension_orb_currency.png", 12, 11);
const COOLDOWN: LocalPicture = LocalPicture::whole("images/icon-cooldown-running.png", 10, 15);
/// Behind the rank of a perk that a slot shapes.
pub const RANK: LocalPicture =
    LocalPicture::whole("images/proficiency/backdrop_manipulation_rank.png", 16, 16);
/// The bar of a level and the one of the way to mastery.
pub(super) const LEVEL_BAR: Art = Art::new("images/progressbar-teal-18px.png", 1, 18);
pub(super) const MASTERY_BAR: Art = Art::new("images/progressbar-lightgreen-12px.png", 1, 12);
/// Dark, silver and gold.
pub const STARS: [LocalPicture; 3] = [
    LocalPicture::whole("images/icon-star-dark.png", 9, 10),
    LocalPicture::whole("images/icon-star-silver.png", 9, 10),
    LocalPicture::whole("images/icon-star-active.png", 9, 10),
];
/// The silver and the gold star of the grid of weapons.
pub const TINY_STARS: [LocalPicture; 2] = [
    LocalPicture::whole("images/proficiency/icon-star-tiny-silver.png", 5, 5),
    LocalPicture::whole("images/proficiency/icon-star-tiny-gold.png", 5, 5),
];

/// The banner behind the weapon; it grows with the level.
pub fn banner(level: usize) -> LocalPicture {
    plate(match level {
        0 => "images/proficiency/icon-masterylevel-0.png",
        1 => "images/proficiency/icon-masterylevel-1.png",
        2 => "images/proficiency/icon-masterylevel-2.png",
        3 => "images/proficiency/icon-masterylevel-3.png",
        4 => "images/proficiency/icon-masterylevel-4.png",
        5 => "images/proficiency/icon-masterylevel-5.png",
        6 => "images/proficiency/icon-masterylevel-6.png",
        _ => "images/proficiency/icon-masterylevel-7.png",
    })
}
/// The stars on the banner; level 0 has none.
pub(super) fn banner_stars(level: usize, mastered: bool) -> Option<LocalPicture> {
    Some(plate(match (level, mastered) {
        (0, _) => return None,
        (1, false) => "images/proficiency/icon-masterylevel-1-silver.png",
        (1, true) => "images/proficiency/icon-masterylevel-1-gold.png",
        (2, false) => "images/proficiency/icon-masterylevel-2-silver.png",
        (2, true) => "images/proficiency/icon-masterylevel-2-gold.png",
        (3, false) => "images/proficiency/icon-masterylevel-3-silver.png",
        (3, true) => "images/proficiency/icon-masterylevel-3-gold.png",
        (4, false) => "images/proficiency/icon-masterylevel-4-silver.png",
        (4, true) => "images/proficiency/icon-masterylevel-4-gold.png",
        (5, false) => "images/proficiency/icon-masterylevel-5-silver.png",
        (5, true) => "images/proficiency/icon-masterylevel-5-gold.png",
        (6, false) => "images/proficiency/icon-masterylevel-6-silver.png",
        (6, true) => "images/proficiency/icon-masterylevel-6-gold.png",
        (_, false) => "images/proficiency/icon-masterylevel-7-silver.png",
        (_, true) => "images/proficiency/icon-masterylevel-7-gold.png",
    }))
}
const fn plate(file: &'static str) -> LocalPicture {
    LocalPicture::whole(file, 190, 84)
}

/// The small picture of what a perk augments of a spell.
pub fn augment(kind: &str) -> Option<LocalPicture> {
    let (strip, index) = match kind {
        "cooldown" => return Some(COOLDOWN),
        "base damage" => (PERKS, 0),
        "healing" => (MAGIC, 6),
        "life leech" => (PERKS, 10),
        "mana leech" => (PERKS, 11),
        "critical extra damage" => (PERKS, 7),
        "critical hit chance" => (PERKS, 4),
        _ => return None,
    };
    Some(LocalPicture {
        art: strip,
        cell: Some([index * 32, 0, 32, 32]),
    })
}

/// The cell of a perk the server calls `kind`.
pub fn perk(kind: &str, fields: &Fields) -> Option<LocalPicture> {
    let of = |field: &str, names: &[&str]| {
        let value = fields.get(field)?.to_lowercase();
        // The server writes some skills in two ways.
        let value = match value.as_str() {
            "magic level" => "magic",
            "shielding" => "shield",
            other => other,
        };
        names.iter().position(|name| *name == value)
    };
    let (strip, index) = match kind {
        "elemental critical hit chance" => (ELEMENT_CHANCE, of("element", &ELEMENTS)?),
        "elemental critical extra damage" => (ELEMENT_DAMAGE, of("element", &ELEMENTS)?),
        "elemental pierce" => (PIERCE, of("element", &ELEMENTS)?),
        "specialized magic level" => (MAGIC, of("element", &MAGICS)?),
        "skill bonus" => (SKILL, of("skill", &SKILLS)?),
        "skill scaled auto attack damage" => (SKILL_ATTACK, of("skill", &SKILLS)?),
        "skill scaled spell damage" => (SKILL_SPELL, of("skill", &SKILLS)?),
        "skill scaled healing" => (SKILL_HEALING, of("skill", &SKILLS)?),
        "bestiary class damage" => (BESTIARY, of("bestiary class name", &CLASSES)?),
        // An augmented spell has no cell here but the picture of the spell.
        _ => (
            PERKS,
            match kind {
                "attack damage" => 0,
                "defence" => 1,
                "weapon shield defence" => 2,
                "boss damage" => 3,
                "critical hit chance" => 4,
                "rune critical hit chance" => 5,
                "auto attack critical hit chance" => 6,
                "critical extra damage" => 7,
                "rune critical extra damage" => 8,
                "auto attack critical extra damage" => 9,
                "life leech" => 10,
                "mana leech" => 11,
                "life on hit" => 12,
                "mana on hit" => 13,
                "life on kill" => 14,
                "mana on kill" => 15,
                "damage at range" => 16,
                "ranged hit chance" => 17,
                "attack range" => 18,
                "alpha strike damage" => 19,
                "omega strike damage" => 20,
                "armor penetration" => 21,
                _ => return None,
            },
        ),
    };
    let left = u32::try_from(index).ok()? * 32;
    Some(LocalPicture {
        art: strip,
        cell: Some([left, 0, 32, 32]),
    })
}
