//! The words, numbers and drawn gems the three tabs share.
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as words;
use bevy::{
    asset::RenderAssetUsages,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

pub(super) const QUALITIES: [&str; 3] = ["Lesser", "Regular", "Greater"];
pub(super) const GRADES: [&str; 4] = ["I", "II", "III", "IV"];

/// The names of the three gems and the item number of the lesser one.
type GemItems = ([&'static str; 3], u32);
static ITEMS: [(&str, GemItems); 5] = [
    (
        "knight",
        (
            [
                "Lesser Guardian Gem",
                "Guardian Gem",
                "Greater Guardian Gem",
            ],
            44602,
        ),
    ),
    (
        "paladin",
        (
            [
                "Lesser Marksman Gem",
                "Marksman Gem",
                "Greater Marksman Gem",
            ],
            44605,
        ),
    ),
    (
        "sorcerer",
        (["Lesser Sage Gem", "Sage Gem", "Greater Sage Gem"], 44608),
    ),
    (
        "druid",
        (
            ["Lesser Mystic Gem", "Mystic Gem", "Greater Mystic Gem"],
            44611,
        ),
    ),
    (
        "monk",
        (
            [
                "Lesser Spiritualist Gem",
                "Spiritualist Gem",
                "Greater Spiritualist Gem",
            ],
            49371,
        ),
    ),
];
/// The gems of the character's vocation, once the server told it.
fn items(panel: &WheelPanel) -> Option<&'static GemItems> {
    let vocation = gems::current(panel)?.vocation.to_ascii_lowercase();
    ITEMS
        .iter()
        .find(|(name, _)| vocation.contains(name))
        .map(|(_, gems)| gems)
}
/// The gem as the item in the backpack looks; the client's own drawing where it has no picture.
pub(super) fn gem_item(panel: &WheelPanel, quality: u8) -> Option<Picture> {
    let (_, first) = items(panel)?;
    let key = format!("oteryn:item.tibia.i{}", first + u32::from(quality.min(2)));
    Some(Picture::item_key(&key, 1)).filter(|picture| *picture != Picture::Unknown)
}

pub(super) fn gem_name(panel: &WheelPanel, quality: u8) -> String {
    let item = items(panel).and_then(|(names, _)| names.get(usize::from(quality)));
    if let Some(name) = item {
        return (*name).to_owned();
    }
    let quality = QUALITIES.get(usize::from(quality)).copied();
    lfmt!(
        "{} Gem",
        oteryn_client_ui::localization::tr(quality.unwrap_or("Unknown"))
    )
}

/// The gem as the client draws it: the quality changes its cut and colour.
pub(super) fn gem_image(quality: u8) -> Image {
    let side = u32::try_from(gems::atlas::SIZE).unwrap_or(64);
    Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        gems::atlas::glyph(quality, false, false),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// 12345678 as "12,345,678".
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
/// A price on a button's side: whole thousands as "125k".
pub fn price(value: u64) -> String {
    if value >= 1000 && value.is_multiple_of(1000) {
        format!("{}k", grouped(value / 1000))
    } else {
        grouped(value)
    }
}

pub fn gold(panel: &WheelPanel) -> Option<u64> {
    let owned = panel.confirmed_resources?;
    Some(owned.carried_gold.saturating_add(owned.bank_gold))
}
/// Lesser fragments pay for basic modifiers, greater ones for supreme modifiers.
pub fn fragments(panel: &WheelPanel, kind: u8) -> Option<u64> {
    let owned = panel.confirmed_resources?;
    Some(if kind == 0 {
        owned.basic_fragments
    } else {
        owned.supreme_fragments
    })
}

/// The modifiers of a gem in their positions; the third is the supreme one.
pub fn modifiers(gem: &model::atelier::GemView) -> Vec<Modifier> {
    gem.modifiers
        .iter()
        .enumerate()
        .map(|(index, id)| (u8::from(index == 2), *id))
        .collect()
}

pub(super) fn modifier_name(panel: &WheelPanel, (kind, id): Modifier) -> String {
    gems::current(panel)
        .and_then(|reply| {
            reply
                .modifiers
                .iter()
                .find(|modifier| modifier.kind == kind && modifier.id == id)
        })
        .map_or_else(
            || {
                let label = model::modifier_label(panel, kind, id);
                label.split(" · ").next().unwrap_or_default().to_owned()
            },
            |modifier| modifier.name.clone(),
        )
}

/// What a modifier gives at a grade, one line for each effect; empty until the server sent it.
pub fn effects(panel: &WheelPanel, (kind, id): Modifier, grade: u8) -> Vec<String> {
    let Some(modifier) = gems::current(panel).and_then(|reply| {
        reply
            .modifiers
            .iter()
            .find(|modifier| modifier.kind == kind && modifier.id == id)
    }) else {
        return Vec::new();
    };
    modifier
        .effects
        .iter()
        .filter_map(|effect| {
            let value = *effect.values.get(usize::from(grade))?;
            Some(effect_line(
                &effect.name,
                &effect.target,
                effect.unit,
                value,
            ))
        })
        .collect()
}

/// The name of a mod with its grade, and what it gives at that grade.
pub(super) fn told(panel: &WheelPanel, modifier: Modifier) -> String {
    let grade = active_grade(panel, modifier);
    let mut text = format!(
        "{} ({})",
        modifier_name(panel, modifier),
        GRADES[usize::from(grade)]
    );
    for line in effects(panel, modifier, grade) {
        text.push('\n');
        text.push_str(&line);
    }
    text
}

/// One effect of a mod, such as "+1.5% Fire Resistance".
fn effect_line(name: &str, target: &str, unit: u8, value: i64) -> String {
    let (name, lowers) = effect_name(name);
    // "-900 s Cooldown": the server sends by how much a cooldown gets shorter.
    let sign = if (value < 0) == lowers { '+' } else { '-' };
    let mut number = format!("{sign}{}", value.unsigned_abs() / 1000);
    let rest = value.unsigned_abs() % 1000;
    if rest != 0 {
        number.push_str(format!(".{rest:03}").trim_end_matches('0'));
    }
    let unit = match unit {
        0 => "%",
        1 => "",
        2 => " s",
        _ => tr!(" points"),
    };
    let mut line = format!("{number}{unit} {name}");
    if !target.is_empty() {
        line.push_str(&format!(" ({})", target.replace('_', " ")));
    }
    line
}
/// The words for an effect, and whether its value is taken away.
fn effect_name(name: &str) -> (String, bool) {
    let key = name.replace('_', " ").to_ascii_lowercase();
    let known = match key.as_str() {
        "mastery increase" | "masteryincrease" | "revelation mastery points" => {
            tr!("Revelation Mastery")
        }
        "life leech" => tr!("Life Leech"),
        "mana leech" => tr!("Mana Leech"),
        "critical extra damage" => tr!("Critical Extra Damage"),
        "dodge" => tr!("Dodge"),
        "momentum chance" => words("Momentum", "Rozpęd"),
        "base damage bonus" => words("Base Damage", "Obrażenia bazowe"),
        "base healing bonus" => words("Base Healing", "Leczenie bazowe"),
        "cooldown reduction" => return (tr!("Cooldown").to_owned(), true),
        _ => return (name.replace('_', " "), false),
    };
    (known.to_owned(), false)
}

/// What the mods of all gems in open vessels give together, one line for each kind of effect.
pub fn gem_totals(panel: &WheelPanel) -> Vec<String> {
    let Some(reply) = gems::current(panel) else {
        return Vec::new();
    };
    let mut sums: Vec<(&str, &str, u8, i64)> = Vec::new();
    let held = vessels(panel)
        .into_iter()
        .filter(|vessel| vessel.open)
        .filter_map(|vessel| gem(panel, vessel.gem?))
        .flat_map(modifiers);
    for (kind, id) in held {
        let grade = usize::from(active_grade(panel, (kind, id)));
        let found = reply
            .modifiers
            .iter()
            .find(|modifier| modifier.kind == kind && modifier.id == id);
        for effect in found.into_iter().flat_map(|modifier| &modifier.effects) {
            let value = effect.values.get(grade).copied().unwrap_or_default();
            if value == 0 {
                continue;
            }
            let (name, target) = (effect.name.as_str(), effect.target.as_str());
            match sums
                .iter_mut()
                .find(|sum| (sum.0, sum.1, sum.2) == (name, target, effect.unit))
            {
                Some(sum) => sum.3 = sum.3.saturating_add(value),
                None => sums.push((name, target, effect.unit, value)),
            }
        }
    }
    sums.into_iter()
        .map(|(name, target, unit, value)| effect_line(name, target, unit, value))
        .collect()
}

/// The grade that counts now. Grades of an earlier catalogue count as Grade I.
pub(super) fn active_grade(panel: &WheelPanel, (kind, id): Modifier) -> u8 {
    if gems::current(panel).is_none_or(|reply| reply.grades_current) {
        panel.grade(kind, id).min(3)
    } else {
        0
    }
}

pub fn gem(panel: &WheelPanel, id: Gem) -> Option<&model::atelier::GemView> {
    panel
        .confirmed_atelier
        .as_ref()?
        .gems
        .iter()
        .find(|gem| gem.id == id)
}

/// A vessel: the quality it takes, whether it is open and the gem it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Vessel {
    /// `None` where any gem fits, in the four vessels of an older server.
    pub quality: Option<u8>,
    pub open: bool,
    pub gem: Option<Gem>,
}
pub fn vessels(panel: &WheelPanel) -> Vec<Vessel> {
    match panel.vessel_board.as_ref().filter(|_| panel.atelier_v2) {
        Some(board) => board
            .slots
            .iter()
            .map(|slot| Vessel {
                quality: Some(slot.quality),
                open: slot.open,
                gem: slot.gem,
            })
            .collect(),
        None if panel.atelier_v2 => Vec::new(),
        None => panel
            .vessels
            .iter()
            .map(|gem| Vessel {
                quality: None,
                open: true,
                gem: *gem,
            })
            .collect(),
    }
}
impl Vessel {
    pub fn takes(&self, quality: u8) -> bool {
        self.open && self.quality.is_none_or(|wanted| wanted == quality)
    }
    pub fn hint(&self, panel: &WheelPanel) -> String {
        let quality = self
            .quality
            .and_then(|quality| QUALITIES.get(usize::from(quality)));
        let name = quality.map_or(tr!("Vessel").to_owned(), |quality| {
            lfmt!(
                "Vessel for a {} Gem",
                oteryn_client_ui::localization::tr(quality).to_lowercase()
            )
        });
        match self.gem.and_then(|id| gem(panel, id)) {
            _ if !self.open => {
                lfmt!(
                    "{name}\nLocked. Fill a slice with the conviction perk Gem Vessel.",
                    name = name
                )
            }
            None => lfmt!("{name}\nEmpty", name = name),
            Some(gem) => {
                let mut text = gem_name(panel, gem.quality);
                for modifier in modifiers(gem) {
                    text.push('\n');
                    text.push_str(&told(panel, modifier));
                }
                text
            }
        }
    }
}

/// The cost and the consequence of a reshape, before the server rolls the new modifier.
pub(super) fn reshape_question(panel: &WheelPanel) -> String {
    let position = panel
        .selected_gem()
        .and_then(|gem| model::reshape_position(panel, gem));
    let Some((position, modifier)) = position.zip(panel.modifier) else {
        return tr!("Do you want to reshape this mod?").into();
    };
    let (gold, count, kind) = model::reshape_cost(position);
    lfmt!(
        "Do you want to reshape the mod '{}' for {} gold and {count} {kind} {}?",
        modifier_name(panel, modifier),
        grouped(gold),
        if count == 1 {
            tr!("fragment")
        } else {
            tr!("fragments")
        },
        count = count,
        kind = kind
    )
}
