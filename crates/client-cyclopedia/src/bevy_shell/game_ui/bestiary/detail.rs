//! The page of one creature (`Cyclopedia.loadBestiarySelectedCreature`) and its loot list menu.
use super::{
    super::{super::gameplay_dialogs::popup, hud_panes::context_menu},
    model::{Detail, LootItem, RESISTANCES},
    widgets::{GREY, column, framed, heading, label, node, paragraph, row},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{picking::events::PointerClick, ui_widgets::ScrollArea};
use parts::LocalPicture;
use quick_loot::QuickLootFilterMode;

pub fn page(commands: &mut Commands, skins: &Skins, body: Entity, detail: &Detail) {
    let panel = framed(
        commands,
        skins,
        body,
        sheet::styled(
            "bestiary.detail",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_shrink: 1.,
                min_height: px(0.),
                ..column(0.)
            },
        ),
    );
    heading(commands, skins, panel, &detail.name);
    let top = node(
        commands,
        panel,
        sheet::styled(
            "bestiary.detail.top",
            Node {
                width: percent(100.),
                ..row(0.)
            },
        ),
    );
    creature(commands, skins, top, detail);
    kills(commands, skins, top, detail);
    let right = node(
        commands,
        top,
        sheet::styled(
            "bestiary.detail.right",
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                flex_shrink: 1.,
                ..column(0.)
            },
        ),
    );
    resistances(commands, skins, right, detail.resistances);
    traits(commands, skins, right, &detail.traits);
    loot(commands, skins, panel, detail);
}

fn creature(commands: &mut Commands, skins: &Skins, top: Entity, detail: &Detail) {
    let left = node(
        commands,
        top,
        sheet::styled(
            "bestiary.detail.creature",
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                ..column(0.)
            },
        ),
    );
    parts::picture(commands, skins, left, &detail.picture, 96.);
    let caption = localized("Track Kills", "Śledź zabicia");
    let checked = detail.tracking.is_some_and(|tracking| tracking.checked);
    let track = parts::check_box(commands, skins, left, caption, checked);
    commands.entity(track).observe(toggle_tracking);
    if detail.tracking.is_none_or(|tracking| tracking.busy) {
        commands.entity(track).try_insert(InteractionDisabled);
    }
}

fn kills(commands: &mut Commands, skins: &Skins, top: Entity, detail: &Detail) {
    let middle = node(
        commands,
        top,
        sheet::styled(
            "bestiary.detail.kills",
            Node {
                align_items: AlignItems::Center,
                ..column(0.)
            },
        ),
    );
    let caption = localized("Total Kills", "Zabicia");
    label(commands, skins, middle, caption, GREY);
    let goals = detail.thresholds.unwrap_or([u32::MAX; 3]);
    let size = Vec2::new(60., 14.);
    let count = detail.kills.to_string();
    let bars = bars::kill_bars(
        commands,
        skins,
        middle,
        size,
        (detail.kills, goals),
        Some(&count),
    );
    if detail.thresholds.is_none() {
        // The goals are not known yet, so no bar names one.
        commands.entity(bars).try_insert(Visibility::Hidden);
    }
    let names = [
        localized("Health", "Życie"),
        localized("Experience", "Doświadczenie"),
        localized("Speed", "Szybkość"),
        localized("Armor", "Pancerz"),
        localized("Defense", "Obrona"),
    ];
    const ICONS: [LocalPicture; 5] = [
        LocalPicture::whole("images/monster-icon-hitpoints.png", 9, 9),
        LocalPicture::whole("images/monster-icon-experience.png", 9, 9),
        LocalPicture::whole("images/monster-icon-speed.png", 9, 9),
        LocalPicture::whole("images/monster-icon-armor.png", 9, 9),
        LocalPicture::whole("images/monster-icon-mitigation.png", 9, 9),
    ];
    for ((name, icon), value) in names.into_iter().zip(ICONS).zip(&detail.values) {
        let line = node(
            commands,
            middle,
            sheet::styled(
                "bestiary.detail.value",
                Node {
                    width: percent(100.),
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(0.)
                },
            ),
        );
        let left = node(
            commands,
            line,
            sheet::styled(
                "bestiary.detail.value.name",
                Node {
                    align_items: AlignItems::Center,
                    ..row(0.)
                },
            ),
        );
        parts::icon(commands, skins, left, icon, 9.);
        label(commands, skins, left, format!("{name}:"), GREY);
        label(commands, skins, line, value.as_deref().unwrap_or("?"), GREY);
    }
}

/// The pictures of the damage types, in the order of `RESISTANCES`.
const ELEMENTS: [&str; 7] = [
    "images/monster-icon-physical-resist.png",
    "images/monster-icon-earth-resist.png",
    "images/monster-icon-fire-resist.png",
    "images/monster-icon-death-resist.png",
    "images/monster-icon-energy-resist.png",
    "images/monster-icon-holy-resist.png",
    "images/monster-icon-ice-resist.png",
];
const KINDS: [Color; 7] = [
    Color::srgb_u8(170, 170, 170),
    Color::srgb_u8(60, 170, 50),
    Color::srgb_u8(230, 90, 20),
    Color::srgb_u8(130, 40, 60),
    Color::srgb_u8(150, 80, 220),
    Color::srgb_u8(235, 215, 110),
    Color::srgb_u8(110, 200, 235),
];

/// The colour, the words and the width of a resistance bar, from the damage taken in percent.
pub(super) fn resistance(percent: i64) -> (Color, &'static str, f32) {
    let (color, word) = match percent {
        ..=0 => (
            Color::srgb_u8(174, 15, 15),
            localized("(immune)", "(odporny)"),
        ),
        1..100 => (
            Color::srgb_u8(228, 192, 10),
            localized("(strong)", "(silny)"),
        ),
        100 => (Color::WHITE, localized("(neutral)", "(neutralny)")),
        _ => (Color::srgb_u8(24, 206, 24), localized("(weak)", "(słaby)")),
    };
    let share = percent as f32;
    let margin = if percent > 100 {
        15. + (125. - share) * 0.28
    } else {
        22. + (100. - share) * 0.21
    };
    (color, word, (65. - margin).clamp(0., 65.))
}

fn resistances(commands: &mut Commands, skins: &Skins, parent: Entity, values: Option<[i64; 7]>) {
    for (line, kinds) in [0..4, 4..7].into_iter().enumerate() {
        let place = node(
            commands,
            parent,
            sheet::styled(
                "bestiary.resistances",
                Node {
                    margin: UiRect::top(px(if line == 0 { 18. } else { 0. })),
                    ..row(0.)
                },
            ),
        );
        for index in kinds {
            let (Some((_, en, pl)), Some(kind)) = (RESISTANCES.get(index), KINDS.get(index)) else {
                continue;
            };
            let name = localized(en, pl);
            let bar = node(
                commands,
                place,
                sheet::styled(
                    "bestiary.resistance.line",
                    Node {
                        align_items: AlignItems::Center,
                        ..row(0.)
                    },
                ),
            );
            commands.entity(bar).try_insert(Pickable::default());
            let square = Box::new(Picture::Swatch(*kind, 9.));
            let icon = ELEMENTS.get(index).map_or(Picture::None, |file| {
                Picture::Local(LocalPicture::whole(file, 9, 9), square)
            });
            parts::picture(commands, skins, bar, &icon, 9.);
            let track = framed(
                commands,
                skins,
                bar,
                sheet::styled("bestiary.resistance", Node::default()),
            );
            let value = values.and_then(|values| values.get(index).copied());
            let hover = if let Some(value) = value {
                let (color, word, width) = resistance(value);
                let fill = sheet::styled(
                    "bestiary.resistance.fill",
                    Node {
                        width: px((width - 2.).max(0.)),
                        height: percent(100.),
                        ..default()
                    },
                );
                commands.spawn((
                    fill,
                    BackgroundColor(color),
                    Pickable::IGNORE,
                    ChildOf(track),
                ));
                let caption = localized("Sensitive to", "Wrażliwość:");
                format!("{caption} {name} : {value}% {word}")
            } else {
                format!("{}: ?", model::title(name))
            };
            commands.entity(bar).try_insert(HoverText(hover));
        }
    }
}

/// What else the server says of the creature, in the place of OTClient's "Location(s)", which the
/// server does not send.
fn traits(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    traits: &[(String, Option<String>)],
) {
    let area = framed(
        commands,
        skins,
        parent,
        sheet::styled(
            "bestiary.traits.area",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_shrink: 1.,
                min_height: px(0.),
                ..default()
            },
        ),
    );
    let text = node(
        commands,
        area,
        sheet::styled(
            "bestiary.traits",
            Node {
                flex_grow: 1.,
                flex_shrink: 1.,
                min_width: px(0.),
                overflow: Overflow::scroll_y(),
                ..column(0.)
            },
        ),
    );
    commands
        .entity(text)
        .try_insert((ScrollArea, Pickable::default()));
    if traits.is_empty() {
        paragraph(commands, skins, text, "?");
    }
    for (line, hint) in traits {
        let line = paragraph(commands, skins, text, line);
        if let Some(hint) = hint {
            commands
                .entity(line)
                .try_insert((HoverText(hint.clone()), Pickable::default()));
        }
    }
    parts::scrollbar(commands, area, text);
}

fn loot(commands: &mut Commands, skins: &Skins, panel: Entity, detail: &Detail) {
    let area = framed(
        commands,
        skins,
        panel,
        sheet::styled(
            "bestiary.loot.area",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_shrink: 1.,
                min_height: px(0.),
                ..default()
            },
        ),
    );
    let list = node(
        commands,
        area,
        sheet::styled(
            "bestiary.loot",
            Node {
                flex_grow: 1.,
                flex_shrink: 1.,
                min_width: px(0.),
                overflow: Overflow::scroll_y(),
                ..column(0.)
            },
        ),
    );
    commands.entity(list).try_insert((
        ScrollArea,
        Pickable::default(),
        super::super::dialog::RememberScroll("bestiary_loot", u32::from(detail.race)),
    ));
    parts::scrollbar(commands, area, list);
    let names = [
        localized("Common", "Częste"),
        localized("Uncommon", "Niezbyt częste"),
        localized("Semi-Rare", "Dość rzadkie"),
        localized("Rare", "Rzadkie"),
        localized("Very Rare", "Bardzo rzadkie"),
    ];
    for (index, name) in names.into_iter().enumerate() {
        let group = node(
            commands,
            list,
            sheet::styled("bestiary.loot.group", row(0.)),
        );
        let caption = node(
            commands,
            group,
            sheet::styled(
                "bestiary.loot.rarity",
                Node {
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        label(commands, skins, caption, format!("{name}:"), GREY);
        let slots = node(
            commands,
            group,
            sheet::styled(
                "bestiary.loot.slots",
                Node {
                    flex_grow: 1.,
                    flex_wrap: FlexWrap::Wrap,
                    min_width: px(0.),
                    ..default()
                },
            ),
        );
        match detail.loot.get(index).and_then(Option::as_ref) {
            Some(items) => {
                for item in items {
                    drop_tile(commands, skins, slots, item);
                }
                // A row always shows its free places, too.
                if items.is_empty() {
                    let empty = parts::Tile {
                        picture: Picture::None,
                        ..default()
                    };
                    parts::tile(commands, skins, slots, empty);
                }
            }
            None => {
                parts::tile(commands, skins, slots, parts::Tile::default());
            }
        }
    }
}

fn drop_tile(commands: &mut Commands, skins: &Skins, slots: Entity, item: &LootItem) {
    let count = if item.counts.1 > 1 { "1+" } else { "1" };
    let hover = if item.counts.0 == item.counts.1 {
        format!("{} ({})", item.name, item.counts.0)
    } else {
        format!("{} ({}-{})", item.name, item.counts.0, item.counts.1)
    };
    let tile = parts::tile(commands, skins, slots, parts::Tile { hover, ..default() });
    commands.spawn((
        source::text(count, source::font(skins.font.clone(), true)),
        sheet::styled(
            "bestiary.loot.count",
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
        ),
        ZIndex(3),
        ChildOf(tile),
    ));
    if let Some(definition) = item.definition {
        commands
            .entity(tile)
            .try_insert((
                LootTile(definition),
                crate::bevy_shell::ui::window_layout::ContentMenu,
            ))
            .observe(open_menu);
    }
}

fn contains(loot: &quick_loot::Panel, mode: QuickLootFilterMode, definition: u32) -> bool {
    match mode {
        QuickLootFilterMode::Skip => loot.skipped.contains(&definition),
        QuickLootFilterMode::Accept => loot.accepted.contains(&definition),
    }
}

/// The entries for an item: one while the kind of list in use is known, else one for each kind.
fn entries(loot: &quick_loot::Panel, definition: u32) -> Vec<(String, quick_loot::Action)> {
    use QuickLootFilterMode::{Accept, Skip};
    let modes = loot
        .active_filter_mode
        .map_or_else(|| vec![Skip, Accept], |mode| vec![mode]);
    let several = modes.len() > 1;
    modes
        .into_iter()
        .map(|mode| {
            let remove = contains(loot, mode, definition);
            let caption = if remove {
                localized("Remove from Loot List", "Usuń z listy łupów")
            } else {
                localized("Add to Loot List", "Dodaj do listy łupów")
            };
            let list = match mode {
                Skip => localized("skipped loot", "pomijane łupy"),
                Accept => localized("accepted loot", "zbierane łupy"),
            };
            let action = if remove {
                quick_loot::Action::Remove { mode, definition }
            } else {
                quick_loot::Action::Add { mode, definition }
            };
            let caption = if several {
                format!("{caption} ({list})")
            } else {
                caption.into()
            };
            (caption, action)
        })
        .collect()
}

/// The layer of the open menu, removed by a choice or a click beside it.
#[derive(Component)]
struct MenuLayer(Entity);

#[allow(clippy::too_many_arguments)] // The menu needs the owner, the fence, its skins and scale.
fn open_menu(
    mut event: On<PointerClick>,
    tiles: Query<&LootTile>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Ok(LootTile(definition)) = tiles.get(event.entity) else {
        return;
    };
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| guard.allows(event.entity) && state.generation == owner.generation())
    else {
        return;
    };
    event.propagate(false);
    let loot = play.link.discovery_panel().loot;
    let rows = entries(&loot, *definition);
    let items: Vec<_> = rows
        .iter()
        .map(|(caption, _)| popup::Item::entry(caption))
        .collect();
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: None,
        unchecked: None,
    };
    let (menu, layer) = context_menu::spawn(
        &mut commands,
        &look,
        event.pointer.location().position,
        scale.as_deref(),
        &items,
    );
    if let Some(shell) = state.shell {
        // The menu goes with the window.
        commands.entity(layer).try_insert(ChildOf(shell.root));
        state.menu = Some(layer);
    }
    commands
        .entity(menu.scrim)
        .try_insert(MenuLayer(layer))
        .observe(dismiss);
    let busy = !loot.selected || loot.pending.is_some();
    for (entry, (_, action)) in menu.entries.into_iter().zip(rows) {
        commands
            .entity(entry)
            .try_insert((MenuLayer(layer), Does(Act::Loot(action))))
            .observe(activate)
            .observe(chosen);
        if busy {
            commands.entity(entry).try_insert(InteractionDisabled);
        }
    }
}

fn dismiss(event: On<PointerClick>, layers: Query<&MenuLayer>, mut commands: Commands) {
    if let Ok(MenuLayer(layer)) = layers.get(event.entity) {
        commands.entity(*layer).try_despawn();
    }
}

fn chosen(event: On<Activate>, layers: Query<&MenuLayer>, mut commands: Commands) {
    if let Ok(MenuLayer(layer)) = layers.get(event.entity) {
        commands.entity(*layer).try_despawn();
    }
}
