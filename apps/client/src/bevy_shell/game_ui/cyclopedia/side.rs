//! The left column of `tab/character/character.otui`: the outfit header and the categories.
use super::{
    CharacterTab, Control, CyclopediaCharacterPanel, Group, Kind, Tab,
    draw::{Draw, grey, value_ink},
    widgets::{Scene, localized, sized_button, tab_caption},
};
use crate::bevy_shell::game_ui::parts::{LocalPicture, Picture, arrow, picture};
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
        Node {
            width: px(170.),
            height: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(3.),
            overflow: Overflow::clip(),
            ..default()
        },
    );
    draw.commands
        .entity(column)
        .try_insert(Name::new("cyclopedia.tabs"));
    header(draw, column, control, panel, scene);
    for entry in entries(panel.kill_credits.selected) {
        match entry {
            Entry::Page(tab, icon) => {
                let checked = scene.tab == tab;
                category(
                    draw,
                    column,
                    Control {
                        kind: Kind::Tab(tab),
                        ..control
                    },
                    (&icon, tab_caption(tab), 150.),
                    !panel.selected,
                    checked,
                    checked.then_some(true),
                );
            }
            Entry::Group(group, label, icon, pages) => {
                let open = scene.group == group;
                category(
                    draw,
                    column,
                    Control {
                        kind: Kind::Group(group),
                        ..control
                    },
                    (&icon, label, 150.),
                    false,
                    false,
                    (!open).then_some(false),
                );
                let inner = draw.column(column, px(150.));
                draw.commands
                    .entity(inner)
                    .entry::<Node>()
                    .and_modify(move |mut node| {
                        node.row_gap = px(0.);
                        node.align_items = AlignItems::FlexEnd;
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
                        (&Picture::None, tab_caption(*tab), 140.),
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
    (icon, label, width): (&Picture, &str, f32),
    disabled: bool,
    checked: bool,
    mark: Option<bool>,
) {
    let frame = draw.node(
        parent,
        Node {
            width: px(width),
            height: px(22.),
            padding: px(1.).all(),
            flex_shrink: 0.,
            ..default()
        },
    );
    let skins = draw.skins;
    draw.commands
        .entity(frame)
        .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    let has_icon = *icon != Picture::None;
    let button = sized_button(
        draw.commands,
        skins,
        frame,
        control,
        label,
        disabled,
        width - 2.,
    );
    draw.commands
        .entity(button)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.justify_content = JustifyContent::FlexStart;
            node.padding.left = px(if has_icon { 22. } else { 5. });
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
                node.top = px(4.);
            });
    }
    if let Some(right) = mark {
        let space = draw.node(
            button,
            Node {
                position_type: PositionType::Absolute,
                right: px(2.),
                top: px(0.),
                width: px(18.),
                height: px(18.),
                ..default()
            },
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
        170.,
    );
    draw.commands
        .entity(button)
        .try_insert(Name::new("cyclopedia.header"))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.height = px(118.);
            node.flex_direction = FlexDirection::Column;
            node.margin.bottom = px(4.);
        });
    if scene.tab == inspection {
        draw.commands.entity(button).try_insert(Checked);
    }
    picture(draw.commands, draw.skins, button, &facts.outfit(), 64.);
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
