//! Server-confirmed Bosstiary catalogue, progress and hazard level, independent of slots and trackers.
use super::super::{
    owner::{BossTab, HostOwner, Phase},
    ui::Skins,
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::boss_encounter::{BossCategory, Intent, catalogue_cards};

#[derive(Component)]
struct Window;
#[derive(Component)]
struct Shell;
#[derive(Component)]
struct Close(u64);

fn close(
    event: On<Activate>,
    targets: Query<&Close>,
    mut owner: NonSendMut<HostOwner>,
    guard: WindowAccess,
) {
    if guard.allows(event.entity)
        && targets
            .get(event.entity)
            .is_ok_and(|c| c.0 == owner.generation())
        && owner.phase == Phase::Playing
        && owner.settings.preferences.panel_visible("bosstiary")
    {
        use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
        open_toolbar(&mut owner, Control::Panel("bosstiary"));
    }
}

fn caption(en: &'static str, pl: &'static str) -> &'static str {
    crate::bevy_shell::gameplay_dialogs::popup::context_caption(en, pl)
}

#[derive(Component)]
struct BossSearch;
#[derive(Component)]
struct TabButton(u64, BossTab);

pub(super) fn bind_tab(commands: &mut Commands, id: Entity, generation: u64, section: BossTab) {
    commands
        .entity(id)
        .try_insert(TabButton(generation, section))
        .observe(change_tab);
}
fn change_tab(
    event: On<Activate>,
    buttons: Query<&TabButton>,
    guard: WindowAccess,
    mut owner: NonSendMut<HostOwner>,
    mut removal: ResMut<Removal>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.generation() == button.0
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
        && owner.boss_tab != button.1
    {
        removal.0 = None;
        owner.boss_tab = button.1;
        owner.boss_slots_due = button.1 == BossTab::Slots
            && owner
                .play
                .as_ref()
                .is_some_and(|p| p.link.boss_encounter_panel().slots.is_none());
        owner.poll_boss_slots();
    }
}

#[derive(Component, Clone, Copy)]
struct Action {
    generation: u64,
    kind: Kind,
}
/// One Bosstiary control: a server request, or a retained selection the next request uses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Request(Intent),
    Boss(bool),
    Difficulty,
    Search,
    ClearSearch,
    Rarity(u8),
    Stage(u8),
    Slot,
    SlotBoss(bool),
    ConfirmRemove,
    CancelRemove,
}

/// The slot removal waiting for its confirmation: the session, slot, boss and fee asked about.
#[derive(Resource, Default)]
struct Removal(Option<(u64, String, String, u64)>);
impl Removal {
    /// The slot and fee asked about, while the panel still shows that session, slot, boss and fee.
    fn asked(
        &self,
        generation: u64,
        panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel,
    ) -> Option<(&str, u64)> {
        let (session, slot, boss, fee) = self.0.as_ref()?;
        let (shown, price) = removable(panel)?;
        (*session == generation && *slot == panel.fields[1] && *boss == shown && *fee == price)
            .then_some((slot.as_str(), *fee))
    }
}
/// One scroll position per catalogue category and page.
fn scroll_key(panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel) -> u32 {
    let after = panel
        .catalogue_query
        .as_ref()
        .map_or(0, |query| query.after);
    ((panel.browser_category as u32) << 28) | (after & 0x0fff_ffff)
}
/// The boss of the selected slot and the gold its removal costs.
fn removable(panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel) -> Option<(&str, u64)> {
    let slots = panel.slots.as_ref()?;
    let at = panel.fields[1].parse::<usize>().ok()?.checked_sub(1)?;
    let boss = slots.bosses.get(at).filter(|boss| !boss.is_empty())?;
    Some((boss, slots.remove_fee))
}

/// The "Track kills" toggle of one boss entry, by the server's boss key.
#[derive(Component, Clone)]
struct TrackToggle {
    generation: u64,
    key: String,
    track: bool,
}
/// The Bosstiary tracker as the entry toggles show it: tracked boss keys, and whether the
/// tracker can take a change now.
#[derive(Clone, PartialEq, Eq)]
struct Tracking {
    keys: Vec<String>,
    ready: bool,
    feedback: Option<&'static str>,
}

// Each server page can hold 16 confirmed entries. Keep local paging separate
// from server cursors, requests, filters and saved scroll positions.
const CARDS_PER_VIEW: usize = 8;
#[derive(Resource, Default)]
struct CardPage(usize);
#[derive(Component)]
struct SheetButton {
    generation: u64,
    page: usize,
}

#[derive(Component)]
struct SelectCard {
    generation: u64,
    key: String,
}

fn select_card(
    event: On<Activate>,
    cards: Query<&SelectCard>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
    mut removal: ResMut<Removal>,
) {
    if let Ok(card) = cards.get(event.entity)
        && card.generation == owner.generation()
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
        && guard.allows(event.entity)
        && let Some(play) = &owner.play
    {
        let panel = play.link.boss_encounter_panel();
        if panel.selected
            && !panel.pending
            && panel.fields[0] != card.key
            && catalogue_cards(&panel).iter().any(|e| e.key == card.key)
        {
            removal.0 = None;
            play.link.boss_encounter_edit(0, card.key.clone());
        }
    }
}

fn filter_change(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    mut commands: Commands,
    controls: Query<(&Action, Has<bevy::ui::Checked>), Without<bevy::ui::InteractionDisabled>>,
) {
    if event.is_final
        && let Ok((action, checked)) = controls.get(event.source)
        && matches!(action.kind, Kind::Stage(_) | Kind::Rarity(_))
        && event.value != checked
    {
        commands.trigger(Activate {
            entity: event.source,
        });
    }
}

fn filter_row(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    label: &str,
    action: Action,
    checked: bool,
    disabled: bool,
) {
    use oteryn_client_ui_bevy as source;
    let mut node = source::checkbox_row(false);
    node.min_width = px(if matches!(action.kind, Kind::Rarity(_)) {
        100.
    } else {
        0.
    });
    let filter = commands
        .spawn((ChildOf(parent), source::checkbox(node), action))
        .observe(activate)
        .observe(filter_change)
        .id();
    if checked {
        commands.entity(filter).try_insert(bevy::ui::Checked);
    }
    if disabled {
        commands
            .entity(filter)
            .try_insert(bevy::ui::InteractionDisabled);
    }
    commands.spawn((
        ChildOf(filter),
        source::checkbox_indicator(if checked {
            skins.checked.clone()
        } else {
            skins.unchecked.clone()
        }),
    ));
    commands.spawn((
        ChildOf(filter),
        source::text(label, source::font(skins.font.clone(), false)),
    ));
}

fn switch_sheet(
    event: On<Activate>,
    buttons: Query<&SheetButton>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
    mut page: ResMut<CardPage>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.generation() == button.generation
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
    {
        page.0 = button.page;
    }
}

#[derive(Resource, Default)]
struct Snapshot(
    Option<(
        u64,
        oteryn_client_ui::boss_encounter::BossEncounterPanel,
        Tracking,
        bool,
    )>,
    // The session generation whose restored window already asked for its catalogue.
    Option<u64>,
);
pub(super) fn install(app: &mut App) {
    app.init_resource::<Snapshot>()
        .init_resource::<CardPage>()
        .init_resource::<Removal>()
        .add_systems(Update, project)
        .add_systems(PostUpdate, super::cyclopedia_navigation::strip_feedback)
        .add_systems(
            PostUpdate,
            live_search.after(bevy::text::EditableTextSystems),
        );
}

// Wait for typing to settle before requesting a fresh server catalogue.
fn live_search(
    owner: NonSend<HostOwner>,
    fields: Query<&bevy::text::EditableText, With<BossSearch>>,
    snapshot: Res<Snapshot>,
    mut draft: Local<Option<(u64, String, std::time::Instant)>>,
) {
    let (Ok(field), Some((generation, panel, ..)), Some(play)) =
        (fields.single(), snapshot.0.as_ref(), owner.play.as_ref())
    else {
        *draft = None;
        return;
    };
    let value = field.value().to_string();
    let value = value.trim();
    if owner.phase != Phase::Playing
        || owner.boss_tab != BossTab::Catalogue
        || *generation != owner.generation()
        || !panel.selected
        || value.len() > 48
        || value == panel.browser_search
        || owner.modal_active()
    {
        *draft = None;
        return;
    }
    let Some((_, _, since)) = draft
        .as_ref()
        .filter(|(g, q, _)| g == generation && q == value)
    else {
        *draft = Some((*generation, value.into(), std::time::Instant::now()));
        return;
    };
    if !panel.pending && since.elapsed() >= std::time::Duration::from_millis(350) {
        play.link
            .boss_encounter_browse(value, BossCategory::All, false);
        play.link.boss_encounter_request(Intent::Catalogue);
        *draft = None;
    }
}
#[allow(clippy::too_many_arguments)] // Projection owns the retained snapshot, dialogs, search editor and focus together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    roots: Query<Entity, With<Shell>>,
    drafts: Query<&bevy::text::EditableText, With<BossSearch>>,
    mut focus: Option<ResMut<bevy::input_focus::InputFocus>>,
    mut snapshot: ResMut<Snapshot>,
    mut sheet: ResMut<CardPage>,
    mut removal: ResMut<Removal>,
    mut previous_tab: Local<BossTab>,
    assets: Option<Res<AssetServer>>,
    art: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
) {
    let tab = owner.boss_tab;
    let catalogue = tab == BossTab::Catalogue;
    let panel = owner
        .play
        .as_ref()
        .filter(|_| {
            owner.phase == Phase::Playing && owner.settings.preferences.panel_visible("bosstiary")
        })
        .map(|play| {
            let tracker = play.link.cyclopedia_tracker_panel();
            let tracking = Tracking {
                keys: tracker
                    .bosstiary_snapshot
                    .iter()
                    .flat_map(|tracked| &tracked.entries)
                    .map(|entry| entry.creature_key.clone())
                    .collect(),
                ready: tracker.selected && !tracker.tracker_busy(true),
                feedback: tracker.widget_feedback[1],
            };
            (
                owner.generation(),
                play.link.boss_encounter_panel(),
                tracking,
                play.link.boss_difficulty_panel().selected,
            )
        });
    // A window restored as visible was never opened, so it asks for its catalogue itself, once.
    if let (Some((generation, shown, ..)), Some(play)) = (&panel, &owner.play)
        && shown.selected
        && snapshot.1 != Some(*generation)
        // Another read in flight drops the request, so ask after its reply.
        && (shown.catalogue.is_some() || !shown.pending)
    {
        snapshot.1 = Some(*generation);
        if shown.catalogue.is_none() {
            play.link.boss_encounter_request(Intent::Catalogue);
        }
    }
    // A closed window, a new session or a changed slot or fee withdraws the question for good.
    if removal.0.is_some()
        && !panel
            .as_ref()
            .is_some_and(|(generation, shown, ..)| removal.asked(*generation, shown).is_some())
    {
        removal.0 = None;
    }
    if *previous_tab == tab && snapshot.0 == panel && !removal.is_changed() && !sheet.is_changed() {
        return;
    }
    let draft =
        snapshot
            .0
            .as_ref()
            .zip(panel.as_ref())
            .and_then(|((old, _, _, _), (new, _, _, _))| {
                (old == new)
                    .then(|| drafts.single().ok().map(|field| field.value().to_string()))
                    .flatten()
            });
    match (&snapshot.0, &panel) {
        (Some((before, old, ..)), Some((after, next, ..)))
            if before == after
                && old.catalogue_query == next.catalogue_query
                && old.browser_category == next.browser_category
                && old.browser_search == next.browser_search
                && old.hidden_stages == next.hidden_stages
                && old.hidden_rarities == next.hidden_rarities =>
        {
            if old.fields[0] != next.fields[0]
                && let Some(i) = catalogue_cards(next)
                    .iter()
                    .position(|e| e.key == next.fields[0])
            {
                sheet.0 = i / CARDS_PER_VIEW;
            }
        }
        _ if sheet.0 != 0 => sheet.0 = 0,
        _ => {}
    }
    *previous_tab = tab;
    let keep_focus = catalogue
        && draft.is_some()
        && focus
            .as_ref()
            .and_then(|f| f.get())
            .is_some_and(|id| drafts.contains(id));
    snapshot.0 = panel.clone();
    for root in &roots {
        commands.entity(root).despawn();
    }
    let Some((generation, panel, tracking, difficulty_selected)) = panel else {
        return;
    };
    use oteryn_client_ui_bevy as source;
    let shell = commands
        .spawn((
            Shell,
            crate::bevy_shell::ui::window_layout::WindowLayer("bosstiary"),
            GlobalZIndex(150),
            Pickable::IGNORE,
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
    use super::cyclopedia_navigation::{Subject, icon_bar};
    let frame = commands
        .spawn((
            ChildOf(shell),
            BackgroundColor(Color::srgb_u8(72, 72, 72)),
            BorderColor {
                top: Color::srgb_u8(120, 120, 120),
                left: Color::srgb_u8(108, 108, 108),
                right: Color::srgb_u8(27, 27, 27),
                bottom: Color::srgb_u8(27, 27, 27),
            },
            Node {
                width: px(super::otui::BOSS_W),
                height: px(super::otui::BOSS_H),
                max_width: percent(98.),
                max_height: percent(90.),
                border: UiRect::all(px(2.)),
                padding: UiRect::bottom(px(8.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    if let Some(texture) = assets
        .as_deref()
        .and_then(|a| super::viewport::sidebar_texture(a, art.as_deref()))
    {
        commands.entity(frame).try_insert(ImageNode {
            image: texture,
            rect: Some(Rect::new(4., 19., 100., 111.)),
            image_mode: NodeImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: 1.,
            },
            ..default()
        });
    }
    let title = commands
        .spawn((
            ChildOf(frame),
            BackgroundColor(Color::srgba_u8(0, 0, 0, 94)),
            Node {
                height: px(21.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    commands.spawn((
        ChildOf(title),
        source::text(
            caption("Cyclopedia", "Cyklopedia"),
            source::font(skins.font.clone(), false),
        ),
    ));
    let tabs = commands
        .spawn((
            ChildOf(frame),
            BackgroundColor(Color::srgb_u8(64, 64, 64)),
            BorderColor::all(Color::srgb_u8(32, 32, 32)),
            Node {
                height: px(super::otui::CYCLO_STRIP_H),
                border: UiRect::all(px(1.)),
                margin: UiRect {
                    left: px(14.),
                    right: px(14.),
                    top: px(9.),
                    bottom: px(10.),
                },
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    icon_bar(
        &mut commands,
        &skins,
        tabs,
        generation,
        Subject::Bosstiary,
        Some(tab),
    );
    commands
        .spawn((
            ChildOf(tabs),
            Close(generation),
            source::button(skins.buttons.clone(), 72.),
        ))
        .with_child(source::button_caption(
            caption("Close", "Zamknij"),
            skins.font.clone(),
        ))
        .observe(close);
    let root = commands
        .spawn((
            ChildOf(frame),
            Window,
            bevy::ui_widgets::ScrollArea,
            super::install::RememberScroll(
                "bosstiary",
                match tab {
                    BossTab::Catalogue => scroll_key(&panel),
                    BossTab::Slots => u32::MAX,
                    BossTab::Encounter => u32::MAX - 1,
                },
            ),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                padding: UiRect::horizontal(px(14.)),
                row_gap: px(9.),
                ..default()
            },
        ))
        .id();
    let mut text = String::new();
    if tab != BossTab::Slots
        && let Some(page) = &panel.catalogue
    {
        text.push_str(&format!(
            "{}: {}\n",
            caption("Boss points", "Punkty bossów"),
            page.points
        ));
    }
    if tab == BossTab::Encounter
        && let Some((unlocked, selected)) = panel.hazard
    {
        text.push_str(&format!(
            "{}: {selected} ({} {unlocked})\n",
            caption("Hazard level", "Poziom zagrożenia"),
            caption("unlocked", "odblokowano")
        ));
    }
    if !panel.fields[0].is_empty() {
        let name = slot_cards::boss_name(&panel, &panel.fields[0]);
        text.push_str(&format!(
            "{}: {name}\n",
            caption("Selected boss", "Wybrany boss")
        ));
        if let Some(pity) = panel.pity_windows.get(&panel.fields[0]) {
            text.push_str(&oteryn_client_ui::boss_difficulty_pity::tracker_text(pity));
            text.push('\n');
        }
    }
    if tab == BossTab::Slots {
        text.push_str(&slot_cards::render(&mut commands, root, &skins, &panel));
    }
    let confirming = removal.asked(generation, &panel);
    if let Some((slot, fee)) = confirming {
        if oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl
        {
            text.push_str(&format!(
                "Usunąć bossa z miejsca {slot} za {fee} szt. złota?\n"
            ));
        } else {
            text.push_str(&lfmt!(
                "Remove the boss from slot {} for {} gold?\n",
                slot,
                fee
            ));
        }
    }
    if tab == BossTab::Encounter && !panel.summary.is_empty() {
        text.push_str(&panel.summary);
        text.push('\n');
    }
    if let Some(feedback) = &panel.feedback {
        text.push_str(feedback);
    }
    let label = commands
        .spawn((
            Text::new(text),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 11.0.into(),
                ..default()
            },
        ))
        .id();

    let strip = |commands: &mut Commands, parent: Entity| {
        commands
            .spawn((
                ChildOf(parent),
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_wrap: FlexWrap::Wrap,
                    align_items: AlignItems::Center,
                    column_gap: px(4.),
                    row_gap: px(3.),
                    ..default()
                },
            ))
            .id()
    };
    let find = strip(&mut commands, frame);

    let top = strip(&mut commands, root);
    commands.entity(top).try_insert(Node {
        width: percent(100.),
        flex_shrink: 0.,
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(10.),
        row_gap: px(5.),
        ..default()
    });
    let legend = commands
        .spawn((
            ChildOf(top),
            Node {
                width: px(164.),
                min_height: px(70.),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceEvenly,
                padding: UiRect::horizontal(px(10.)),
                ..default()
            },
            BackgroundColor(Color::srgba_u8(0, 0, 0, 12)),
        ))
        .id();
    for (level, (label, tint)) in [
        (caption("Prowess", "Biegłość"), Color::srgb_u8(201, 145, 98)),
        (
            caption("Expertise", "Ekspertyza"),
            Color::srgb_u8(191, 203, 219),
        ),
        (
            caption("Mastery", "Mistrzostwo"),
            Color::srgb_u8(239, 197, 102),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let line = strip(&mut commands, legend);
        let marks = commands
            .spawn((
                ChildOf(line),
                Node {
                    width: px(40.),
                    justify_content: JustifyContent::End,
                    column_gap: px(3.),
                    ..default()
                },
            ))
            .id();
        for _ in 0..=level {
            commands.spawn((
                ChildOf(marks),
                Node {
                    width: px(8.),
                    height: px(8.),
                    border: UiRect::all(px(1.)),
                    ..default()
                },
                BackgroundColor(tint),
                BorderColor::all(Color::srgb_u8(32, 32, 32)),
            ));
        }
        commands
            .spawn((
                ChildOf(line),
                source::text(label, source::font(skins.font.clone(), false)),
            ))
            .try_insert(TextColor(tint));
    }
    let filters = commands
        .spawn((
            ChildOf(top),
            Node {
                flex_basis: px(451.),
                flex_grow: 1.,
                min_width: px(0.),
                min_height: px(70.),
                padding: UiRect::horizontal(px(6.)),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceEvenly,
                ..default()
            },
            BackgroundColor(Color::srgba_u8(0, 0, 0, 12)),
        ))
        .id();
    commands
        .spawn((
            ChildOf(filters),
            Node {
                align_self: AlignSelf::Center,
                ..default()
            },
            source::text(
                caption("Filters", "Filtry"),
                source::font(skins.font.clone(), false),
            ),
        ))
        .try_insert(TextColor(Color::srgb_u8(170, 170, 170)));
    let rarities = strip(&mut commands, filters);
    let stages = strip(&mut commands, filters);
    commands.entity(stages).entry::<Node>().and_modify(|mut n| {
        n.justify_content = JustifyContent::SpaceBetween;
        n.column_gap = px(2.);
    });
    let paging = strip(&mut commands, frame);
    let cards = catalogue_cards(&panel);
    let shown = cards.len();
    let pages = shown.div_ceil(CARDS_PER_VIEW);
    let at = sheet.0.min(pages.saturating_sub(1));
    if sheet.0 != at {
        sheet.0 = at;
    }
    if pages > 1 {
        for page in 0..pages {
            let from = page * CARDS_PER_VIEW;
            let to = (from + CARDS_PER_VIEW).min(shown);
            let button = commands
                .spawn((
                    ChildOf(paging),
                    SheetButton { generation, page },
                    source::button(skins.buttons.clone(), 53.),
                ))
                .with_child(source::button_caption(
                    format!("{}–{}", from + 1, to),
                    skins.font.clone(),
                ))
                .observe(switch_sheet)
                .id();
            if page == at {
                commands
                    .entity(button)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
    let page = panel.catalogue_history.len().saturating_add(1);
    let status = if panel.pending {
        caption("Loading…", "Wczytywanie…").to_string()
    } else {
        format!(
            "{} {} · {} {}",
            caption("Page", "Strona"),
            page,
            caption("Shown", "Widoczne"),
            shown
        )
    };
    commands.spawn((
        ChildOf(paging),
        Node {
            flex_grow: 1.,
            ..default()
        },
        source::text(status, source::font(skins.font.clone(), true)),
    ));
    for group in [legend, filters] {
        commands
            .entity(group)
            .try_insert(BorderColor {
                left: Color::srgb_u8(112, 112, 112),
                top: Color::srgb_u8(112, 112, 112),
                right: Color::srgb_u8(31, 31, 31),
                bottom: Color::srgb_u8(31, 31, 31),
            })
            .entry::<Node>()
            .and_modify(|mut n| {
                n.border = UiRect::all(px(2.));
                n.min_height = px(70.);
            });
    }
    let grid = strip(&mut commands, root);
    commands.entity(grid).try_insert(Node {
        width: percent(100.),
        flex_shrink: 0.,
        flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::Stretch,
        column_gap: px(4.),
        row_gap: px(5.),
        ..default()
    });
    let row = strip(&mut commands, root);
    let slots = strip(&mut commands, root);
    for (group, label) in [
        (row, caption("Encounter", "Walka")),
        (slots, caption("Boss slots", "Miejsca na bossów")),
    ] {
        commands
            .spawn((
                ChildOf(group),
                Node {
                    width: percent(100.),
                    padding: UiRect::left(px(4.)),
                    ..default()
                },
                source::text(label, source::font(skins.font.clone(), true)),
            ))
            .try_insert((
                BackgroundColor(Color::srgb_u8(40, 40, 40)),
                TextColor(Color::srgb_u8(226, 194, 131)),
            ));
    }
    let field = commands
        .spawn(Node {
            flex_basis: px(145.),
            flex_grow: 1.,
            min_width: px(80.),
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    let search = commands
        .spawn((
            BossSearch,
            BackgroundColor(Color::srgb_u8(32, 32, 32)),
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            bevy::text::EditableText::new(draft.as_deref().unwrap_or(&panel.browser_search)),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 11.0.into(),
                ..default()
            },
            Node {
                width: percent(100.),
                min_height: px(24.),
                overflow: Overflow::clip(),
                padding: UiRect::new(px(5.), px(23.), px(5.), px(5.)),
                ..default()
            },
        ))
        .id();
    commands.spawn((
        ChildOf(find),
        source::text(
            caption("Boss name", "Nazwa bossa"),
            source::font(skins.font.clone(), false),
        ),
    ));
    commands.entity(find).add_child(field);
    commands.entity(field).add_child(search);
    commands
        .spawn((
            ChildOf(field),
            source::button(skins.buttons.clone(), 18.),
            Name::new(caption("Clear search", "Wyczyść wyszukiwanie")),
            Action {
                generation,
                kind: Kind::ClearSearch,
            },
        ))
        .try_insert(Node {
            position_type: PositionType::Absolute,
            right: px(2.),
            top: px(3.),
            width: px(18.),
            height: px(18.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .with_child(source::button_caption("x", skins.font.clone()))
        .observe(activate);
    if keep_focus && let Some(focus) = focus.as_mut() {
        focus.set(search, bevy::input_focus::FocusCause::Navigated);
    }
    for (label, kind) in [
        (caption("Search by name", "Szukaj"), Kind::Search),
        (caption("Bane", "Zguba"), Kind::Rarity(1)),
        (caption("Archfoe", "Arcywróg"), Kind::Rarity(2)),
        (caption("Nemesis", "Nemezis"), Kind::Rarity(3)),
        (caption("No kills", "Brak zabójstw"), Kind::Stage(0)),
        (caption("Few kills", "Mało zabójstw"), Kind::Stage(1)),
        (caption("Prowess", "Biegłość"), Kind::Stage(2)),
        (caption("Expertise", "Ekspertyza"), Kind::Stage(3)),
        (caption("Mastery", "Mistrzostwo"), Kind::Stage(4)),
        (
            caption("Previous page", "Poprzednia strona"),
            Kind::Request(Intent::CataloguePrevious),
        ),
        (
            caption("Refresh", "Odśwież"),
            Kind::Request(Intent::CatalogueRefresh),
        ),
        (
            caption("Next page", "Następna strona"),
            Kind::Request(Intent::CatalogueNext),
        ),
        (
            caption("Hazard", "Zagrożenie"),
            Kind::Request(Intent::HazardQuery),
        ),
        (
            caption("Lower hazard", "Zmniejsz zagrożenie"),
            Kind::Request(Intent::HazardLower),
        ),
        (
            caption("Raise hazard", "Zwiększ zagrożenie"),
            Kind::Request(Intent::HazardRaise),
        ),
        (caption("Previous boss", "Poprzedni boss"), Kind::Boss(true)),
        (caption("Next boss", "Następny boss"), Kind::Boss(false)),
        (
            caption("Boss difficulty", "Trudność bossa"),
            Kind::Difficulty,
        ),
        (
            caption("Enter boss room", "Wejdź do komnaty"),
            Kind::Request(Intent::Enter),
        ),
        (
            caption("Leave: defeated", "Wyjdź po porażce"),
            Kind::Request(Intent::Defeated),
        ),
        (
            caption("Leave: time out", "Wyjdź po czasie"),
            Kind::Request(Intent::Timeout),
        ),
        (
            caption("Refresh", "Odśwież"),
            Kind::Request(Intent::SlotsDetailed),
        ),
        (caption("Next slot", "Następne miejsce"), Kind::Slot),
        (
            caption("Previous slot boss", "Poprzedni z listy"),
            Kind::SlotBoss(true),
        ),
        (
            caption("Next slot boss", "Następny z listy"),
            Kind::SlotBoss(false),
        ),
        (
            caption("Equip slot", "Przypisz bossa"),
            Kind::Request(Intent::SlotEquipSelected),
        ),
        (
            caption("Remove slot", "Usuń bossa"),
            Kind::Request(Intent::SlotRemoveSelected),
        ),
        (caption("Confirm", "Potwierdź"), Kind::ConfirmRemove),
        (caption("Cancel", "Anuluj"), Kind::CancelRemove),
    ] {
        if kind == Kind::Difficulty && !difficulty_selected
            || matches!(kind, Kind::ConfirmRemove | Kind::CancelRemove) && confirming.is_none()
        {
            continue;
        }
        let (parent, width) = match kind {
            Kind::Search => (find, 104.),
            Kind::Stage(i) | Kind::Rarity(i) => {
                let (parent, hidden) = if matches!(kind, Kind::Stage(_)) {
                    (stages, panel.hidden_stages)
                } else {
                    (rarities, panel.hidden_rarities)
                };
                filter_row(
                    &mut commands,
                    &skins,
                    parent,
                    label,
                    Action { generation, kind },
                    hidden & (1 << i) == 0,
                    panel.pending || !panel.selected,
                );
                continue;
            }
            Kind::Request(
                Intent::CataloguePrevious | Intent::CatalogueNext | Intent::CatalogueRefresh,
            ) => (paging, 104.),
            Kind::Slot
            | Kind::SlotBoss(_)
            | Kind::ConfirmRemove
            | Kind::CancelRemove
            | Kind::Request(
                Intent::SlotsDetailed | Intent::SlotEquipSelected | Intent::SlotRemoveSelected,
            ) => (slots, 108.),
            _ => (row, 118.),
        };
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), width),
                Action {
                    generation: owner.generation(),
                    kind,
                },
            ))
            .observe(activate)
            .id();
        if parent == paging
            && (panel.pending
                || match kind {
                    Kind::Request(Intent::CataloguePrevious) => panel.catalogue_history.is_empty(),
                    Kind::Request(Intent::CatalogueNext) => {
                        panel.catalogue.as_ref().is_none_or(|p| p.next.is_none())
                    }
                    _ => false,
                })
        {
            commands
                .entity(button)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        let caption = commands
            .spawn(source::button_caption(label, skins.font.clone()))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(parent).add_child(button);
    }
    if cards.is_empty() && !panel.pending && panel.catalogue.is_some() {
        commands.spawn((
            ChildOf(grid),
            source::text(
                caption(
                    "No bosses match the filters.",
                    "Brak bossów dla tych filtrów.",
                ),
                source::font(skins.font.clone(), false),
            ),
        ));
    }
    commands.entity(label).try_insert(Node {
        width: percent(100.),
        flex_shrink: 0.,
        ..default()
    });
    commands.entity(root).add_child(label);
    // Keep hidden groups in the hierarchy for the current search draft. ModalGuard
    // fences all actions on hidden tabs, including keyboard activation.
    for (id, visible) in [
        (top, catalogue),
        (grid, catalogue),
        (find, catalogue),
        (paging, catalogue),
        (row, tab == BossTab::Encounter),
        (slots, tab == BossTab::Slots),
        (label, !catalogue || panel.feedback.is_some()),
    ] {
        if !visible {
            commands
                .entity(id)
                .entry::<Node>()
                .and_modify(|mut node| node.display = Display::None);
        }
    }
    track_toggles(
        &mut commands,
        &skins,
        grid,
        generation,
        &panel,
        &tracking,
        at,
    );
}
/// Tibia's "Track kills" checkbox on each boss entry; the server takes a Bosstiary tracker
/// change only after the boss's first credited kill.
fn track_toggles(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    generation: u64,
    panel: &oteryn_client_ui::boss_encounter::BossEncounterPanel,
    tracking: &Tracking,
    at: usize,
) {
    if let Some(feedback) = tracking.feedback {
        let line = commands
            .spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
                Text::new(feedback),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 11.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(line);
    }
    for entry in catalogue_cards(panel)
        .into_iter()
        .skip(at * CARDS_PER_VIEW)
        .take(CARDS_PER_VIEW)
    {
        let tracked = tracking.keys.contains(&entry.key);
        let row = commands
            .spawn(Node {
                row_gap: px(2.),
                align_items: AlignItems::Center,
                padding: UiRect::all(px(4.)),
                width: px(super::otui::BOSS_CARD_W),
                min_height: px(super::otui::BOSS_CARD_H),
                max_width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                border: UiRect::all(px(1.)),
                ..default()
            })
            .id();
        let selected = panel.fields[0] == entry.key;
        let tier = match entry.category {
            1 => Color::srgb_u8(109, 172, 156),
            2 => Color::srgb_u8(134, 165, 203),
            _ => Color::srgb_u8(199, 139, 92),
        };
        let category = match entry.category {
            1 => caption("Bane", "Zguba"),
            2 => caption("Archfoe", "Arcywróg"),
            3 => caption("Nemesis", "Nemezis"),
            _ => entry.category_name(),
        };

        commands.spawn((
            ChildOf(row),
            Node {
                width: percent(100.),
                justify_content: JustifyContent::Center,
                padding: UiRect::vertical(px(2.)),
                ..default()
            },
            Text::new(format!(
                "{category}   /   {}: {}",
                caption("Kills", "Zabicia"),
                entry.kills
            )),
            TextFont {
                font: skins.font.clone().into(),
                font_size: 9.0.into(),
                ..default()
            },
            TextColor(tier),
            BackgroundColor(Color::srgb_u8(43, 43, 43)),
        ));
        let portrait = commands
            .spawn((
                ChildOf(row),
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                SelectCard {
                    generation,
                    key: entry.key.clone(),
                },
                BackgroundColor(Color::srgb_u8(36, 36, 36)),
                Node {
                    width: px(40.),
                    height: px(40.),
                    align_self: AlignSelf::Center,
                    overflow: Overflow::clip(),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .observe(select_card)
            .id();
        if entry.look != 0 && !entry.object {
            commands
                .entity(portrait)
                .try_insert(super::cyclopedia::artwork::Portrait(entry.look));
        } else if entry.object
            && let Ok(id) = u16::try_from(entry.look)
            && id != 0
        {
            commands.entity(portrait).try_insert((
                super::projection::ItemArtwork {
                    key: (id, 1, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
            ));
        } else {
            commands.spawn((
                ChildOf(portrait),
                oteryn_client_ui_bevy::text(
                    entry.name.chars().next().unwrap_or('?').to_string(),
                    oteryn_client_ui_bevy::font(skins.font.clone(), false),
                ),
            ));
        }
        let mut card = entry.name.clone();
        for (i, stage) in [
            caption("Prowess", "Biegłość"),
            caption("Expertise", "Ekspertyza"),
            caption("Mastery", "Mistrzostwo"),
        ]
        .iter()
        .enumerate()
        {
            card.push_str(&format!(
                "\n{stage}: {}/{} +{}",
                entry.kills.min(entry.thresholds[i]),
                entry.thresholds[i],
                entry.points[i]
            ));
        }
        let edge = if selected {
            Color::srgb_u8(207, 172, 99)
        } else {
            Color::srgb_u8(36, 36, 36)
        };
        commands.entity(row).try_insert((
            BorderColor::all(edge),
            BackgroundColor(if selected {
                Color::srgb_u8(70, 65, 57)
            } else {
                Color::srgb_u8(72, 72, 72)
            }),
        ));
        let meter = commands
            .spawn((
                ChildOf(row),
                BackgroundColor(Color::srgb_u8(32, 32, 32)),
                Node {
                    width: percent(100.),
                    height: px(4.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        // Each segment represents one tier, even when the thresholds differ sharply.
        let mut previous = 0;
        for threshold in entry.thresholds {
            let segment = commands
                .spawn((
                    ChildOf(meter),
                    Node {
                        height: percent(100.),
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        margin: UiRect::horizontal(px(1.)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb_u8(19, 19, 19)),
                ))
                .id();
            let span = threshold.saturating_sub(previous).max(1);
            let progress = entry.kills.saturating_sub(previous).min(span);
            commands.spawn((
                ChildOf(segment),
                BackgroundColor(tier),
                Node {
                    height: percent(100.),
                    width: percent(100. * progress as f32 / span as f32),
                    ..default()
                },
            ));
            previous = threshold;
        }
        let name = commands
            .spawn((
                Node {
                    min_width: px(0.),
                    width: percent(100.),
                    flex_grow: 1.,
                    ..default()
                },
                Text::new(card),
                TextColor(if selected {
                    Color::srgb_u8(255, 230, 174)
                } else {
                    Color::srgb_u8(224, 225, 228)
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 9.0.into(),
                    ..default()
                },
            ))
            .id();
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), 126.),
                TrackToggle {
                    generation,
                    key: entry.key.clone(),
                    track: !tracked,
                },
            ))
            .observe(track)
            .id();
        if !tracking.ready || entry.kills == 0 {
            commands
                .entity(button)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        let caption = commands
            .spawn((
                Text::new(if tracked {
                    caption("Stop tracking kills", "Zakończ śledzenie")
                } else {
                    caption("Track kills", "Śledź zabójstwa")
                }),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: 9.0.into(),
                    ..default()
                },
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands
            .entity(name)
            .try_insert((
                Pickable::default(),
                bevy::ui_widgets::Button,
                SelectCard {
                    generation,
                    key: entry.key.clone(),
                },
            ))
            .observe(select_card);
        commands.entity(row).add_children(&[name, button]);
        commands.entity(root).add_child(row);
    }
}
/// Bosstiary is an ordinary sidebar window. Its controls can sit above an
/// existing dialog without turning the window itself into a gameplay fence.
#[derive(bevy::ecs::system::SystemParam)]
struct WindowAccess<'w, 's> {
    guard: super::modal::ModalGuard<'w, 's>,
    windows: Query<'w, 's, &'static GlobalZIndex, With<Shell>>,
    parents: Query<'w, 's, &'static ChildOf>,
    modals: Query<'w, 's, (Entity, &'static GlobalZIndex), With<super::GameModal>>,
    nodes: Query<'w, 's, (&'static Node, Option<&'static Visibility>)>,
}

impl WindowAccess<'_, '_> {
    fn allows(&self, entity: Entity) -> bool {
        if self.guard.allows(entity) {
            return true;
        }
        for ancestor in std::iter::once(entity).chain(self.parents.iter_ancestors(entity)) {
            if self.nodes.get(ancestor).is_ok_and(|(node, visibility)| {
                node.display == Display::None || visibility == Some(&Visibility::Hidden)
            }) {
                return false;
            }
            if let Ok(window) = self.windows.get(ancestor) {
                return self
                    .modals
                    .iter()
                    .any(|(modal, depth)| depth.0 < window.0 && self.guard.allows(modal));
            }
        }
        false
    }
}

fn track(
    event: On<Activate>,
    toggles: Query<&TrackToggle, Without<bevy::ui::InteractionDisabled>>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(toggle) = toggles.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == toggle.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        let intent = if toggle.track {
            oteryn_client_ui::cyclopedia_tracker::Intent::Add
        } else {
            oteryn_client_ui::cyclopedia_tracker::Intent::Remove
        };
        play.link
            .cyclopedia_tracker_change(true, intent, &toggle.key);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Action, Without<bevy::ui::InteractionDisabled>>,
    mut search: Query<&mut bevy::text::EditableText, With<BossSearch>>,
    snapshot: Res<Snapshot>,
    mut removal: ResMut<Removal>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(action) = controls.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == action.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        // Any other control withdraws the question.
        let confirmed = (removal.0.is_some() && action.kind == Kind::ConfirmRemove)
            && removal
                .asked(action.generation, &play.link.boss_encounter_panel())
                .is_some();
        if removal.0.is_some() {
            removal.0 = None;
        }
        match action.kind {
            Kind::ConfirmRemove if confirmed => {
                play.link.boss_encounter_request(Intent::SlotRemoveSelected)
            }
            Kind::ConfirmRemove | Kind::CancelRemove => {}
            Kind::Request(Intent::SlotRemoveSelected) => {
                let panel = play.link.boss_encounter_panel();
                match removable(&panel) {
                    Some((boss, fee)) => {
                        removal.0 = Some((
                            action.generation,
                            panel.fields[1].clone(),
                            boss.to_owned(),
                            fee,
                        ))
                    }
                    // Nothing to remove: the request explains why.
                    None => play.link.boss_encounter_request(Intent::SlotRemoveSelected),
                }
            }
            Kind::Request(intent @ (Intent::CatalogueNext | Intent::CataloguePrevious)) => {
                if let Some((generation, displayed, _, _)) = &snapshot.0
                    && *generation == action.generation
                {
                    play.link.boss_encounter_page(displayed, intent);
                }
            }
            Kind::Request(intent) => play.link.boss_encounter_request(intent),
            Kind::Stage(i) => play.link.boss_visibility_toggle(false, i),
            Kind::Rarity(i) => play.link.boss_visibility_toggle(true, i),
            Kind::Search | Kind::ClearSearch => {
                let Ok(mut search) = search.single_mut() else {
                    return;
                };
                if action.kind == Kind::ClearSearch {
                    *search = bevy::text::EditableText::new("");
                    // live_search retries once the outstanding catalogue response arrives.
                    if snapshot.0.as_ref().is_none_or(|(_, panel, ..)| {
                        !panel.selected || panel.pending || panel.browser_search.is_empty()
                    }) {
                        return;
                    }
                }
                let value = search.value().to_string();
                if value.trim().len() <= 48 {
                    play.link
                        .boss_encounter_browse(value.trim(), BossCategory::All, false);
                    play.link.boss_encounter_request(Intent::Catalogue);
                }
            }
            Kind::Boss(previous) => play.link.bosstiary_select_boss(previous),
            Kind::Difficulty => play.link.bosstiary_difficulty_open(),
            Kind::Slot => play.link.boss_slot_select_slot(),
            Kind::SlotBoss(previous) => play.link.boss_slot_select_boss(previous),
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) fn open_encounter_tab(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    tests::tab(app, BossTab::Encounter)
}

mod slot_cards;
