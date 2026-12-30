//! The words, numbers and drawn gems the three tabs share.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

pub(super) const QUALITIES: [&str; 3] = ["Lesser", "Regular", "Greater"];
pub(super) const GRADES: [&str; 4] = ["I", "II", "III", "IV"];

pub(super) fn gem_name(quality: u8) -> String {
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
pub(super) fn grouped(value: u64) -> String {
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
pub(super) fn price(value: u64) -> String {
    if value >= 1000 && value.is_multiple_of(1000) {
        format!("{}k", grouped(value / 1000))
    } else {
        grouped(value)
    }
}

pub(super) fn gold(panel: &WheelPanel) -> Option<u64> {
    let owned = panel.confirmed_resources?;
    Some(owned.carried_gold.saturating_add(owned.bank_gold))
}
/// Lesser fragments pay for basic modifiers, greater ones for supreme modifiers.
pub(super) fn fragments(panel: &WheelPanel, kind: u8) -> Option<u64> {
    let owned = panel.confirmed_resources?;
    Some(if kind == 0 {
        owned.basic_fragments
    } else {
        owned.supreme_fragments
    })
}

/// The modifiers of a gem in their positions; the third is the supreme one.
pub(super) fn modifiers(gem: &model::atelier::GemView) -> Vec<Modifier> {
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
pub(super) fn effects(panel: &WheelPanel, (kind, id): Modifier, grade: u8) -> Vec<String> {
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
            let sign = if value < 0 { '-' } else { '+' };
            let mut number = format!("{sign}{}", value.unsigned_abs() / 1000);
            let rest = value.unsigned_abs() % 1000;
            if rest != 0 {
                number.push_str(format!(".{rest:03}").trim_end_matches('0'));
            }
            let unit = match effect.unit {
                0 => "%",
                1 => "",
                2 => " s",
                _ => tr!(" points"),
            };
            let name = if effect
                .name
                .replace('_', "")
                .eq_ignore_ascii_case("MasteryIncrease")
            {
                tr!("Revelation Mastery").to_owned()
            } else {
                effect.name.replace('_', " ")
            };
            let mut line = format!("{number}{unit} {name}");
            if !effect.target.is_empty() {
                line.push_str(&format!(" ({})", effect.target.replace('_', " ")));
            }
            Some(line)
        })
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

pub(super) fn gem(panel: &WheelPanel, id: Gem) -> Option<&model::atelier::GemView> {
    panel
        .confirmed_atelier
        .as_ref()?
        .gems
        .iter()
        .find(|gem| gem.id == id)
}

/// A vessel: the quality it takes, whether it is open and the gem it holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Vessel {
    /// `None` where any gem fits, in the four vessels of an older server.
    pub quality: Option<u8>,
    pub open: bool,
    pub gem: Option<Gem>,
}
pub(super) fn vessels(panel: &WheelPanel) -> Vec<Vessel> {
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
                let mut text = gem_name(gem.quality);
                for modifier in modifiers(gem) {
                    text.push('\n');
                    text.push_str(&modifier_name(panel, modifier));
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
