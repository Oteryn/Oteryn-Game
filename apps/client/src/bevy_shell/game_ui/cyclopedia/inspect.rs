//! The profile page with the equipment, and the tables of deaths and kills.
use super::{
    CharacterTab, Control, CyclopediaCharacterPanel, Kind, Tab,
    draw::{Draw, grey, value_ink},
    holdings,
    widgets::{Scene, localized, sized_button},
};
use crate::bevy_shell::game_ui::parts::{HoverText, Picture, Tile, picture, tile};
use bevy::prelude::*;
use oteryn_client_runtime::cyclopedia_character::KillStatus;
use oteryn_client_ui::{cyclopedia_character as model, house::format_ownership_date};

/// The left and top of every slot in the 140x148 panel, by slot number; the backpack is last.
const SLOTS: [(Option<u8>, f32, f32); 10] = [
    (Some(1), 53., 3.),
    (Some(2), 14., 16.),
    (Some(3), 53., 40.),
    (Some(4), 92., 53.),
    (Some(5), 14., 53.),
    (Some(6), 53., 77.),
    (Some(7), 53., 114.),
    (Some(8), 14., 90.),
    (Some(9), 92., 90.),
    (None, 92., 16.),
];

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
        Node {
            width: percent(100.),
            height: px(150.),
            flex_shrink: 0.,
            column_gap: px(5.),
            ..default()
        },
    );
    let panel_node = draw.node(
        top,
        Node {
            width: px(140.),
            height: px(148.),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    );
    if scene.outfit {
        draw.commands
            .entity(panel_node)
            .try_insert(Name::new("cyclopedia.outfit"));
        picture(draw.commands, draw.skins, panel_node, &facts.outfit(), 128.);
    } else {
        draw.commands
            .entity(panel_node)
            .try_insert(Name::new("cyclopedia.equipment"));
        for (slot, left, top) in SLOTS {
            let space = draw.node(
                panel_node,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(left),
                    top: px(top),
                    ..default()
                },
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
            .and_modify(|mut node| node.height = px(34.));
        picture(draw.commands, draw.skins, button, &icon, 24.);
    }
    let heading = localized("You are inspecting", "Oglądasz");
    draw.text(parent, format!("{heading}: {}", profile.name), grey(247));
    if let Some(level) = facts.level {
        let label = localized("Level", "Poziom");
        draw.pair(parent, label, level.to_string(), value_ink());
    }
    let vocation = facts.vocation_title();
    if !vocation.is_empty() {
        let label = localized("Vocation", "Profesja");
        draw.pair(parent, label, vocation, value_ink());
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
            let row = draw.table_row(parent, index, px(18.));
            let date = format_ownership_date(credit.at_unix_ms);
            draw.cell(row, date, px(154.), value_ink());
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
            draw.cell(row, text, Val::Auto, value_ink());
            let role = if credit.final_blow {
                tr!("Final blow")
            } else {
                tr!("Assist")
            };
            draw.cell(row, role, px(90.), value_ink());
        }
        return any;
    }
    let rows = model::history_rows(panel);
    for (index, fight) in rows.iter().enumerate() {
        let row = draw.table_row(parent, index, px(18.));
        let date = format_ownership_date(fight.at);
        draw.cell(row, date, px(154.), value_ink());
        draw.cell(row, fight.description.clone(), Val::Auto, value_ink());
        if let Some(status) = fight.status {
            let (label, ink) = match status {
                KillStatus::Unjustified => (
                    localized("Unjustified", "Nieuzasadnione"),
                    Color::srgb_u8(192, 0, 0),
                ),
                KillStatus::GuildWar => (localized("Guild war", "Wojna gildii"), value_ink()),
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
