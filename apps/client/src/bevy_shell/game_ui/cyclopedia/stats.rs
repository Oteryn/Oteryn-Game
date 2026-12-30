//! The character stats page and what the client knows about its own character.
use super::{
    Control, CyclopediaCharacterPanel, Kind,
    draw::{Draw, grey, value_ink},
    rows,
    widgets::{Scene, localized, sized_button},
};
use crate::{
    bevy_shell::game_ui::{art::skill_icon, cyclopedia_frame::comma, parts::Picture},
    play::PlayLink,
};
use bevy::prelude::*;
use oteryn_client_runtime::skill_display::SkillDisplay;
use oteryn_client_ui::cyclopedia_character as model;

/// The most minutes of stamina and of offline training.
const STAMINA: u64 = 2520;
const TRAINING: u64 = 720;

/// Facts for the header, the bars and the equipment. They are read when the page is drawn.
pub(super) struct Facts {
    pub name: String,
    pub level: Option<u32>,
    vocation: Option<u8>,
    look: Option<u32>,
    skills: Option<SkillDisplay>,
    /// The values of the Skills window: XP rate, boost, hit points, mana, soul, capacity,
    /// speed, food and stamina.
    values: [Option<i64>; 9],
    /// The worn items by their slot number; the backpack has none.
    pub worn: Vec<(Option<u8>, Picture)>,
}
impl Facts {
    pub fn read(link: &PlayLink, panel: &CyclopediaCharacterPanel) -> Self {
        let general = panel.general;
        if panel.target.is_some() {
            return Self {
                name: (panel.profile.as_ref())
                    .map(|profile| profile.name.clone())
                    .unwrap_or_default(),
                level: general.map(|stats| stats.level),
                vocation: panel.vocation_id,
                look: None,
                skills: None,
                values: [None; 9],
                worn: Vec::new(),
            };
        }
        let skills = link.skill_progress_panel().complete;
        let appearance = link.appearance_panel();
        let look = appearance
            .confirmed
            .as_ref()
            .zip(appearance.catalogue.as_ref())
            .and_then(|(worn, catalogue)| {
                let outfit = &worn.selection.outfit_key;
                catalogue.outfits.iter().find(|row| row.key == *outfit)
            })
            .map(|outfit| outfit.look_type);
        let mut worn = Vec::new();
        if let Some(inventory) = link.inventory_panel().inventory {
            let picture = |appearance: u16, count: u32| {
                if appearance == 0 {
                    Picture::Unknown
                } else {
                    Picture::Item { appearance, count }
                }
            };
            if let Some(backpack) = &inventory.main_backpack {
                worn.push((None, picture(backpack.appearance_id, backpack.count.get())));
            }
            for row in &inventory.equipment {
                let picture = picture(row.item.appearance_id, row.item.count.get());
                worn.push((Some(row.slot as u8), picture));
            }
        }
        Self {
            name: link.party_panel().own_character_name,
            level: skills
                .as_ref()
                .map(|skills| skills.level)
                .or(general.map(|stats| stats.level)),
            vocation: panel.vocation_id.or(link.own_hud_vocation().0),
            look,
            values: link.skill_resource_values(),
            skills,
            worn,
        }
    }
    pub fn outfit(&self) -> Picture {
        self.look
            .map_or(Picture::Art("cyclo-character", ""), Picture::Look)
    }
    pub fn vocation_title(&self) -> &'static str {
        self.vocation
            .and_then(oteryn_client_ui::cyclopedia_character_vocation::vocation_title)
            .map_or("", rows::vocation)
    }
}

fn stamina_ink(minutes: u64) -> Color {
    match minutes {
        2401.. => Color::srgb_u8(68, 173, 37),
        841..=2400 => Color::srgb_u8(137, 240, 19),
        _ => Color::srgb_u8(192, 0, 0),
    }
}

fn signed(value: i64) -> String {
    let digits = comma(value.unsigned_abs());
    if value < 0 {
        format!("-{digits}")
    } else {
        digits
    }
}

/// Lines of 13 px stand 20 px apart.
const LINE_GAP: f32 = 7.;

/// The bar 2 px under the line above it.
fn gauge(draw: &mut Draw, column: Entity, part: (u64, u64), color: Color) {
    let bar = draw.bar(column, part, color);
    draw.commands
        .entity(bar)
        .entry::<Node>()
        .and_modify(|mut node| node.margin.top = px(2. - LINE_GAP));
}

fn half(draw: &mut Draw, columns: Entity) -> Entity {
    let column = draw.column(columns, Val::Auto);
    draw.commands
        .entity(column)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_grow = 1.;
            node.flex_basis = px(0.);
            node.min_width = px(0.);
            node.row_gap = px(LINE_GAP);
        });
    column
}

/// `StatsPanel` and `SkillsPanel`: the character at the left, the skills at the right.
/// Returns whether the server answered.
pub(super) fn general(
    draw: &mut Draw,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) -> bool {
    let cards = model::overview_cards(panel);
    let Some(stats) = panel.general.filter(|_| !cards.is_empty()) else {
        return false;
    };
    let facts = scene.facts;
    let columns = draw.node(
        parent,
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            column_gap: px(4.),
            ..default()
        },
    );
    let left = half(draw, columns);
    crate::bevy_shell::game_ui::parts::mark(
        draw.commands,
        columns,
        Node {
            width: px(1.),
            ..default()
        },
        grey(20),
    );
    let right = half(draw, columns);
    let title = draw.text(right, localized("Skills", "Umiejętności"), grey(247));
    draw.commands
        .entity(title)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::Center);
    for (index, card) in cards.into_iter().enumerate() {
        let (label, value) = rows::card(card);
        match index {
            0 => {
                draw.pair(left, label, value, value_ink());
                if let Some(skills) = &facts.skills {
                    let part = (u64::from(skills.level_percent), 10_000);
                    gauge(draw, left, part, Color::srgb_u8(192, 0, 0));
                }
            }
            1 => {
                let value = value.parse().map_or(value, comma);
                draw.pair(left, label, value, value_ink());
                experience(draw, left, control, panel, facts);
            }
            // Hit points and mana as they are now stand in for the saved ones.
            3 | 4 if facts.values[index - 1].is_some() => {
                let label = if index == 3 {
                    localized("Hit Points", "Punkty życia")
                } else {
                    localized("Mana", "Mana")
                };
                let value = facts.values[index - 1].map(signed).unwrap_or_default();
                draw.pair(left, label, value, value_ink());
                if index == 4 {
                    resources(draw, left, facts);
                }
            }
            2 | 5..=11 => {
                let family = if index == 2 { 0 } else { index - 4 };
                skill(draw, right, scene, family, (label, value));
            }
            12 => {
                let minutes = facts.values[8]
                    .and_then(|minutes| u64::try_from(minutes).ok())
                    .unwrap_or(u64::from(stats.stamina_minutes));
                let value = format!("{}:{:02}", minutes / 60, minutes % 60);
                draw.pair(left, label, value, value_ink());
                gauge(
                    draw,
                    left,
                    (minutes.min(STAMINA), STAMINA),
                    stamina_ink(minutes),
                );
            }
            13 => {
                draw.pair(left, label, value, value_ink());
                let minutes = u64::from(stats.offline_training_minutes).min(TRAINING);
                gauge(draw, left, (minutes, TRAINING), Color::srgb_u8(192, 0, 0));
            }
            _ => {
                draw.pair(left, label, value, value_ink());
            }
        }
    }
    sized_button(
        draw.commands,
        draw.skins,
        left,
        Control {
            kind: Kind::Wheel,
            ..control
        },
        localized("Wheel of Destiny", "Koło Przeznaczenia"),
        !panel.selected,
        140.,
    );
    true
}

fn experience(
    draw: &mut Draw,
    left: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    facts: &Facts,
) {
    if let Some(rate) = facts.values[0] {
        draw.pair(
            left,
            localized("XP Gain Rate", "Przyrost PD"),
            format!("{}%", signed(rate / 100)),
            Color::srgb_u8(68, 173, 37),
        );
    }
    sized_button(
        draw.commands,
        draw.skins,
        left,
        Control {
            kind: Kind::XpBoost,
            ..control
        },
        localized("XP boost shop", "Sklep z premiami PD"),
        !panel.selected,
        140.,
    );
}

fn resources(draw: &mut Draw, left: Entity, facts: &Facts) {
    for (index, label) in [
        (4, localized("Soul Points", "Punkty duszy")),
        (5, localized("Capacity", "Udźwig")),
        (7, localized("Food", "Jedzenie")),
    ] {
        let Some(value) = facts.values[index] else {
            continue;
        };
        let value = if index == 7 {
            if value < 0 {
                localized("Unlimited", "Bez limitu").to_owned()
            } else {
                let seconds = (value + 999) / 1000;
                format!("{}:{:02}", seconds / 60, seconds % 60)
            }
        } else {
            signed(value)
        };
        draw.pair(left, label, value, value_ink());
    }
}

/// One skill with its icon and bar. A raised level is green, a lowered one red.
fn skill(
    draw: &mut Draw,
    right: Entity,
    scene: &Scene,
    family: usize,
    (label, value): (String, String),
) {
    let skills = scene.facts.skills.as_ref();
    let current = skills.and_then(|skills| {
        let current = *skills.current_levels?.get(family)?;
        Some((current, u32::from(*skills.loyalty_levels.get(family)?)))
    });
    let (value, ink) = match current {
        Some((level, base)) => (
            level.to_string(),
            match level.cmp(&base) {
                std::cmp::Ordering::Greater => Color::srgb_u8(68, 173, 37),
                std::cmp::Ordering::Less => Color::srgb_u8(178, 34, 34),
                std::cmp::Ordering::Equal => grey(187),
            },
        ),
        None => (value, grey(187)),
    };
    let line = draw.pair(right, label, value, ink);
    draw.commands
        .entity(line)
        .try_insert(Name::new("cyclopedia.skill"));
    // The icon stands beside the bar.
    let row = draw.node(
        right,
        Node {
            width: percent(100.),
            height: px(9.),
            margin: UiRect::top(px(2. - LINE_GAP)),
            flex_shrink: 0.,
            column_gap: px(5.),
            align_items: AlignItems::Center,
            ..default()
        },
    );
    let icon = draw.node(
        row,
        Node {
            width: px(9.),
            height: px(9.),
            flex_shrink: 0.,
            ..default()
        },
    );
    if let Some(image) = scene
        .icons
        .zip(u8::try_from(family).ok())
        .and_then(|(icons, family)| skill_icon(icons, family))
    {
        draw.commands
            .entity(icon)
            .try_insert(ImageNode::new(image.clone()));
    }
    if let Some(progress) = skills.and_then(|skills| skills.trained.skills.get(family)) {
        let part = (u64::from(progress.percent), 10_000);
        let bar = draw.bar(row, part, Color::srgb_u8(0, 192, 0));
        draw.commands
            .entity(bar)
            .entry::<Node>()
            .and_modify(|mut node| node.flex_shrink = 1.);
    }
}
