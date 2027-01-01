use super::{
    draw::{Draw, value_ink},
    *,
};
pub(super) use crate::bevy_shell::gameplay_dialogs::popup::context_caption as localized;
use crate::bevy_shell::ui::sheet;
use bevy::{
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
pub(super) fn build(commands: &mut Commands, skin: &Skins, generation: u64) -> Widgets {
    use crate::bevy_shell::game_ui::{cyclopedia_frame::frame, cyclopedia_navigation::Subject};
    let shown = frame(
        commands,
        skin,
        "cyclopedia",
        generation,
        (Subject::Character, None),
    );
    Widgets {
        overlay: shown.overlay,
        panel: shown.body,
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

/// The caption of a tab in the category column.
pub(super) fn tab_caption(tab: Tab) -> &'static str {
    match tab {
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => {
            localized("Character Stats", "Postać")
        }
        Tab::Character(CharacterTab::Offence) => localized("Offence Stats", "Atak"),
        Tab::Character(CharacterTab::Defence) => localized("Defence Stats", "Obrona"),
        Tab::Character(CharacterTab::Misc) => localized("Misc. Stats", "Pozostałe"),
        Tab::Character(CharacterTab::RecentDeaths) => localized("Recent Deaths", "Ostatnie zgony"),
        Tab::Character(CharacterTab::RecentPvpKills) => {
            localized("Recent PvP Kills", "Zabójstwa PvP")
        }
        Tab::Character(CharacterTab::Appearances) => localized("All Appearances", "Wszystkie"),
        Tab::Character(CharacterTab::StoreSummary) => localized("Store Summary", "Sklep"),
        Tab::Character(CharacterTab::Inspection) => localized("Profile", "Profil"),
        Tab::Items => localized("Item Summary", "Przedmioty"),
        Tab::KillCredits => localized("Kill credits", "Punkty za zabójstwa"),
        Tab::Titles => localized("Character Titles", "Tytuły"),
        Tab::Character(CharacterTab::Achievements) | Tab::Familiars | Tab::Badges => tab.label(),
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

/// What a page shows besides the panel.
pub(super) struct Scene<'a> {
    pub tab: Tab,
    pub grid: bool,
    pub group: Group,
    /// The outfit takes the place of the equipment.
    pub outfit: bool,
    pub achievement_sort: AchievementSort,
    /// The marked check boxes, and the places whose amounts are added up.
    pub checked: Places,
    pub counted: Places,
    pub facts: &'a stats::Facts,
    pub icons: Option<&'a crate::bevy_shell::game_ui::art::LocalIcons>,
    pub editor: Option<Entity>,
    /// A sentence above the page.
    pub notice: Option<&'static str>,
}

pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) -> Entity {
    let tab = scene.tab;
    let body = commands
        .spawn((
            sheet::styled(
                "cyclopedia.columns",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    side::column(
        &mut Draw {
            commands: &mut *commands,
            skins: skin,
        },
        body,
        control,
        panel,
        scene,
    );
    let content = commands
        .spawn((
            sheet::styled(
                "cyclopedia.page",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    height: percent(100.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            ChildOf(body),
        ))
        .id();
    if tab == Tab::Titles {
        commands
            .entity(content)
            .try_insert(super::super::feature_forms::TitlesHost);
        return body;
    }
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
    for line in feedback.into_iter().chain(scene.notice) {
        let draw = &mut Draw {
            commands: &mut *commands,
            skins: skin,
        };
        draw.cell(content, line, percent(100.), value_ink());
    }
    if tab == Tab::Character(CharacterTab::Achievements) {
        if let Some(completion) = panel.achievement_completion {
            achievement_controls(commands, skin, content, control, panel, completion);
        }
        if panel.achievements.page.is_some() {
            achievements::sort_controls(commands, skin, content, control, scene.achievement_sort);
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
    let shortcut = match tab {
        Tab::Character(CharacterTab::Defence | CharacterTab::Offence) => {
            Some((Kind::Blessings, localized("Blessings", "Błogosławieństwa")))
        }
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
        let draw = &mut Draw {
            commands: &mut *commands,
            skins: skin,
        };
        holdings::filters(draw, content, control, panel, scene);
    }
    if tab == Tab::Badges && panel.badges.is_some() {
        badge_filters(commands, skin, content, control, panel);
    }
    // The lines of a table lie close together and reach the frame.
    let table = matches!(
        tab,
        Tab::Items
            | Tab::KillCredits
            | Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills)
    ) && !(tab == Tab::Items && scene.grid);
    let rows = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("cyclopedia", rows_key(tab, panel)),
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "cyclopedia.rows",
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_grow: 1.,
                    padding: UiRect::all(px(if table { 1. } else { 5. })),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(if table { 0. } else { 5. }),
                    overflow: Overflow::scroll(),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(content).add_child(rows);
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
                .spawn(sheet::styled(
                    "cyclopedia.filters",
                    Node {
                        flex_wrap: FlexWrap::Wrap,
                        ..default()
                    },
                ))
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
    if !page_rows(commands, skin, rows, control, panel, scene) {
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
    if tab == Tab::Badges && panel.target.is_none() && panel.badge_visibility_known {
        let toggles = commands
            .spawn(sheet::styled(
                "cyclopedia.toggles",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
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
        .spawn(sheet::styled(
            "cyclopedia.controls",
            Node {
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(footer);
    button(
        commands,
        skin,
        footer,
        Control {
            kind: Kind::Refresh,
            ..control
        },
        tr!("Refresh"),
        !panel.selected,
    );
    let paged = match tab {
        Tab::Items
        | Tab::Familiars
        | Tab::KillCredits
        | Tab::Character(
            CharacterTab::Appearances | CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills,
        ) => true,
        Tab::Character(CharacterTab::Offence) => panel.augments.open,
        Tab::Character(CharacterTab::Achievements) => panel.achievement_completion.is_none(),
        _ => false,
    };
    if paged {
        let draw = &mut Draw {
            commands: &mut *commands,
            skins: skin,
        };
        inspect::pager(draw, footer, control, panel, tab);
    }
    // The state stands beside the buttons, so that the page does not move when it changes.
    if panel.request_pending() {
        let waiting = localized("Waiting for the server", "Oczekiwanie na serwer");
        text(commands, skin, footer, waiting);
    } else if !panel.selected {
        let unavailable = localized(
            "Feature unavailable in this session",
            "Opcja niedostępna w tej sesji",
        );
        text(commands, skin, footer, unavailable);
    }
    body
}

/// The rows of the open page. Returns whether there is one.
fn page_rows(
    commands: &mut Commands,
    skin: &Skins,
    rows: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) -> bool {
    let tab = scene.tab;
    let draw = &mut Draw {
        commands,
        skins: skin,
    };
    match tab {
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => {
            stats::general(draw, rows, control, panel, scene)
        }
        Tab::Character(
            CharacterTab::Offence
            | CharacterTab::Defence
            | CharacterTab::Misc
            | CharacterTab::StoreSummary,
        ) => {
            let pairs = rows::pairs(tab, panel);
            for (label, value, bonus) in &pairs {
                if value.is_empty() {
                    draw.cell(rows, label.as_str(), percent(100.), value_ink());
                    continue;
                }
                let ink = if *bonus {
                    Color::srgb_u8(68, 173, 37)
                } else {
                    value_ink()
                };
                draw.pair(rows, label.as_str(), value.as_str(), ink);
            }
            if tab == Tab::Character(CharacterTab::StoreSummary) && !pairs.is_empty() {
                for (label, value) in &scene.facts.purchases {
                    draw.pair(rows, label.as_str(), value.as_str(), value_ink());
                }
            }
            !pairs.is_empty()
        }
        Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills)
        | Tab::KillCredits => inspect::fights(draw, rows, tab, panel),
        Tab::Character(CharacterTab::Inspection) => {
            inspect::profile(draw, rows, control, panel, scene);
            true
        }
        Tab::Items => holdings::rows(draw, rows, panel, scene),
        Tab::Familiars | Tab::Character(CharacterTab::Appearances) => {
            looks(draw, rows, tab, panel, scene.facts.dye)
        }
        Tab::Character(CharacterTab::Achievements) | Tab::Badges | Tab::Titles => {
            let lines = if tab == Tab::Character(CharacterTab::Achievements) {
                achievements::lines(panel, scene.achievement_sort)
            } else {
                rows::project(tab, panel)
            };
            for line in &lines {
                draw.cell(rows, line.as_str(), percent(100.), value_ink());
            }
            !lines.is_empty()
        }
    }
}

/// The appearances as cards of a picture and a name, three beside each other.
fn looks(
    draw: &mut Draw,
    rows: Entity,
    tab: Tab,
    panel: &CyclopediaCharacterPanel,
    dye: Option<artwork::Dye>,
) -> bool {
    use oteryn_client_runtime::cyclopedia_character::gallery::Kind;
    let entries = rows::gallery_entries(tab, panel);
    let grid = draw.node(
        rows,
        sheet::styled(
            "cyclopedia.gallery",
            Node {
                display: Display::Grid,
                width: percent(100.),
                grid_template_columns: vec![RepeatedGridTrack::flex(3, 1.)],
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    for (entry, name) in entries.iter().zip(rows::project(tab, panel)) {
        let card = draw.node(
            grid,
            sheet::styled(
                "cyclopedia.gallery.card",
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    min_width: px(0.),
                    padding: px(3.).all().with_top(px(11.)),
                    ..default()
                },
            ),
        );
        draw.commands
            .entity(card)
            .try_insert(source::frame(draw.skins.inset.clone(), [1.; 4]));
        draw.commands.spawn((
            // The character's own colours; mounts and familiars have none.
            artwork::Portrait(entry.look_type, dye.filter(|_| entry.kind == Kind::Outfit)),
            sheet::styled(
                "cyclopedia.gallery.portrait",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(card),
        ));
        let name = draw.text(card, name, value_ink());
        draw.commands.entity(name).try_insert((
            TextLayout::justify(Justify::Center),
            sheet::styled(
                "cyclopedia.card.name",
                Node {
                    max_width: percent(100.),
                    ..default()
                },
            ),
        ));
    }
    !entries.is_empty()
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
            sheet::styled(
                "cyclopedia.text",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::linebreak(
            bevy::text::LineBreak::WordOrCharacter,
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
        .spawn(sheet::styled(
            "cyclopedia.achievements.controls",
            Node {
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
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
        || owner.input_locked()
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

pub(super) fn sized_button(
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
        .spawn(sheet::styled(
            "cyclopedia.badges.filters",
            Node {
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        ))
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
        assert_eq!(tr("Unlock selected"), "Odblokuj wybrane");
        assert_eq!(tr("Use selected"), "Użyj wybranego");
    });
    with_language(Language::En, || {
        assert_eq!(gallery_caption("Task Board"), "Source: Task Board");
        assert_eq!(tr("Clear selection"), "Clear selection");
    });
}
