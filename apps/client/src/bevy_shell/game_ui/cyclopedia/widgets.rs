use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as localized;
use bevy::{
    input_focus::tab_navigation::TabGroup,
    ui::{Checked, InteractionDisabled},
    ui_widgets::ScrollArea,
};
use oteryn_client_runtime::cyclopedia_character::achievements::Completion;
use oteryn_client_ui::cyclopedia_character::Gallery;
use oteryn_client_ui::localization::{Language, current};
use oteryn_client_ui_bevy as source;
pub(super) struct Widgets {
    pub overlay: Entity,
    pub panel: Entity,
    pub content: Option<Entity>,
}
pub(super) fn build(commands: &mut Commands, skin: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("cyclopedia"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            Name::new("cyclopedia.window"),
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            // The tab grid takes its intrinsic height; the page below can shrink.
            crate::bevy_shell::ui::window_layout::window(
                "cyclopedia",
                Node {
                    max_width: percent(96.),
                    max_height: percent(94.),
                    padding: UiRect {
                        top: px(34.),
                        bottom: px(10.),
                        left: px(14.),
                        right: px(14.),
                    },
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    crate::bevy_shell::game_ui::cyclopedia_navigation::skin_window(commands, panel);
    source::dialog_caption(commands, panel, "Cyclopedia", skin.font.clone());
    Widgets {
        overlay,
        panel,
        content: None,
    }
}
/// One remembered row offset per tab and page.
fn rows_key(tab: Tab, panel: &CyclopediaCharacterPanel) -> u32 {
    let page = match tab {
        Tab::Items => panel.items.page.as_ref().map_or(0, |p| u32::from(p.offset)),
        Tab::Character(CharacterTab::Appearances) | Tab::Familiars => {
            (panel.gallery.page.as_ref()).map_or(0, |p| u32::from(p.offset))
        }
        Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills) => {
            panel.displayed_offset.map_or(0, u32::from)
        }
        Tab::Character(CharacterTab::Achievements) => (panel.achievements.page.as_ref())
            .map_or(panel.achievements.catalog.page as u32, |p| p.page),
        _ => 0,
    };
    let tab = (Tab::ALL.iter().position(|t| *t == tab)).map_or(0, |index| index as u32 + 1);
    (tab << 20) | (page & 0xf_ffff)
}

pub(super) fn holdings_editor(commands: &mut Commands, skin: &Skins, search: &str) -> Entity {
    let mut text = bevy::text::EditableText::new(search);
    text.max_characters =
        Some(oteryn_client_runtime::cyclopedia_character::items::filtered::MAX_SEARCH_BYTES);
    commands
        .spawn((
            HoldingsSearch,
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            Node {
                width: px(240.),
                min_height: px(24.),
                ..default()
            },
        ))
        .id()
}

// Keep all 14 tabs and the optional kill credits visible in three rows.
// The page heading retains the full label.
fn tab_caption(tab: Tab) -> &'static str {
    match tab {
        Tab::General => localized("General", "Ogólne"),
        Tab::Character(CharacterTab::Misc) => localized("Miscellaneous", "Pozostałe"),
        Tab::Character(CharacterTab::RecentPvpKills) => localized("PvP kills", "Zabójstwa PvP"),
        Tab::Character(CharacterTab::Appearances) => localized("Appearances", "Wyglądy"),
        Tab::Character(CharacterTab::StoreSummary) => localized("Store", "Sklep"),
        Tab::Character(CharacterTab::Inspection) => localized("Profile", "Profil"),
        Tab::Items => localized("Items", "Przedmioty"),
        Tab::KillCredits => localized("Kill credits", "Punkty za zabójstwa"),
        Tab::Familiars => localized("Familiars", "Chowańce"),
        _ => tab.label(),
    }
}

fn gallery_caption(name: &str) -> String {
    if current() != Language::Pl {
        return format!("Source: {name}");
    }
    let source = match name {
        "All" => "wszystkie",
        "Starter" => "początkowe",
        "Quest" => "zadanie",
        "Store" => "sklep",
        "Taming" => "oswajanie",
        "Item" => "przedmiot",
        "Task Board" => "tablica zadań",
        other => other,
    };
    format!("Źródło: {source}")
}

pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    (tab, grid): (Tab, bool),
    panel: &CyclopediaCharacterPanel,
    holdings_editor: Option<(
        Entity,
        Option<oteryn_client_runtime::cyclopedia_character::items::Location>,
    )>,
) -> Entity {
    let content = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(6.),
            ..default()
        })
        .id();
    commands.entity(parent).add_child(content);
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(
        commands,
        skin,
        content,
        control.generation,
        Subject::Character,
    );
    let tabs = commands
        .spawn((
            Name::new("cyclopedia.tabs"),
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("cyclopedia", 1),
            Node {
                display: Display::Grid,
                grid_template_columns: vec![RepeatedGridTrack::flex(5, 1.)],
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(4.),
                row_gap: px(3.),
                overflow: Overflow::scroll_x(),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(tabs);
    let page = commands
        .spawn((
            Name::new("cyclopedia.page"),
            Node {
                width: percent(100.),
                height: px(420.),
                // The page takes what the user gives the window and scrolls below.
                flex_grow: 1.,
                flex_shrink: 1.,
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(page);
    let (body, content) = (content, page);
    let credits = panel.kill_credits.selected.then_some(Tab::KillCredits);
    for choice in Tab::ALL.into_iter().chain(credits) {
        let button = sized_button(
            commands,
            skin,
            tabs,
            Control {
                kind: Kind::Tab(choice),
                ..control
            },
            tab_caption(choice),
            !panel.selected,
            100.,
        );
        commands
            .entity(button)
            .try_insert(crate::bevy_shell::ui::window_layout::Scaled {
                height: Some(20.),
                ..default()
            });
        commands.queue(move |world: &mut World| {
            if let Some(mut node) = world.get_mut::<Node>(button) {
                node.width = percent(100.);
                node.min_width = px(0.);
            }
        });
        if choice == tab {
            commands.entity(button).try_insert(Checked);
        }
    }
    if tab == Tab::Titles {
        commands
            .entity(content)
            .try_insert(super::super::feature_forms::TitlesHost);
        button(commands, skin, body, control, tr!("Close"), false);
        return body;
    }
    text(
        commands,
        skin,
        content,
        if panel.request_pending() {
            localized("Waiting for the server", "Oczekiwanie na serwer")
        } else if !panel.selected {
            localized(
                "Feature unavailable in this session",
                "Opcja niedostępna w tej sesji",
            )
        } else {
            tab.label()
        },
    );
    let feedback = if tab == Tab::Items {
        panel.items.refusal_message()
    } else if panel
        .feedback_tab
        .is_none_or(|owner| owner == tab.feedback_tab())
    {
        panel.feedback
    } else {
        None
    };
    if let Some(feedback) = feedback {
        text(commands, skin, content, feedback);
    }
    if tab == Tab::Character(CharacterTab::Achievements) {
        if let Some(completion) = panel.achievement_completion {
            achievement_controls(commands, skin, content, control, panel, completion);
        }
        let achievements = &panel.achievements;
        let page_limit_reached = panel.achievement_completion.is_none()
            && !panel.request_pending()
            && achievements.has_next()
            && achievements
                .page
                .as_ref()
                .is_some_and(|page| page.page == u32::from(u8::MAX));
        if let Some(error) = achievements.error.or_else(|| {
            page_limit_reached.then_some(oteryn_client_ui::tr!(
                "The achievement list exceeded its page limit"
            ))
        }) {
            text(commands, skin, content, error);
        }
    }
    if tab == Tab::General {
        button(
            commands,
            skin,
            content,
            Control {
                kind: Kind::XpBoost,
                ..control
            },
            localized("XP boost shop", "Sklep z premiami PD"),
            !panel.selected,
        );
    }
    let shortcut = match tab {
        Tab::General => Some((
            Kind::Wheel,
            localized("Wheel of Destiny", "Koło Przeznaczenia"),
        )),
        Tab::Character(CharacterTab::Defence | CharacterTab::Offence) => {
            Some((Kind::Blessings, localized("Blessings", "Błogosławieństwa")))
        }
        Tab::Items => Some((
            Kind::HoldingsLayout,
            if grid {
                localized("List view", "Widok listy")
            } else {
                localized("Grid view", "Widok siatki")
            },
        )),
        _ => None,
    };
    if let Some((kind, label)) = shortcut {
        button(
            commands,
            skin,
            content,
            Control { kind, ..control },
            label,
            !panel.selected,
        );
    }
    if tab == Tab::Character(CharacterTab::Offence) {
        button(
            commands,
            skin,
            content,
            Control {
                kind: Kind::SpellModifiers,
                ..control
            },
            localized("Spell modifiers", "Modyfikatory zaklęć"),
            !panel.selected,
        );
    }
    if tab == Tab::Items {
        use oteryn_client_runtime::cyclopedia_character::items::Location;
        let filters = commands
            .spawn(Node {
                width: percent(100.),
                column_gap: px(4.),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            })
            .id();
        commands.entity(content).add_child(filters);
        if let Some((search, _)) = holdings_editor {
            if !panel.holdings_selected || panel.target.is_some() {
                commands.entity(search).try_insert(InteractionDisabled);
            } else {
                commands.entity(search).remove::<InteractionDisabled>();
            }
            commands.entity(filters).add_child(search);
        }
        button(
            commands,
            skin,
            filters,
            Control {
                kind: Kind::HoldingsFilter,
                ..control
            },
            localized("Search holdings", "Szukaj przedmiotów"),
            !panel.holdings_selected || panel.target.is_some(),
        );
        for (location, label) in [
            (None, localized("All locations", "Wszystkie miejsca")),
            (
                Some(Location::Inventory),
                localized("Inventory", "Ekwipunek"),
            ),
            (Some(Location::Depot), localized("Depot", "Depozyt")),
            (Some(Location::Stash), localized("Stash", "Schowek")),
            (
                Some(Location::Inbox),
                localized("Inbox", "Skrzynka odbiorcza"),
            ),
            (
                Some(Location::StoreInbox),
                localized("Store Inbox", "Skrzynka sklepu"),
            ),
        ] {
            let choice = button(
                commands,
                skin,
                filters,
                Control {
                    kind: Kind::HoldingsLocation(location),
                    ..control
                },
                label,
                !panel.holdings_selected || panel.target.is_some(),
            );
            if holdings_editor.and_then(|(_, selected)| selected) == location {
                commands.entity(choice).try_insert(Checked);
            }
        }
        if let Some(page) = &panel.items.page {
            text(commands, skin, content, {
                let number = usize::from(page.offset) / 24 + 1;
                let count = usize::from(page.total).div_ceil(24).max(1);
                if current() == Language::Pl {
                    format!(
                        "Strona {number} z {count} — pasujące przedmioty: {}",
                        page.total
                    )
                } else {
                    format!(
                        "Page {number} of {count} — {} matching holdings",
                        page.total
                    )
                }
            });
        }
    }
    if tab == Tab::Badges && panel.badges.is_some() {
        badge_filters(commands, skin, content, control, panel);
    }
    let rows = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("cyclopedia", rows_key(tab, panel)),
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                padding: UiRect::all(px(6.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                overflow: Overflow::scroll(),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(rows);
    if matches!(
        tab,
        Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills)
    ) {
        text(
            commands,
            skin,
            rows,
            oteryn_client_ui::cyclopedia_death_details::history_columns(
                panel.extensions.death_details && tab == Tab::Character(CharacterTab::RecentDeaths),
            ),
        );
    }
    if matches!(
        tab,
        Tab::Familiars | Tab::Character(CharacterTab::Appearances)
    ) {
        if !panel.gallery.owned_selected {
            text(
                commands,
                skin,
                rows,
                localized(
                    "Familiars are content catalogue entries, not account unlocks.",
                    "Katalog chowańców nie wskazuje, które odblokowano na koncie.",
                ),
            );
        } else if tab == Tab::Character(CharacterTab::Appearances) && panel.target.is_none() {
            let filters = commands
                .spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(4.),
                    row_gap: px(4.),
                    ..default()
                })
                .id();
            commands.entity(rows).add_child(filters);
            for (source, name) in Gallery::source_filters() {
                let choice = button(
                    commands,
                    skin,
                    filters,
                    Control {
                        kind: Kind::GallerySource(source),
                        ..control
                    },
                    &gallery_caption(name),
                    panel.gallery.page.is_none(),
                );
                if panel.gallery.outfit_source == source {
                    commands.entity(choice).try_insert(Checked);
                }
            }
        }
        if let Some(page) = &panel.gallery.page {
            text(
                commands,
                skin,
                rows,
                format!(
                    "{}: {}–{} {} {}.{}",
                    if panel.gallery.owned_selected {
                        localized("Owned appearances", "Posiadane wyglądy")
                    } else {
                        localized("Appearance catalogue", "Katalog wyglądów")
                    },
                    if page.total == 0 {
                        0
                    } else {
                        usize::from(page.offset) + 1
                    },
                    usize::from(page.offset) + page.entries.len(),
                    localized("of", "z"),
                    page.total,
                    if panel.gallery.owned_selected {
                        ""
                    } else {
                        localized(
                            " Familiar filtering applies to this page.",
                            " Filtr chowańców dotyczy tej strony.",
                        )
                    },
                ),
            );
        }
    }
    let gallery = rows::gallery_entries(tab, panel);
    let projected = rows::project(tab, panel);
    if projected.is_empty() {
        text(
            commands,
            skin,
            rows,
            if tab == Tab::Familiars && tab.can_page(true, panel) {
                localized(
                    "No confirmed familiars on this appearance page. Use Next to browse further pages.",
                    "Brak chowańców na tej stronie. Wybierz Dalej, aby zobaczyć kolejną.",
                )
            } else if tab == Tab::Familiars {
                localized(
                    "No confirmed familiars on this appearance page.",
                    "Brak chowańców na tej stronie.",
                )
            } else {
                localized("No confirmed rows", "Brak potwierdzonych danych")
            },
        );
    }
    let rows = if grid && tab == Tab::Items {
        let grid = commands
            .spawn((
                Name::new("cyclopedia.holdings"),
                Node {
                    display: Display::Grid,
                    grid_template_columns: vec![RepeatedGridTrack::flex(3, 1.)],
                    column_gap: px(6.),
                    row_gap: px(6.),
                    ..default()
                },
            ))
            .id();
        commands.entity(rows).add_child(grid);
        grid
    } else {
        rows
    };
    for (index, row) in projected.into_iter().enumerate() {
        let parent = if let Some(entry) = gallery.get(index) {
            let card = commands
                .spawn(Node {
                    column_gap: px(8.),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            let portrait = commands
                .spawn((
                    artwork::Portrait(entry.look_type),
                    Node {
                        width: px(96.),
                        height: px(96.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ))
                .id();
            commands.entity(card).add_child(portrait);
            commands.entity(rows).add_child(card);
            card
        } else {
            rows
        };
        text(commands, skin, parent, row);
    }
    if tab == Tab::Badges && panel.target.is_none() && panel.badge_visibility_known {
        let toggles = commands
            .spawn(Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(4.),
                row_gap: px(4.),
                flex_shrink: 0.,
                ..default()
            })
            .id();
        commands.entity(rows).add_child(toggles);
        for row in model_badges(panel) {
            let label = if panel.server_hidden_badges.contains(&row.id) {
                if current() == Language::Pl {
                    format!("Pokaż publicznie: {}", row.name)
                } else {
                    format!("Show {} publicly", row.name)
                }
            } else {
                if current() == Language::Pl {
                    format!("Ukryj: {}", row.name)
                } else {
                    format!("Hide {} publicly", row.name)
                }
            };
            button(
                commands,
                skin,
                toggles,
                Control {
                    kind: Kind::BadgeVisibility(row.id),
                    ..control
                },
                &label,
                !panel.selected,
            );
        }
    }
    let footer = commands
        .spawn(Node {
            column_gap: px(6.),
            row_gap: px(4.),
            flex_wrap: FlexWrap::Wrap,
            ..default()
        })
        .id();
    commands.entity(body).add_child(footer);
    for (kind, label) in [
        (Kind::Encyclopedia, tr!("Item encyclopedia")),
        (Kind::Refresh, tr!("Refresh")),
        (Kind::Previous, tr!("Previous")),
        (Kind::Next, tr!("Next")),
        (Kind::Close, tr!("Close")),
    ] {
        if tab == Tab::Character(CharacterTab::Achievements)
            && panel.achievement_completion.is_some()
            && matches!(kind, Kind::Previous | Kind::Next)
        {
            continue;
        }
        let disabled = !matches!(kind, Kind::Close | Kind::Encyclopedia)
            && (!panel.selected
                || (matches!(kind, Kind::Previous | Kind::Next)
                    && !tab.can_page(kind == Kind::Next, panel)));
        button(
            commands,
            skin,
            footer,
            Control { kind, ..control },
            label,
            disabled,
        );
    }
    body
}
pub(super) fn text(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    value: impl Into<String>,
) {
    let row = commands
        .spawn((
            source::text(value, source::font(skin.font.clone(), false)),
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(row);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    disabled: bool,
) -> Entity {
    sized_button(commands, skin, parent, control, label, disabled, 140.)
}
fn achievement_controls(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    completion: Completion,
) {
    let controls = commands
        .spawn(Node {
            column_gap: px(6.),
            row_gap: px(4.),
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(controls);
    for (mode, label) in [
        (Completion::All, tr!("All")),
        (Completion::Completed, tr!("Completed")),
        (Completion::Incomplete, tr!("Not Completed")),
    ] {
        let entity = plain_button(commands, skin, controls, label, !panel.selected, 140.);
        commands
            .entity(entity)
            .try_insert(AchievementControl {
                window: control,
                intent: Intent::AchievementPage {
                    completion: mode,
                    page: 0,
                },
            })
            .observe(activate_achievement);
        if mode == completion {
            commands.entity(entity).try_insert(Checked);
        }
    }
    if let Some(page) = &panel.achievements.page {
        text(
            commands,
            skin,
            controls,
            oteryn_client_ui::lfmt!("Page {}", page.page + 1),
        );
        let previous = page.page.checked_sub(1);
        let next = page.has_more.then_some(page.page + 1);
        for (label, page) in [(tr!("Previous"), previous), (tr!("Next"), next)] {
            let page = page.and_then(|page| u8::try_from(page).ok());
            let entity = plain_button(commands, skin, controls, label, page.is_none(), 140.);
            if let Some(page) = page {
                commands
                    .entity(entity)
                    .try_insert(AchievementControl {
                        window: control,
                        intent: Intent::AchievementPage { completion, page },
                    })
                    .observe(activate_achievement);
            }
        }
    }
}

#[derive(Component)]
struct AchievementControl {
    window: Control,
    intent: Intent,
}

fn activate_achievement(
    event: On<Activate>,
    controls: Query<&AchievementControl>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || control.window.generation != owner.generation()
        || control.window.serial != state.serial
        || owner.modal_active()
        || state.tab != Tab::Character(CharacterTab::Achievements)
        || state.tab != state.displayed_tab
    {
        return;
    }
    if let (Some(play), Some(displayed)) = (&owner.play, &state.snapshot)
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.cyclopedia_page_request(control.intent, displayed);
    }
}

fn sized_button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    disabled: bool,
    width: f32,
) -> Entity {
    let button = plain_button(commands, skin, parent, label, disabled, width);
    commands
        .entity(button)
        .try_insert(control)
        .observe(activate);
    button
}

fn plain_button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    label: &str,
    disabled: bool,
    width: f32,
) -> Entity {
    let button = commands
        .spawn(source::button(skin.buttons.clone(), width))
        .id();
    if disabled {
        commands.entity(button).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
    button
}
/// The player's own earned badges, the ones whose public visibility can change.
fn model_badges(
    panel: &CyclopediaCharacterPanel,
) -> Vec<oteryn_client_ui::cyclopedia_character::BadgeRow> {
    oteryn_client_ui::cyclopedia_character::badge_rows(panel)
        .into_iter()
        .filter(|row| row.earned)
        .collect()
}

fn badge_filters(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
) {
    let filters = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(filters);
    for (filter, label) in [
        (BadgeFilter::All, localized("All", "Wszystkie")),
        (BadgeFilter::Earned, localized("Earned", "Zdobyte")),
        (BadgeFilter::Locked, localized("Locked", "Zablokowane")),
        (BadgeFilter::Public, localized("Public", "Publiczne")),
        (BadgeFilter::HiddenPublic, localized("Hidden", "Ukryte")),
    ] {
        let needs_visibility = matches!(filter, BadgeFilter::Public | BadgeFilter::HiddenPublic);
        let button = sized_button(
            commands,
            skin,
            filters,
            Control {
                kind: Kind::BadgeFilter(filter),
                ..control
            },
            label,
            !panel.selected || (needs_visibility && !panel.badge_visibility_known),
            88.,
        );
        if filter == panel.badge_filter {
            commands.entity(button).try_insert(Checked);
        }
    }
}

#[test]
fn gallery_filters_and_title_actions_follow_language() {
    use oteryn_client_ui::localization::{tr, with_language};
    with_language(Language::Pl, || {
        assert_eq!(gallery_caption("Task Board"), "Źródło: tablica zadań");
        assert_eq!(tr("Clear selection"), "Wyczyść wybór");
        assert_eq!(tr("Unlock selected"), "Odblokuj wybrany");
        assert_eq!(tr("Use selected"), "Użyj wybranego");
    });
    with_language(Language::En, || {
        assert_eq!(gallery_caption("Task Board"), "Source: Task Board");
        assert_eq!(tr("Clear selection"), "Clear selection");
    });
}
