//! The character stats page and what the client knows about its own character.
use super::{
    Control, CyclopediaCharacterPanel, Kind, artwork,
    draw::{Draw, grey, value_ink},
    hints,
    live::Live,
    purchases, rows,
    widgets::{Scene, localized, sized_button},
};
use crate::bevy_shell::ui::sheet;
use crate::{
    bevy_shell::game_ui::{
        art::skill_icon,
        cyclopedia_frame::comma,
        cyclopedia_items::{worth, worth_mark},
        parts::{HoverText, Picture, picture},
        species::species_name,
    },
    play::PlayLink,
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    cyclopedia_character::{
        Badge,
        gallery::{Entry, Kind as EntryKind},
    },
    depot::ItemEntry,
    premium_overview::State as PremiumState,
    skill_display::SkillDisplay,
};
use oteryn_client_ui::{
    cyclopedia_character as model,
    localization::{Language, current},
};
use std::time::{Duration, Instant};

/// The most minutes of stamina and of offline training.
const STAMINA: u64 = 2520;
const TRAINING: u64 = 720;

/// Facts for the header, the bars and the equipment. They are read when the page is drawn.
pub(super) struct Facts {
    pub name: String,
    pub level: Option<u32>,
    vocation: Option<u8>,
    look: Option<u32>,
    /// The colours of the own outfit.
    pub dye: Option<artwork::Dye>,
    addons: u8,
    /// The addons that the character may wear with each of its outfits.
    allowed_addons: Vec<(u32, u8)>,
    skills: Option<SkillDisplay>,
    /// The values of the Skills window: XP rate, boost, hit points, mana, soul, capacity,
    /// speed, food and stamina.
    values: [Option<i64>; 9],
    /// The percent of experience the server gives at the own stamina.
    stamina_rate: Option<u32>,
    /// The lines of the running XP boosts.
    boosts: String,
    /// The running potions.
    pub concoctions: Vec<Concoction>,
    /// Purchases of the store summary.
    pub purchases: Vec<purchases::Line>,
    /// The worn items by their slot number; the backpack has none.
    pub worn: Vec<(Option<u8>, Picture)>,
    /// The colour of the value of an item on the profile, by its slot.
    pub marks: Vec<(Option<u8>, Color)>,
    pub about: About,
}

/// What the client knows about its own character from other windows.
#[derive(Clone, Default, PartialEq)]
pub(super) struct About {
    outfit: Option<String>,
    prey: Vec<&'static str>,
    title: Option<&'static str>,
    pub premium: Option<bool>,
}
impl About {
    pub fn read(link: &PlayLink) -> Self {
        let chosen = link.appearance_panel().confirmed;
        let prey = link.prey_panel().confirmed;
        let titles = link.character_info_panel().own_titles;
        Self {
            outfit: chosen.map(|worn| {
                model::Gallery::display_name(&Entry {
                    kind: EntryKind::Outfit,
                    key: worn.selection.outfit_key,
                    look_type: 0,
                })
            }),
            prey: prey.map_or_else(Vec::new, |prey| {
                let chosen = prey.slots.iter().map(|slot| slot.selected.as_str());
                chosen.filter_map(species_name).collect()
            }),
            title: titles
                .and_then(|titles| titles.selected)
                .map(|title| title.name()),
            premium: (link.premium_overview_facts().1)
                .map(|facts| facts.state == PremiumState::Active && facts.left_seconds > 0),
        }
    }
    /// The lines of the profile below the vocation.
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        let mut lines = Vec::new();
        if let Some(outfit) = &self.outfit {
            lines.push((localized("Outfit", "Strój"), outfit.clone()));
        }
        if !self.prey.is_empty() {
            lines.push((localized("Prey", "Ofiara"), self.prey.join(", ")));
        }
        if let Some(title) = self.title {
            lines.push((localized("Title", "Tytuł"), title.to_owned()));
        }
        lines
    }
}

/// The colours of the items that the profile shows; a shared item goes before the worn one.
fn marks(link: &PlayLink, panel: &CyclopediaCharacterPanel) -> Vec<(Option<u8>, Color)> {
    let shared = panel.profile.iter().flat_map(|profile| &profile.equipment);
    let mut items: Vec<_> = shared
        .filter_map(|item| Some((Some(item.slot), PlayLink::key_definition(&item.definition)?)))
        .collect();
    if panel.target.is_none()
        && let Some(inventory) = link.inventory_panel().inventory
    {
        let id = |item: &ItemEntry| item.item_definition_ref.get();
        items.extend(inventory.main_backpack.iter().map(|item| (None, id(item))));
        let equipment = inventory.equipment.iter();
        items.extend(equipment.map(|row| (Some(row.slot as u8), id(&row.item))));
    }
    (items.into_iter())
        .filter_map(|(slot, id)| Some((slot, worth_mark(worth(link, id)?)?)))
        .collect()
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
                dye: None,
                addons: 0,
                allowed_addons: Vec::new(),
                skills: None,
                values: [None; 9],
                stamina_rate: None,
                boosts: String::new(),
                concoctions: Vec::new(),
                purchases: Vec::new(),
                worn: Vec::new(),
                marks: marks(link, panel),
                about: About::default(),
            };
        }
        let skills = link.skill_progress_panel().complete;
        let appearance = link.appearance_panel();
        let catalogue = appearance.catalogue.as_ref();
        let chosen = appearance.confirmed.as_ref().map(|worn| &worn.selection);
        let own = link.own_look();
        let look = chosen
            .and_then(|chosen| {
                let outfits = &catalogue?.outfits;
                outfits.iter().find(|row| row.key == chosen.outfit_key)
            })
            .map(|outfit| outfit.look_type)
            .or(own.map(|(look, ..)| look));
        let addons = chosen
            .map(|chosen| chosen.addons)
            .or(own.map(|(_, _, addons)| addons))
            .unwrap_or_default();
        let allowed_addons = catalogue.map_or_else(Vec::new, |catalogue| {
            let outfits = catalogue.outfits.iter();
            outfits
                .map(|outfit| (outfit.look_type, outfit.permitted_addons))
                .collect()
        });
        let dye = chosen
            .map(|chosen| chosen.colours)
            .or(own.map(|(_, colours, _)| colours))
            .and_then(|colours| {
                let colour = |part: u16| catalogue?.palette.get(usize::from(part)).copied();
                let [head, primary, secondary, detail] = colours.map(colour);
                Some([head?, primary?, secondary?, detail?])
            });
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
            dye,
            addons,
            allowed_addons,
            values: link.skill_resource_values(),
            stamina_rate: link.own_stamina_rate(),
            boosts: boosts(link),
            concoctions: concoctions(link),
            purchases: purchases::read(link, panel),
            skills,
            worn,
            marks: marks(link, panel),
            about: About::read(link),
        }
    }
    /// The own outfit in its colours and with its addons, `size` pixels wide and high.
    pub fn outfit(&self, draw: &mut Draw, parent: Entity, size: f32) -> Entity {
        let Some(look) = self.look else {
            let unknown = Picture::Art("cyclo-character", "");
            return picture(draw.commands, draw.skins, parent, &unknown, size);
        };
        let portrait = artwork::Portrait {
            look,
            dye: self.dye,
            addons: self.addons,
            walking: false,
        };
        let node = Node {
            width: px(size),
            height: px(size),
            ..default()
        };
        let node = sheet::styled("part.picture", node);
        draw.node(parent, (portrait, Pickable::IGNORE, node))
    }
    pub fn allowed_addons(&self, look: u32) -> u8 {
        let outfit = self.allowed_addons.iter().find(|(own, _)| *own == look);
        outfit.map_or(0, |(_, addons)| *addons)
    }
    pub fn vocation_title(&self) -> &'static str {
        self.vocation
            .and_then(oteryn_client_ui::cyclopedia_character_vocation::vocation_title)
            .map_or("", rows::vocation)
    }
}

/// A potion whose effect runs.
pub(super) struct Concoction {
    pub item: u32,
    pub name: &'static str,
    pub ends: Instant,
}

/// The running potions; the boosts of experience stand with the experience.
pub(super) fn concoctions(link: &PlayLink) -> Vec<Concoction> {
    let potions = link.potion_durations_panel();
    let Some((snapshot, at)) = potions.snapshot.zip(potions.received_at) else {
        return Vec::new();
    };
    let now = Instant::now();
    (snapshot.active.iter())
        .filter(|effect| effect.item_id != 0)
        .filter_map(|effect| {
            let ends = at.checked_add(Duration::from_millis(effect.remaining_ms))?;
            (ends > now).then(|| Concoction {
                item: effect.item_id,
                name: oteryn_client_ui::potion_durations::potion_name(effect.item_id),
                ends,
            })
        })
        .collect()
}

/// The running store and daily XP boosts with their remaining time.
fn boosts(link: &PlayLink) -> String {
    let potions = link.potion_durations_panel();
    potions
        .snapshot
        .zip(potions.received_at)
        .map(|(snapshot, at)| {
            let elapsed = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
            oteryn_client_ui::daily_boost::xp_boost_lines(&snapshot.active, elapsed)
        })
        .unwrap_or_default()
}

/// The text of one of `PlayLink::skill_resource_values`.
pub(super) fn resource(index: usize, values: &[Option<i64>; 9]) -> Option<String> {
    let value = (*values.get(index)?)?;
    Some(match index {
        7 if value < 0 => localized("Unlimited", "Bez limitu").to_owned(),
        7 => {
            let seconds = (value + 999) / 1000;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
        8 => format!("{}:{:02}", value / 60, value % 60),
        _ => signed(value),
    })
}

/// A line whose value keeps itself current.
fn live_pair(
    draw: &mut Draw,
    column: Entity,
    label: impl Into<String>,
    index: usize,
    text: String,
) {
    let row = draw.node(column, sheet::named("cyclopedia.pair"));
    draw.text(row, label, super::draw::label_ink());
    let value = draw.text(row, text, value_ink());
    draw.commands
        .entity(value)
        .try_insert(Live::Resource(index));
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

fn hint(draw: &mut Draw, part: Entity, text: String) {
    draw.commands
        .entity(part)
        .try_insert((HoverText(text), Pickable::default()));
}

/// The bar 2 px under the line above it.
fn gauge(draw: &mut Draw, column: Entity, part: (u64, u64), color: Color, text: String) {
    let bar = draw.bar(column, part, color);
    hint(draw, bar, text);
    draw.commands
        .entity(bar)
        .entry::<Node>()
        .and_modify(|mut node| node.margin.top = px(2. - LINE_GAP));
}

pub(super) fn half(draw: &mut Draw, columns: Entity) -> Entity {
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
    let columns = draw.node(parent, sheet::named("cyclopedia.general"));
    let left = half(draw, columns);
    crate::bevy_shell::game_ui::parts::mark(
        draw.commands,
        columns,
        sheet::layout("cyclopedia.divider", Node::default()),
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
                let value = facts.level.map_or(value, |level| level.to_string());
                draw.pair(left, label, value, value_ink());
                if let Some(skills) = &facts.skills {
                    let part = (u64::from(skills.level_percent), 10_000);
                    let left_over = hints::to_go(skills.level_percent.into());
                    gauge(draw, left, part, Color::srgb_u8(192, 0, 0), left_over);
                }
            }
            1 => {
                // What was gained since the answer counts too.
                let gained = facts.skills.as_ref().map(|skills| skills.experience);
                let value = match gained.or_else(|| value.parse().ok()) {
                    Some(experience) => comma(experience),
                    None => value,
                };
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
                let value = resource(index - 1, &facts.values).unwrap_or_default();
                live_pair(draw, left, label, index - 1, value);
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
                live_pair(draw, left, label, 8, value);
                gauge(
                    draw,
                    left,
                    (minutes.min(STAMINA), STAMINA),
                    hints::stamina_ink(minutes, facts.stamina_rate),
                    hints::stamina(minutes, facts.stamina_rate),
                );
            }
            13 => {
                draw.pair(left, label, value, value_ink());
                let minutes = u64::from(stats.offline_training_minutes).min(TRAINING);
                let percent = 100 * minutes / TRAINING;
                let text = if current() == Language::Pl {
                    format!("Masz {percent}%")
                } else {
                    format!("You have {percent} percent")
                };
                let red = Color::srgb_u8(192, 0, 0);
                gauge(draw, left, (minutes, TRAINING), red, text);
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
    if panel.target.is_none() {
        account(draw, left, facts.about.premium);
    }
    if let Some(earned) = &panel.badges {
        badges(draw, left, earned);
    }
    true
}

/// The state of the own account.
fn account(draw: &mut Draw, parent: Entity, premium: Option<bool>) {
    let green = Color::srgb_u8(68, 173, 37);
    draw.pair(
        parent,
        localized("Online", "Online"),
        localized("Yes", "Tak"),
        green,
    );
    if let Some(premium) = premium {
        let (value, ink) = if premium {
            (localized("Premium", "Premium"), green)
        } else {
            (localized("Free", "Darmowe"), Color::srgb_u8(192, 0, 0))
        };
        let label = localized("Account Status", "Stan konta");
        draw.pair(parent, label, value, ink);
    }
}

/// The names of the earned badges; the cursor tells what a badge was given for.
fn badges(draw: &mut Draw, parent: Entity, earned: &[u8]) {
    let mut earned = Badge::ALL
        .into_iter()
        .filter(|badge| earned.contains(&badge.id()))
        .peekable();
    if earned.peek().is_some() {
        draw.text(parent, localized("Badges", "Odznaki"), grey(247));
    }
    for badge in earned {
        let line = draw.text(parent, badge.name(), value_ink());
        hint(draw, line, badge.description().into());
    }
}

fn experience(
    draw: &mut Draw,
    left: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    facts: &Facts,
) {
    if let Some(rate) = facts.values[0] {
        let line = draw.pair(
            left,
            localized("XP Gain Rate", "Przyrost PD"),
            format!("{}%", signed(rate / 100)),
            Color::srgb_u8(68, 173, 37),
        );
        let boost = facts.values[1].unwrap_or_default();
        let text = hints::xp_gain(rate, boost, facts.stamina_rate, &facts.boosts);
        hint(draw, line, text);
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
        if let Some(value) = resource(index, &facts.values) {
            live_pair(draw, left, label, index, value);
        }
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
    if let Some(text) = current.and_then(|(level, base)| hints::raised(level, base)) {
        hint(draw, line, text);
    }
    // The icon stands beside the bar.
    let row = draw.node(
        right,
        sheet::styled(
            "cyclopedia.skill.bar",
            Node {
                margin: UiRect::top(px(2. - LINE_GAP)),
                ..default()
            },
        ),
    );
    let icon = draw.node(row, sheet::named("cyclopedia.skill.icon"));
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
        hint(draw, bar, hints::to_go(progress.percent.into()));
        draw.commands
            .entity(bar)
            .entry::<Node>()
            .and_modify(|mut node| node.flex_shrink = 1.);
    }
}
