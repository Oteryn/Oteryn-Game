//! The left column of `tab/character/character.otui`: the outfit header and the categories.
use super::{
    CharacterTab, Control, CyclopediaCharacterPanel, Group, Kind, Tab,
    draw::{Draw, grey, value_ink},
    widgets::{Scene, localized, sized_button, tab_caption},
};
use crate::bevy_shell::game_ui::parts::{LocalPicture, Picture, arrow, picture};
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui::Checked};
use oteryn_client_ui_bevy as source;

enum Entry {
    Page(Tab, Picture),
    Group(Group, &'static str, Picture, &'static [Tab]),
}

const GENERAL: [Tab; 5] = [
    Tab::General,
    Tab::Character(CharacterTab::Offence),
    Tab::Character(CharacterTab::Defence),
    Tab::Character(CharacterTab::Misc),
    Tab::Badges,
];
const BATTLE: [Tab; 2] = [
    Tab::Character(CharacterTab::RecentDeaths),
    Tab::Character(CharacterTab::RecentPvpKills),
];
const BATTLE_WITH_CREDITS: [Tab; 3] = [
    Tab::Character(CharacterTab::RecentDeaths),
    Tab::Character(CharacterTab::RecentPvpKills),
    Tab::KillCredits,
];
const LOOKS: [Tab; 2] = [Tab::Character(CharacterTab::Appearances), Tab::Familiars];

/// The width of every line of the list.
const WIDTH: f32 = 150.;

/// The 13x13 picture of a page inside a group, from the player's own folder.
fn page_icon(tab: Tab) -> Picture {
    let file = match tab {
        Tab::General => "images/icon-character-generalstats-overview.png",
        Tab::Character(CharacterTab::Offence) => "images/icon-character-generalstats-offence.png",
        Tab::Character(CharacterTab::Defence) => "images/icon-character-generalstats-defence.png",
        Tab::Character(CharacterTab::Misc) => "images/icon-character-generalstats-misc.png",
        Tab::Character(CharacterTab::RecentDeaths) => {
            "images/icon-character-battleresults-recentdeaths.png"
        }
        Tab::Character(CharacterTab::RecentPvpKills) => {
            "images/icon-character-battleresults-recentpvpkills.png"
        }
        _ => return Picture::None,
    };
    Picture::Local(LocalPicture::whole(file, 13, 13), Box::new(Picture::None))
}

fn entries(credits: bool) -> [Entry; 7] {
    // The 13x13 pictures of the player's own folder over the built-in ones.
    let icon = |file, key| {
        let own = LocalPicture::whole(file, 13, 13);
        Picture::Local(own, Box::new(Picture::Art(key, "")))
    };
    let page = |tab, file, key| Entry::Page(tab, icon(file, key));
    [
        Entry::Group(
            Group::General,
            localized("General Stats", "Statystyki ogólne"),
            icon("images/icon-character-generalstats.png", "cyclo-character"),
            &GENERAL,
        ),
        Entry::Group(
            Group::Battle,
            localized("Battle Results", "Wyniki walk"),
            icon("images/icon-character-battleresults.png", "cyclo-encounter"),
            if credits {
                &BATTLE_WITH_CREDITS
            } else {
                &BATTLE
            },
        ),
        page(
            Tab::Character(CharacterTab::Achievements),
            "images/icon-character-achievement.png",
            "cyclo-bosstiary",
        ),
        page(Tab::Items, "images/icon-character-items.png", "cyclo-items"),
        Entry::Group(
            Group::Appearances,
            localized("Appearances", "Wyglądy"),
            icon("images/icon-character-outfitsmounts.png", "cyclo-character"),
            &LOOKS,
        ),
        page(
            Tab::Character(CharacterTab::StoreSummary),
            "images/icon-character-store.png",
            "control-store",
        ),
        page(
            Tab::Titles,
            "images/icon-character-titles.png",
            "cyclo-slots",
        ),
    ]
}

pub(super) fn column(
    draw: &mut Draw,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) {
    let column = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.tabs",
            Node {
                height: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    draw.commands
        .entity(column)
        .try_insert(Name::new("cyclopedia.tabs"));
    header(draw, column, control, panel, scene);
    let list = draw.node(
        column,
        sheet::styled(
            "cyclopedia.menu",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    draw.commands
        .entity(list)
        .try_insert(Name::new("cyclopedia.menu"))
        .try_insert(source::frame(draw.skins.inset.clone(), [1.; 4]));
    for entry in entries(panel.kill_credits.selected) {
        match entry {
            Entry::Page(tab, icon) => {
                let checked = scene.tab == tab;
                category(
                    draw,
                    list,
                    Control {
                        kind: Kind::Tab(tab),
                        ..control
                    },
                    (&icon, tab_caption(tab)),
                    !panel.selected,
                    checked,
                    checked.then_some(true),
                );
            }
            Entry::Group(group, label, icon, pages) => {
                let open = scene.group == group;
                category(
                    draw,
                    list,
                    Control {
                        kind: Kind::Group(group),
                        ..control
                    },
                    (&icon, label),
                    false,
                    false,
                    (!open).then_some(false),
                );
                let inner = draw.column(list, px(WIDTH));
                draw.commands
                    .entity(inner)
                    .entry::<Node>()
                    .and_modify(move |mut node| {
                        node.row_gap = px(0.);
                        // The pages follow their group without the gap of the list.
                        node.margin.top = px(-5.);
                        node.display = if open { Display::Flex } else { Display::None };
                    });
                for tab in pages {
                    let checked = scene.tab == *tab;
                    category(
                        draw,
                        inner,
                        Control {
                            kind: Kind::Tab(*tab),
                            ..control
                        },
                        (&page_icon(*tab), tab_caption(*tab)),
                        !panel.selected,
                        checked,
                        checked.then_some(true),
                    );
                }
            }
        }
    }
}

/// One line of the column; `mark` is its arrow, to the right or down.
fn category(
    draw: &mut Draw,
    parent: Entity,
    control: Control,
    (icon, label): (&Picture, &str),
    disabled: bool,
    checked: bool,
    mark: Option<bool>,
) {
    let frame = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.menu.entry",
            Node {
                width: px(WIDTH),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let skins = draw.skins;
    let has_icon = *icon != Picture::None;
    let button = sized_button(draw.commands, skins, frame, control, label, disabled, WIDTH);
    draw.commands
        .entity(button)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.justify_content = JustifyContent::FlexStart;
            node.padding.left = px(22.);
        });
    if checked {
        draw.commands.entity(button).try_insert(Checked);
    }
    if has_icon {
        // Beside the button in its frame, so that the button's only text is its caption.
        let icon = picture(draw.commands, skins, frame, icon, 13.);
        draw.commands
            .entity(icon)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.position_type = PositionType::Absolute;
                node.left = px(6.);
                node.top = px(3.);
            });
    }
    if let Some(right) = mark {
        let space = draw.node(
            button,
            sheet::styled(
                "cyclopedia.menu.arrow",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
        );
        draw.commands.entity(space).try_insert(Pickable::IGNORE);
        arrow(draw.commands, space, right);
    }
}

/// The header with the name, the outfit, the level and the vocation. A click on it opens the
/// page with the equipment.
fn header(
    draw: &mut Draw,
    column: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) {
    let facts = scene.facts;
    let inspection = Tab::Character(CharacterTab::Inspection);
    let button = sized_button(
        draw.commands,
        draw.skins,
        column,
        Control {
            kind: Kind::Tab(inspection),
            ..control
        },
        &facts.name,
        !panel.selected,
        164.,
    );
    draw.commands
        .entity(button)
        .try_insert(Name::new("cyclopedia.header"))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.height = px(123.);
            node.padding.top = px(1.);
            node.flex_direction = FlexDirection::Column;
            node.justify_content = JustifyContent::FlexStart;
        });
    if scene.tab == inspection {
        draw.commands.entity(button).try_insert(Checked);
    }
    let outfit = picture(draw.commands, draw.skins, button, &facts.outfit(), 64.);
    draw.commands
        .entity(outfit)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = px(5.).vertical().with_top(px(8.)));
    let level = facts
        .level
        .map(|level| format!("{}: {level}", localized("Level", "Poziom")))
        .unwrap_or_default();
    let text = draw.text(
        button,
        format!("{level}\n{}", facts.vocation_title()),
        if panel.selected {
            value_ink()
        } else {
            grey(112)
        },
    );
    draw.commands
        .entity(text)
        .try_insert((TextLayout::justify(Justify::Center), Pickable::IGNORE));
}
