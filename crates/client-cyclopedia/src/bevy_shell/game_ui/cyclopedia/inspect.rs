//! The profile page with the equipment, and the tables of deaths and kills.
use super::{
    CharacterTab, Control, CyclopediaCharacterPanel, Kind, Tab,
    draw::{Draw, grey, label_ink, shade, value_ink},
    holdings,
    widgets::{Scene, localized, sized_button},
};
use crate::bevy_shell::game_ui::parts::{HoverText, Picture, Tile, picture, tile};
use crate::bevy_shell::ui::sheet;
use bevy::{picking::pointer::PointerButton, prelude::*};
use oteryn_client_runtime::cyclopedia_character::KillStatus;
use oteryn_client_ui::{cyclopedia_character as model, house::format_ownership_date};
use oteryn_client_ui_bevy as source;

/// The left and top of every slot in the 106x142 panel, by slot number; the backpack is last.
const SLOTS: [(Option<u8>, f32, f32); 10] = [
    (Some(1), 36., 0.),
    (Some(2), 0., 18.),
    (Some(3), 36., 36.),
    (Some(4), 72., 54.),
    (Some(5), 0., 54.),
    (Some(6), 36., 72.),
    (Some(7), 36., 108.),
    (Some(8), 0., 90.),
    (Some(9), 72., 90.),
    (None, 72., 18.),
];

/// A label that ends in the middle of the page's left half, and its value beside it.
fn fact(draw: &mut Draw, parent: Entity, label: &str, value: &str) {
    let row = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.fact",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let place = draw.node(
        row,
        sheet::styled(
            "cyclopedia.fact.label",
            Node {
                flex_shrink: 0.,
                justify_content: JustifyContent::FlexEnd,
                ..default()
            },
        ),
    );
    draw.text(place, label, label_ink());
    draw.text(row, value, value_ink());
}

/// The equipment or the outfit with its two buttons, and what is known about the character.
pub(super) fn profile(
    draw: &mut Draw,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) {
    let facts = scene.facts;
    let Some(profile) = &panel.profile else {
        draw.text(parent, model::profile_heading(panel), value_ink());
        return;
    };
    let top = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.profile",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let panel_node = draw.node(
        top,
        sheet::styled(
            "cyclopedia.outfit",
            Node {
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    if scene.outfit {
        draw.commands
            .entity(panel_node)
            .try_insert(Name::new("cyclopedia.outfit"));
        picture(draw.commands, draw.skins, panel_node, &facts.outfit(), 106.);
    } else {
        draw.commands
            .entity(panel_node)
            .try_insert(Name::new("cyclopedia.equipment"));
        for (slot, left, top) in SLOTS {
            let space = draw.node(
                panel_node,
                sheet::styled(
                    "cyclopedia.equipment.slot",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(left),
                        top: px(top),
                        ..default()
                    },
                ),
            );
            let shared = profile
                .equipment
                .iter()
                .find(|item| Some(item.slot) == slot);
            // A profile without equipment shows what this client sees its character wear.
            let worn = facts.worn.iter().find(|(worn, _)| *worn == slot);
            let shown = match shared {
                Some(item) => Tile {
                    picture: Picture::item_key(&item.definition, item.quantity),
                    hover: holdings::name(&panel.items, &item.definition),
                    ..default()
                },
                None => Tile {
                    picture: worn.map_or(Picture::None, |(_, picture)| picture.clone()),
                    ..default()
                },
            };
            tile(draw.commands, draw.skins, space, shown);
        }
    }
    for (kind, icon, label) in [
        (
            Kind::Outfit,
            Picture::Art("cyclo-character", "O"),
            localized("Outfit or equipment", "Strój lub ekwipunek"),
        ),
        (
            Kind::Wheel,
            Picture::Art("control-wheel", "W"),
            localized("Wheel of Destiny", "Koło Przeznaczenia"),
        ),
    ] {
        let button = sized_button(
            draw.commands,
            draw.skins,
            top,
            Control { kind, ..control },
            "",
            !panel.selected,
            34.,
        );
        draw.commands
            .entity(button)
            .try_insert(HoverText(label.into()))
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.height = px(34.);
                // The two buttons stand 2 px apart.
                node.margin.left = px(if kind == Kind::Wheel { -3. } else { 0. });
            });
        picture(draw.commands, draw.skins, button, &icon, 24.);
    }
    let heading = localized("You are inspecting", "Oglądasz");
    draw.text(parent, format!("{heading}: {}", profile.name), grey(247));
    let parent = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.profile.facts",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    draw.commands
        .entity(parent)
        .try_insert(source::frame(draw.skins.inset.clone(), [1.; 4]));
    if let Some(level) = facts.level {
        let label = localized("Level", "Poziom");
        fact(draw, parent, label, &level.to_string());
    }
    let vocation = facts.vocation_title();
    if !vocation.is_empty() {
        let label = localized("Vocation", "Profesja");
        fact(draw, parent, label, vocation);
    }
    if profile.equipment.is_empty() {
        draw.text(
            parent,
            localized(
                "No equipment shared in this profile",
                "Profil nie pokazuje ekwipunku",
            ),
            value_ink(),
        );
    }
    let mut badges = profile
        .badges
        .iter()
        .filter(|badge| !panel.hidden_badges.contains(&badge.id()))
        .peekable();
    if badges.peek().is_none() {
        draw.text(
            parent,
            localized(
                "No visible earned badges in this profile",
                "Profil nie pokazuje zdobytych odznak",
            ),
            value_ink(),
        );
    }
    let earned = localized("Earned badge", "Zdobyta odznaka");
    for badge in badges {
        draw.text(parent, format!("{earned}: {}", badge.name()), value_ink());
    }
}

/// A row of a table that a click marks; it keeps the shade it has without the mark.
#[derive(Component)]
struct Pick(Color);

/// The ink of the marked row (`$on` of the reference).
const PICKED_INK: u8 = 244;

/// A row of deaths or kills. The first one is marked until the player clicks another.
fn fight_row(draw: &mut Draw, parent: Entity, index: usize) -> (Entity, Color) {
    let row = draw.table_row(parent, index, px(18.));
    draw.commands
        .entity(row)
        .try_insert(Pick(shade(index)))
        .observe(pick);
    if index == 0 {
        draw.commands
            .entity(row)
            .try_insert(BackgroundColor(grey(88)));
        (row, grey(PICKED_INK))
    } else {
        (row, value_ink())
    }
}

/// Marks the clicked row and takes the mark from the others.
fn pick(
    event: On<PointerClick>,
    mut rows: Query<(Entity, &Pick, &mut BackgroundColor, &Children)>,
    mut inks: Query<&mut TextColor>,
) {
    if event.button != PointerButton::Primary {
        return;
    }
    for (row, pick, mut back, cells) in &mut rows {
        let (color, from, to) = if row == event.entity {
            (grey(88), value_ink(), grey(PICKED_INK))
        } else {
            (pick.0, grey(PICKED_INK), value_ink())
        };
        back.set_if_neq(BackgroundColor(color));
        // A coloured status keeps its colour.
        for cell in cells {
            if let Ok(mut ink) = inks.get_mut(*cell)
                && ink.0 == from
            {
                ink.0 = to;
            }
        }
    }
}

/// `RecentDeaths` and `RecentKills`: the date, the cause and, for kills, the status.
/// Returns whether there is a row.
pub(super) fn fights(
    draw: &mut Draw,
    parent: Entity,
    tab: Tab,
    panel: &CyclopediaCharacterPanel,
) -> bool {
    let kills = tab != Tab::Character(CharacterTab::RecentDeaths);
    let head = draw.table_row(parent, 1, px(18.));
    let heading = grey(247);
    draw.cell(
        head,
        localized("Date and Time", "Data i godzina"),
        px(154.),
        heading,
    );
    let cause = if kills {
        localized("Description", "Opis")
    } else {
        localized("Cause of Death", "Przyczyna śmierci")
    };
    draw.cell(head, cause, Val::Auto, heading);
    if kills {
        draw.cell(head, localized("Status", "Status"), px(90.), heading);
    }
    if tab == Tab::KillCredits {
        let credits = panel.kill_credits.rows();
        let mut any = false;
        for (index, credit) in credits.into_iter().flatten().enumerate() {
            any = true;
            let (row, ink) = fight_row(draw, parent, index);
            let date = format_ownership_date(credit.at_unix_ms);
            draw.cell(row, date, px(154.), ink);
            // The server names neither the victim nor the fight; the ends of their numbers
            // tell the rows apart.
            let end = |id: &[u8; 16]| {
                id[12..]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            };
            let text = format!(
                "{} {} ({})",
                localized("Victim", "Ofiara"),
                end(&credit.victim),
                end(&credit.occurrence)
            );
            draw.cell(row, text, Val::Auto, ink);
            let role = if credit.final_blow {
                tr!("Final blow")
            } else {
                tr!("Assist")
            };
            draw.cell(row, role, px(90.), ink);
        }
        return any;
    }
    let rows = model::history_rows(panel);
    for (index, fight) in rows.iter().enumerate() {
        let (row, text_ink) = fight_row(draw, parent, index);
        let date = format_ownership_date(fight.at);
        draw.cell(row, date, px(154.), text_ink);
        draw.cell(row, fight.description.clone(), Val::Auto, text_ink);
        if let Some(status) = fight.status {
            let (label, ink) = match status {
                KillStatus::Unjustified => (
                    localized("Unjustified", "Nieuzasadnione"),
                    Color::srgb_u8(192, 0, 0),
                ),
                KillStatus::GuildWar => (localized("Guild war", "Wojna gildii"), text_ink),
            };
            draw.cell(row, label, px(90.), ink);
        }
        if let Some(death) = fight
            .death
            .as_ref()
            .filter(|death| !death.most_damage.is_empty())
        {
            let label = localized("Most damage", "Najwięcej obrażeń");
            draw.commands.entity(row).try_insert((
                bevy::picking::hover::Hovered::default(),
                HoverText(format!("{label}: {}", death.most_damage)),
            ));
        }
    }
    !rows.is_empty()
}

/// Previous, the page number and Next, as under the tables of the reference.
pub(super) fn pager(
    draw: &mut Draw,
    footer: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    tab: Tab,
) {
    let page = |offset: u16, size: usize| usize::from(offset) / size.max(1) + 1;
    let counted = |offset: u16, total: u16| {
        let pages = usize::from(total).div_ceil(24).max(1);
        format!("{} / {pages}", page(offset, 24))
    };
    let number = match tab {
        Tab::Items => (panel.items.page.as_ref()).map(|page| counted(page.offset, page.total)),
        Tab::Familiars | Tab::Character(CharacterTab::Appearances) => {
            (panel.gallery.page.as_ref()).map(|page| counted(page.offset, page.total))
        }
        Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills) => panel
            .displayed_offset
            .map(|offset| page(offset, usize::from(panel.limit)).to_string()),
        _ => None,
    };
    for next in [false, true] {
        if next && let Some(number) = &number {
            draw.text(
                footer,
                format!("{} {number}", localized("Page", "Strona")),
                value_ink(),
            );
        }
        let (kind, label) = if next {
            (Kind::Next, tr!("Next"))
        } else {
            (Kind::Previous, tr!("Previous"))
        };
        sized_button(
            draw.commands,
            draw.skins,
            footer,
            Control { kind, ..control },
            label,
            !panel.selected || !tab.can_page(next, panel),
            86.,
        );
    }
}
