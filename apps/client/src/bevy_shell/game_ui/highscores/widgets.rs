use super::*;
use crate::bevy_shell::local_art::{Art, controls::Sign};
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
/// The arrow of a page button; the pictures point to the left.
fn page_sign(kind: Kind) -> Option<Sign> {
    let step = matches!(kind, Kind::Previous | Kind::Next);
    let mirrored = match kind {
        Kind::First | Kind::Previous => false,
        Kind::Next | Kind::Last => true,
        _ => return None,
    };
    Some(if step {
        Sign {
            disabled: Some(Art::new("images/icon-arrow-disabled.png", 6, 9)),
            mirrored,
            ..Sign::new("images/icon-arrow.png", 6, 9)
        }
    } else {
        Sign {
            disabled: Some(Art::new("images/icon-arrowskip-disabled.png", 13, 9)),
            mirrored,
            ..Sign::new("images/icon-arrowskip.png", 13, 9)
        }
    })
}
pub(super) fn frame(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let frame = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::HIGHSCORES[0]),
                height: px(super::super::otui::HIGHSCORES[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(36.),
                    bottom: px(14.),
                    left: px(16.),
                    right: px(16.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(frame);
    source::dialog_caption(
        commands,
        frame,
        local("Highscores", "Ranking"),
        skin.font.clone(),
    );
    frame
}
#[allow(clippy::too_many_arguments)] // The session catalogue accompanies the retained panel.
pub(super) fn body(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    action: Action,
    panel: &HighscoresPanel,
    chosen: &HighscoresPanel,
    worlds: &[(oteryn_client_runtime::highscores::wire::WorldId, String)],
    protection: Option<Protection>,
    now: i64,
    offset: f32,
) -> Entity {
    let root = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(4.),
            ..default()
        })
        .id();
    commands.entity(frame).add_child(root);
    let group = commands
        .spawn((
            ChildOf(root),
            Node {
                width: percent(100.),
                height: px(125.),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                flex_shrink: 0.,
                padding: UiRect::axes(px(13.), px(0.)),
                border: px(2.).all(),
                ..default()
            },
            BorderColor {
                left: Color::srgb_u8(91, 91, 91),
                top: Color::srgb_u8(91, 91, 91),
                right: Color::srgb_u8(27, 27, 27),
                bottom: Color::srgb_u8(27, 27, 27),
            },
        ))
        .id();
    let heading = label(
        commands,
        skin,
        group,
        local("Highscores Filter", "Filtry rankingu"),
    );
    commands.entity(heading).try_insert((
        TextLayout::justify(Justify::Center),
        TextColor(Color::srgb_u8(191, 191, 191)),
        BackgroundColor(Color::srgba_u8(0, 0, 0, 64)),
        Node {
            width: percent(100.),
            height: px(14.),
            flex_shrink: 0.,
            ..default()
        },
    ));
    let top = filter_row(commands, group);
    field_label(commands, skin, top, local("Game World:", "Świat:"), 82.);
    dropdown::selector(
        commands,
        skin,
        top,
        action,
        chosen,
        dropdown::Filter::World,
        &model::world_label(chosen.world, worlds),
    );
    field_label(commands, skin, top, "BattlEye:", 74.);
    dropdown::selector(
        commands,
        skin,
        top,
        action,
        chosen,
        dropdown::Filter::Protection,
        if panel.battleye.is_empty() {
            "—"
        } else {
            dropdown::status_text(protection)
        },
    );
    let filters = filter_row(commands, group);
    let categories = oteryn_client_ui::highscores_loyalty::categories(panel.loyalty_selected);
    let category_label = |category| {
        categories
            .iter()
            .find_map(|&(id, label)| (id == category).then_some(label))
    };
    let category = category_label(chosen.category).unwrap_or("Unavailable");
    let vocation = oteryn_client_ui::highscores::VOCATIONS
        .get(chosen.vocation as usize)
        .copied()
        .unwrap_or("Unavailable");
    field_label(
        commands,
        skin,
        filters,
        local("Vocation:", "Profesja:"),
        82.,
    );
    dropdown::selector(
        commands,
        skin,
        filters,
        action,
        chosen,
        dropdown::Filter::Vocation,
        term(vocation),
    );
    field_label(
        commands,
        skin,
        filters,
        local("Category:", "Kategoria:"),
        74.,
    );
    dropdown::selector(
        commands,
        skin,
        filters,
        action,
        chosen,
        dropdown::Filter::Category,
        term(category),
    );
    let types = filter_row(commands, group);
    field_label(
        commands,
        skin,
        types,
        local("World Type:", "Typ świata:"),
        82.,
    );
    let choices = commands
        .spawn((
            ChildOf(types),
            ScrollArea,
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                max_height: px(46.),
                overflow: Overflow::scroll_y(),
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(1.),
                row_gap: px(1.),
                ..default()
            },
        ))
        .id();
    let submit = button(
        commands,
        skin,
        types,
        action,
        Kind::Submit,
        local("Submit", "Szukaj"),
        70.,
        request_action(chosen, Kind::Submit).is_some(),
    );
    commands.entity(submit).try_insert(Node {
        width: px(70.),
        height: px(20.),
        margin: UiRect::top(px(21.)),
        flex_shrink: 0.,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    });
    if panel.catalogue_selected {
        use oteryn_client_runtime::highscores::catalogue::WorldType;
        for kind in std::iter::once(None).chain(
            WorldType::ALL
                .into_iter()
                .filter(|kind| {
                    panel
                        .catalogue
                        .iter()
                        .any(|entry| entry.world_type == *kind)
                })
                .map(Some),
        ) {
            let choice = button(
                commands,
                skin,
                choices,
                action,
                Kind::WorldType(kind),
                kind.map_or(
                    local("All World types", "Wszystkie typy światów"),
                    |kind| term(kind.label()),
                ),
                150.,
                panel.catalogue_loaded,
            );
            let selected = chosen.world_type == kind;
            if selected {
                commands.entity(choice).try_insert(bevy::ui::Checked);
            }
            // Keep the existing Activate binding: world types are exclusive.
            commands.entity(choice).try_insert(Node {
                width: px(150.),
                height: px(20.),
                padding: UiRect::left(px(21.)),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            });
            commands.spawn((
                ChildOf(choice),
                Pickable::IGNORE,
                crate::bevy_shell::local_art::controls::RadioMark,
                ImageNode::new(if selected {
                    skin.checked.clone()
                } else {
                    skin.unchecked.clone()
                }),
                Node {
                    position_type: PositionType::Absolute,
                    top: px(4.),
                    left: px(4.),
                    width: px(12.),
                    height: px(12.),
                    ..default()
                },
            ));
        }
    }
    if !panel.catalogue_selected {
        label(
            commands,
            skin,
            choices,
            local(
                "World type unavailable for this session. Named worlds come from your character list.",
                "Typ świata niedostępny. Lista światów pochodzi z Twoich postaci.",
            ),
        );
    }
    let results = commands
        .spawn((Node {
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            flex_grow: 1.,
            min_height: px(0.),
            flex_basis: px(0.),
            ..default()
        },))
        .id();
    commands.entity(root).add_child(results);
    table_heading(commands, skin.font.clone(), results);
    let scroll = commands
        .spawn((
            ScrollArea,
            ResultTable,
            ScrollPosition(Vec2::new(0., offset)),
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                border: px(1.).all(),
                ..default()
            },
            BorderColor::all(Color::BLACK),
        ))
        .id();
    commands.entity(results).add_child(scroll);
    table_body(commands, skin.font.clone(), scroll, panel, worlds);
    if !panel.selected {
        label(
            commands,
            skin,
            results,
            local(
                "Highscores unavailable in this session",
                "Ranking jest niedostępny w tej sesji",
            ),
        );
    }
    if panel.pending {
        label(commands, skin, results, local("Loading…", "Wczytywanie…"));
    }
    if let Some(reply) = &panel.reply {
        if reply.rows.is_empty() {
            label(
                commands,
                skin,
                results,
                local("No rankings on this page", "Brak wyników na tej stronie"),
            );
        }
        if let Some(own) = &reply.own_row {
            let value_label = term(category_label(reply.category).unwrap_or("Value"));
            let vocation = term(&own.vocation);
            let summary = format!(
                "{}: {} — {} | {vocation} | {} {} | {value_label}: {}",
                local("Your rank", "Twoja pozycja"),
                own.rank,
                own.name,
                local("level", "poziom"),
                own.level,
                super::super::hud::grouped(own.value)
            );
            let own = label(commands, skin, results, &summary);
            commands
                .entity(own)
                .try_insert(TextColor(Color::srgb_u8(145, 219, 145)));
        } else if let Some(message) = oteryn_client_ui::highscores::missing_own_rank_text(panel) {
            label(commands, skin, results, term(message));
        }
    }
    if let Some(feedback) = panel.feedback.as_deref() {
        label(commands, skin, results, term(feedback));
    }
    let paging = commands
        .spawn((
            ChildOf(root),
            Node {
                width: percent(100.),
                margin: UiRect {
                    top: px(8.),
                    bottom: px(5.),
                    ..default()
                },
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                height: px(20.),
                ..default()
            },
        ))
        .id();
    let left = commands
        .spawn((
            ChildOf(paging),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                column_gap: px(2.),
                justify_content: JustifyContent::FlexEnd,
                ..default()
            },
        ))
        .id();
    button(
        commands,
        skin,
        left,
        action,
        Kind::Own,
        local("Own rank", "Moja pozycja"),
        100.,
        request_action(panel, Kind::Own).is_some(),
    );
    for (kind, caption) in [(Kind::First, "|<"), (Kind::Previous, "<")] {
        button(
            commands,
            skin,
            left,
            action,
            kind,
            caption,
            18.,
            request_action(panel, kind).is_some(),
        );
    }
    // The protocol reports has_more but no total page count.
    let page = panel.reply.as_ref().map_or_else(
        || "—".to_owned(),
        |reply| format!("{} {}", local("Page", "Strona"), reply.page),
    );
    let page = label(commands, skin, paging, &page);
    commands.entity(page).try_insert((
        TextLayout::justify(Justify::Center),
        Node {
            width: px(90.),
            flex_shrink: 0.,
            ..default()
        },
    ));
    let right = commands
        .spawn((
            ChildOf(paging),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                column_gap: px(2.),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    for (kind, caption) in [(Kind::Next, ">"), (Kind::Last, ">|")] {
        button(
            commands,
            skin,
            right,
            action,
            kind,
            caption,
            18.,
            request_action(panel, kind).is_some(),
        );
    }
    let updated = label(commands, skin, right, &updated_text(panel, now));
    commands.entity(updated).try_insert((
        Updated,
        TextColor(Color::srgb_u8(191, 191, 191)),
        Node {
            margin: UiRect::left(px(7.)),
            min_width: px(0.),
            ..default()
        },
    ));
    commands.spawn((
        ChildOf(root),
        Node {
            width: percent(100.),
            height: px(2.),
            margin: UiRect::bottom(px(4.)),
            border: UiRect::bottom(px(1.)),
            flex_shrink: 0.,
            ..default()
        },
        BackgroundColor(Color::srgb_u8(32, 32, 32)),
        BorderColor::all(Color::srgb_u8(105, 105, 105)),
        crate::bevy_shell::local_art::skin::Dress::Groove,
    ));
    let footer = commands
        .spawn((
            ChildOf(root),
            Node {
                width: percent(100.),
                justify_content: JustifyContent::FlexEnd,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    button(
        commands,
        skin,
        footer,
        action,
        Kind::Close,
        local("Close", "Zamknij"),
        60.,
        true,
    );
    root
}
#[cfg(test)]
pub(super) fn table(
    commands: &mut Commands,
    font: Handle<Font>,
    parent: Entity,
    panel: &HighscoresPanel,
    worlds: &[(oteryn_client_runtime::highscores::wire::WorldId, String)],
) {
    table_heading(commands, font.clone(), parent);
    table_body(commands, font, parent, panel, worlds);
}
const ROW_HEIGHT: f32 = 16.;
/// The server may publish tied ranks, so use the actual row index, not rank modulo page size.
pub(super) fn result_offset(panel: &HighscoresPanel, reveal_own: bool) -> f32 {
    if !reveal_own {
        return 0.;
    }
    let Some(reply) = panel.reply.as_ref() else {
        return 0.;
    };
    let Some(own) = reply.own_row.as_ref() else {
        return 0.;
    };
    reply
        .rows
        .iter()
        .position(|row| row.rank == own.rank && row.name == own.name)
        .map_or(0., |index| index.saturating_sub(2) as f32 * ROW_HEIGHT)
}

fn table_heading(commands: &mut Commands, font: Handle<Font>, parent: Entity) {
    cells(
        commands,
        font,
        parent,
        (if polish() {
            ["Poz.", "Postać", "Profesja", "Świat", "Poziom", "Punkty"]
        } else {
            [
                "Rank",
                "Character",
                "Vocation",
                "Game World",
                "Level",
                "Points",
            ]
            .map(oteryn_client_ui::localization::tr)
        })
        .map(String::from),
        Color::srgba_u8(223, 223, 223, 170),
        Color::srgba_u8(45, 45, 45, 74),
        20.,
    );
}
fn table_body(
    commands: &mut Commands,
    font: Handle<Font>,
    parent: Entity,
    panel: &HighscoresPanel,
    worlds: &[(oteryn_client_runtime::highscores::wire::WorldId, String)],
) {
    for row in table_rows(panel, worlds) {
        cells(
            commands,
            font.clone(),
            parent,
            row.cells,
            row.color,
            row.background,
            ROW_HEIGHT,
        );
    }
}
pub(super) const COLUMNS: [f32; 6] = [44., 228., 116., 85., 50., 143.];

fn cells(
    commands: &mut Commands,
    font: Handle<Font>,
    parent: Entity,
    values: [String; 6],
    color: Color,
    background: Color,
    height: f32,
) {
    let row = commands
        .spawn((
            Node {
                width: percent(100.),
                height: px(height),
                align_items: AlignItems::Stretch,
                flex_shrink: 0.,
                ..default()
            },
            BackgroundColor(background),
        ))
        .id();
    commands.entity(parent).add_child(row);
    let heading = height != ROW_HEIGHT;
    for (i, (value, width)) in values.into_iter().zip(COLUMNS).enumerate() {
        let cell = commands
            .spawn(source::text(value, ranking_font(font.clone())))
            .try_insert((
                TextColor(color),
                BorderColor {
                    left: Color::srgb_u8(105, 105, 105),
                    top: Color::srgb_u8(105, 105, 105),
                    right: Color::srgb_u8(35, 35, 35),
                    bottom: Color::srgb_u8(35, 35, 35),
                },
                TextLayout::justify(if i == 5 {
                    Justify::Right
                } else if i <= 1 {
                    Justify::Left
                } else {
                    Justify::Center
                }),
                Node {
                    width: percent(width * 100. / 666.),
                    min_width: px(0.),
                    border: if heading {
                        px(1.).all()
                    } else {
                        UiRect::right(px(if i == 5 { 0. } else { 1. }))
                    },
                    overflow: Overflow::clip(),
                    padding: UiRect::axes(
                        px(if matches!(i, 0 | 1 | 5) { 4. } else { 0. }),
                        px(if heading { 2. } else { 1. }),
                    ),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        commands.entity(row).add_child(cell);
    }
}
fn filter_row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                width: percent(100.),
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id()
}

fn field_label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str, width: f32) {
    let label = label(commands, skin, parent, text);
    commands.entity(label).try_insert((
        TextColor(Color::srgb_u8(191, 191, 191)),
        Node {
            width: px(width),
            padding: UiRect::left(px(if width == 74. { 12. } else { 0. })),
            min_width: px(0.),
            ..default()
        },
    ));
}

fn ranking_font(font: Handle<Font>) -> TextFont {
    TextFont {
        font_size: bevy::text::FontSize::Px(11.),
        font_smoothing: bevy::text::FontSmoothing::AntiAliased,
        ..source::font(font, false)
    }
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) -> Entity {
    let entity = commands
        .spawn(source::text(value, ranking_font(skin.font.clone())))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
#[allow(clippy::too_many_arguments)] // The widget needs the same action binding and enabled state as its caption.
pub(super) fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    action: Action,
    kind: Kind,
    caption: &str,
    width: f32,
    enabled: bool,
) -> Entity {
    let entity = commands
        .spawn(source::button(skin.buttons.clone(), width))
        .id();
    if enabled {
        commands
            .entity(entity)
            .try_insert(Action { kind, ..action })
            .observe(activate);
    } else {
        commands
            .entity(entity)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    let text = commands
        .spawn(source::button_caption(caption, skin.font.clone()))
        .try_insert((
            TextFont {
                font_size: bevy::text::FontSize::Px(10.),
                ..ranking_font(skin.font.clone())
            },
            Node {
                max_width: px((width
                    - match kind {
                        Kind::Menu(_) => 28.,
                        Kind::WorldType(_) => 23.,
                        _ => 3.,
                    })
                .max(0.)),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
    if let Some(sign) = page_sign(kind) {
        commands.entity(entity).try_insert(sign);
    }
    entity
}

pub(super) fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
pub(super) fn local(en: &'static str, pl: &'static str) -> &'static str {
    if polish() {
        pl
    } else {
        oteryn_client_ui::localization::tr(en)
    }
}
pub(super) fn term(s: &str) -> &str {
    if !polish() {
        let term = match s {
            "knight" => "Knight",
            "paladin" => "Paladin",
            "sorcerer" => "Sorcerer",
            "druid" => "Druid",
            "monk" => "Monk",
            "none" => "None",
            "elite_knight" | "elite knight" => "Elite Knight",
            "royal_paladin" | "royal paladin" => "Royal Paladin",
            "master_sorcerer" | "master sorcerer" => "Master Sorcerer",
            "elder_druid" | "elder druid" => "Elder Druid",
            "exalted_monk" | "exalted monk" => "Exalted Monk",
            _ => {
                let key = oteryn_client_ui::highscores::CATEGORIES
                    .into_iter()
                    .chain(oteryn_client_ui::highscores::VOCATIONS)
                    .chain(["Loyalty points", "Unavailable"])
                    .find(|key| *key == s);
                return key.map_or(s, |key| oteryn_client_ui::localization::tr(key));
            }
        };
        return if oteryn_client_ui::localization::current()
            == oteryn_client_ui::localization::Language::En
        {
            term
        } else {
            oteryn_client_ui::localization::tr(term)
        };
    }
    match s {
        "The server is busy. Try again shortly." => {
            "Serwer jest zajęty. Spróbuj ponownie za chwilę."
        }
        "This action is temporarily unavailable." => "Ta czynność jest chwilowo niedostępna.",
        " · BattlEye status unpublished" => " · brak danych o ochronie BattlEye",
        " · BattlEye unprotected" => " · bez ochrony BattlEye",
        " · BattlEye protected" => " · ochrona BattlEye",
        " · BattlEye protected since launch" => " · ochrona BattlEye od uruchomienia",
        "All" | "All Vocations" => "Wszystkie",
        "knight" | "Knight" | "Knights" => "Rycerz",
        "paladin" | "Paladin" | "Paladins" => "Paladyn",
        "sorcerer" | "Sorcerer" | "Sorcerers" => "Czarodziej",
        "druid" | "Druid" | "Druids" => "Druid",
        "monk" | "Monk" | "Monks" => "Mnich",
        "Experience" | "Experience Points" => "Doświadczenie",
        "Magic level" | "Magic Level" => "Poziom magii",
        "Sword" | "Sword Fighting" => "Miecz",
        "Axe" | "Axe Fighting" => "Topór",
        "Club" | "Club Fighting" => "Broń obuchowa",
        "Distance" | "Distance Fighting" => "Walka dystansowa",
        "Fist" | "Fist Fighting" => "Walka wręcz",
        "Fishing" => "Wędkarstwo",
        "Shielding" => "Obrona",
        "Achievement points" | "Achievement Points" => "Osiągnięcia",
        "Unavailable" => "Niedostępne",
        "none" | "None" | "No Vocation" => "Bez profesji",
        "elite_knight" | "elite knight" | "Elite Knight" => "Elitarny rycerz",
        "royal_paladin" | "royal paladin" | "Royal Paladin" => "Królewski paladyn",
        "master_sorcerer" | "master sorcerer" | "Master Sorcerer" => "Mistrz magii",
        "elder_druid" | "elder druid" | "Elder Druid" => "Starszy druid",
        "exalted_monk" | "exalted monk" | "Exalted Monk" => "Wzniosły mnich",
        "Hardcore PvP" => "Bezwzględne PvP",
        "Retro Hardcore PvP" => "Retro bezwzględne PvP",
        "Optional PvP" => "Opcjonalne PvP",
        "Open PvP" => "Otwarte PvP",
        "Retro Open PvP" => "Retro otwarte PvP",
        "Charm points" => "Punkty uroków",
        "Boss points" => "Punkty bossów",
        "Tibiadrome lifetime" => "Tibiadrom ogółem",
        "Phosphorus Record" => "Rekord fosforu",
        "Tibiadrome current rotation" => "Tibiadrom – bieżąca rotacja",
        "Loyalty" | "Loyalty points" => "Punkty lojalności",
        "Value" => "Wartość",
        "Your character is not ranked in this list" => "Twojej postaci nie ma w tym rankingu.",
        "Your account is not ranked in this list" => "Twojego konta nie ma w tym rankingu.",
        "Choose a World matching the selected World type" => {
            "Wybierz świat pasujący do wybranego typu."
        }
        "Your rank is outside the published top 1000; your rank remains shown below" => {
            "Twoja pozycja jest poza pierwszym tysiącem. Znajdziesz ją poniżej."
        }
        "Your character is not in this World's selected list" => {
            "Twojej postaci nie ma w wybranym rankingu tego świata."
        }
        "The server refused the World catalogue request" => {
            "Serwer odrzucił prośbę o listę światów."
        }
        "The server returned an invalid World catalogue" => {
            "Serwer zwrócił nieprawidłową listę światów."
        }
        "The previous highscores result expired. Refresh to request another page." => {
            "Wyniki wygasły. Odśwież ranking, aby przejść na kolejną stronę."
        }
        "The server refused the highscores query." => "Serwer odrzucił zapytanie o ranking.",
        "The server returned invalid highscores" => "Serwer zwrócił nieprawidłowe wyniki.",
        "The highscores snapshot expired. The list restarts at page 1." => {
            "Wyniki wygasły. Ranking wraca na pierwszą stronę."
        }
        "The server does not offer Loyalty highscores." => {
            "Ten serwer nie udostępnia rankingu lojalności."
        }
        "The server does not offer this highscores category." => {
            "Ten serwer nie udostępnia tej kategorii rankingu."
        }
        "The highscores snapshot expired. Refresh to start again." => {
            "Wyniki wygasły. Odśwież ranking."
        }
        "The highscores reply is too large. Narrow your filters and retry." => {
            "Zbyt wiele wyników. Zawęź filtry i spróbuj ponownie."
        }
        _ => s,
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

    #[test]
    fn page_buttons_show_the_arrow_of_their_state() -> TestResult {
        let skip = page_sign(Kind::Last).ok_or("no sign")?;
        let step = page_sign(Kind::Previous).ok_or("no sign")?;
        assert!(skip.mirrored && !step.mirrored);
        assert_eq!(page_sign(Kind::Own), None);
        let off = step.disabled.ok_or("no disabled picture")?;
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                for art in [skip.picture, step.picture, off] {
                    write(folder.path(), art)?;
                }
            }
            let (mut app, skins) = window_app(folder.path());
            let parent = app.world_mut().spawn(Node::default()).id();
            let action = Action {
                generation: 1,
                revision: 1,
                kind: Kind::Close,
            };
            let mut commands = app.world_mut().commands();
            let mut show = |kind, enabled| {
                button(
                    &mut commands,
                    &skins,
                    parent,
                    action,
                    kind,
                    "<",
                    18.,
                    enabled,
                )
            };
            let last = show(Kind::Last, true);
            let previous = show(Kind::Previous, false);
            app.world_mut().flush();
            app.update();
            app.update();
            let count = usize::from(present);
            assert_eq!(cells(&app, last, skip.picture).len(), count);
            assert_eq!(cells(&app, previous, off).len(), count);
            assert!(cells(&app, previous, step.picture).is_empty());
        }
        Ok(())
    }
}
