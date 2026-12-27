//! Outfit editor over the session-owned appearance model.
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::appearance::{Intent, Panel};
use oteryn_client_ui_bevy as source;
mod animation;
mod familiar;
mod gallery;
mod layout;
mod presets;
mod search;
const PARTS: [&str; 4] = ["Head", "Primary", "Secondary", "Detail"];
#[derive(Component)]
struct Window;
#[derive(Component, Clone)]
struct Action {
    generation: u64,
    kind: Kind,
}
#[derive(Clone)]
enum Kind {
    Familiar(familiar::Control),
    Gallery(gallery::Action),
    Preset(presets::Control),
    Preview(animation::Control),
    Outfit(String),
    Addon(u8),
    Colour(usize, usize),
    ColourPart(usize),
    MountTab(bool),
    PresetsTab,
    Bars,
    Mount(String),
    Riding,
    Ok,
    Close,
}
#[derive(Resource, Default)]
struct State {
    rendered: Option<(u64, Panel)>,
    gallery: gallery::Gallery,
    familiar: familiar::Editor,
    riding: Option<bool>,
    preset: Option<String>,
    preset_riding: Option<bool>,
    search: String,
    colour_part: usize,
    mount_tab: bool,
    presets_tab: bool,
    show_bars: bool,
    levels: [u8; 2],
    dirty: bool,
    playback: animation::Playback,
    artwork: Option<preview::Assets>,
    metadata: Option<std::sync::Arc<crate::appearance_mount_binding::Metadata>>,
    draw: Option<animation::Draw>,
    art_error: Option<String>,
    image: Option<Handle<Image>>,
}
pub(super) fn install(app: &mut App) {
    super::install::install_scroll_memory(app);
    app.init_resource::<bevy::input_focus::InputFocus>()
        .init_resource::<State>()
        .add_systems(
            Update,
            (search::update, project, animation::animate).chain(),
        );
}
fn outfits(panel: &Panel) -> Vec<&str> {
    panel.catalogue.as_ref().map_or_else(Vec::new, |c| {
        c.outfits.iter().map(|o| o.key.as_str()).collect()
    })
}
fn intent(kind: &Kind) -> Option<Intent> {
    matches!(kind, Kind::Ok).then_some(Intent::Apply)
}
fn edit(panel: &mut Panel, kind: &Kind) -> bool {
    if panel.pending || !panel.selected {
        return false;
    }
    match kind {
        Kind::Addon(bit) => panel.toggle_addon(*bit),
        Kind::Outfit(key) => {
            let Some(outfit) = panel
                .catalogue
                .as_ref()
                .and_then(|c| c.outfits.iter().find(|o| &o.key == key))
            else {
                return false;
            };
            panel.fields[0] = key.clone();
            panel.fields[1] =
                (panel.fields[1].parse::<u8>().unwrap_or(0) & outfit.permitted_addons).to_string();
            true
        }
        Kind::Mount(key) => {
            if !key.is_empty()
                && !panel
                    .catalogue
                    .as_ref()
                    .is_some_and(|c| c.mounts.contains(key))
            {
                return false;
            }
            panel.fields[2] = key.clone();
            true
        }
        Kind::Colour(part, colour) => {
            if *part >= 4
                || !panel
                    .catalogue
                    .as_ref()
                    .is_some_and(|c| *colour < c.palette.len())
            {
                return false;
            }
            let mut colours: Vec<_> = panel.fields[3].split(',').map(str::to_owned).collect();
            if colours.len() != 4 {
                return false;
            }
            colours[*part] = colour.to_string();
            panel.fields[3] = colours.join(",");
            true
        }
        Kind::Familiar(_)
        | Kind::Gallery(_)
        | Kind::Preset(_)
        | Kind::Preview(_)
        | Kind::Ok
        | Kind::Close
        | Kind::PresetsTab
        | Kind::Bars
        | Kind::MountTab(_)
        | Kind::ColourPart(_)
        | Kind::Riding => false,
    }
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut owner: NonSendMut<HostOwner>,
    names: Query<&bevy::text::EditableText, With<presets::NameField>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if action.generation != owner.generation() || owner.modal_active() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if matches!(action.kind, Kind::Bars) {
        state.show_bars = !state.show_bars;
        state.dirty = true;
        return;
    }
    if matches!(action.kind, Kind::PresetsTab) {
        state.presets_tab = !state.presets_tab;
        state.dirty = true;
        return;
    }
    if let Kind::MountTab(mounts) = &action.kind {
        if state.presets_tab {
            state.presets_tab = false;
            state.dirty = true;
        }
        if state.mount_tab != *mounts {
            state.mount_tab = *mounts;
            state.dirty = true;
        }
        return;
    }
    if let Kind::ColourPart(part) = &action.kind {
        if *part < PARTS.len() && state.colour_part != *part {
            state.colour_part = *part;
            state.dirty = true;
        }
        return;
    }
    if matches!(action.kind, Kind::Close) {
        cancel(&play.link);
        state.reset_gallery();
        return;
    }
    if let Kind::Familiar(control) = &action.kind {
        familiar::activate(control, &play.link, &mut state);
        return;
    }
    if let Kind::Gallery(action) = &action.kind {
        gallery::activate(action, &play.link, &mut state);
        return;
    }
    if let Kind::Preset(control) = &action.kind {
        presets::activate(
            &mut owner,
            &mut state,
            control,
            names
                .single()
                .ok()
                .map(|field| field.value().to_string())
                .unwrap_or_default(),
        );
        return;
    }
    if let Kind::Preview(control) = &action.kind {
        state.playback.edit(control);
        state.dirty |= matches!(
            control,
            animation::Control::Floor
                | animation::Control::Character
                | animation::Control::Mount
                | animation::Control::Movement(_)
        );
        return;
    }
    presets::send_selection(&play.link, &action.kind, &mut state);
}
fn restore_draft(link: &crate::play::PlayLink) {
    let panel = link.appearance_panel();
    if panel.pending {
        return;
    }
    let selection = panel
        .confirmed
        .as_ref()
        .map(|confirmed| &confirmed.selection);
    let fields = if let Some(selection) = selection {
        let [head, body, legs, feet] = selection.colours;
        [
            selection.outfit_key.clone(),
            selection.addons.to_string(),
            selection.mount_key.clone().unwrap_or_default(),
            format!("{head},{body},{legs},{feet}"),
        ]
    } else {
        [
            panel
                .catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.outfits.first())
                .map_or_else(String::new, |outfit| outfit.key.clone()),
            "0".into(),
            String::new(),
            "0,0,0,0".into(),
        ]
    };
    for (index, value) in fields.into_iter().enumerate() {
        link.appearance_edit(index, value);
    }
}
fn cancel(link: &crate::play::PlayLink) {
    restore_draft(link);
    link.appearance_close();
}
fn send(link: &crate::play::PlayLink, kind: &Kind) {
    if matches!(kind, Kind::Riding) {
        link.mount_request();
        return;
    }
    let mut panel = link.appearance_panel();
    if panel.pending {
        return;
    }
    if let Some(intent) = intent(kind) {
        link.appearance_request(intent);
    } else if edit(&mut panel, kind) {
        for (index, value) in panel.fields.into_iter().enumerate() {
            link.appearance_edit(index, value);
        }
    }
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    kind: Kind,
    label: &str,
) -> Entity {
    let local_label = match &kind {
        Kind::Preset(presets::Control::Apply(_)) | Kind::Outfit(_) => label,
        Kind::Preview(_)
        | Kind::Gallery(_)
        | Kind::Familiar(_)
        | Kind::Preset(_)
        | Kind::Riding
        | Kind::Close => caption(label),
        Kind::Mount(key) if key.is_empty() => caption(label),
        _ => label,
    };
    let width = match &kind {
        Kind::MountTab(_) | Kind::PresetsTab => percent(100.),
        Kind::ColourPart(3) => px(81.),
        Kind::ColourPart(_) => px(80.),
        Kind::Ok => px(55.),
        Kind::Close => px(65.),
        Kind::Addon(_) | Kind::Riding => px(123.),
        _ => percent(100.),
    };
    let height = match &kind {
        Kind::Ok | Kind::Close | Kind::MountTab(_) | Kind::PresetsTab => 20.,
        Kind::ColourPart(_) => 25.,
        _ => 22.,
    };
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), 155.),
            Action { generation, kind },
        ))
        .try_insert(Node {
            width,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            height: px(height),
            flex_shrink: 0.,
            ..default()
        })
        .observe(activate)
        .id();
    let caption = commands
        .spawn(source::button_caption(local_label, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
    entity
}
fn mark_selected(commands: &mut Commands, entity: Entity) {
    commands
        .entity(entity)
        .try_insert(BorderColor::all(Color::srgb_u8(234, 197, 122)))
        .entry::<Node>()
        .and_modify(|mut node| node.border = UiRect::all(px(1.)));
}
fn group(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    let child = commands.spawn(node).id();
    commands.entity(parent).add_child(child);
    child
}
// Only format the label. The original catalogue key is required for server edits.
fn appearance_name(key: &str) -> String {
    if !key.starts_with("oteryn:") {
        return key.to_owned();
    }
    let slug = key.rsplit(['.', ':', '/']).next().unwrap_or_default();
    let slug = slug
        .strip_suffix("_outfits")
        .or_else(|| slug.strip_suffix("_outfit"))
        .unwrap_or(slug);
    let name = slug
        .split(['_', '-'])
        .filter_map(|word| {
            let mut chars = word.chars();
            Some(format!(
                "{}{}",
                chars.next()?.to_uppercase(),
                chars.as_str()
            ))
        })
        .collect::<Vec<_>>()
        .join(" ");
    caption(&name).to_owned()
}

// Aliases can represent different allowed addons. Number collisions in catalogue order,
// before filtering, so the preview and list keep the same names after a search.
fn outfit_labels(panel: &Panel) -> std::collections::BTreeMap<&str, String> {
    let mut groups = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for key in outfits(panel) {
        groups.entry(appearance_name(key)).or_default().push(key);
    }
    let mut labels = std::collections::BTreeMap::new();
    for (name, keys) in groups {
        for (index, key) in keys.iter().enumerate() {
            labels.insert(
                *key,
                if keys.len() > 1 {
                    format!("{} ({})", name, index + 1)
                } else {
                    name.clone()
                },
            );
        }
    }
    labels
}

fn caption(label: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return label;
    }
    match label {
        "Local outfit artwork unavailable" => "Brak lokalnej grafiki stroju",
        "Barbarian" => "Barbarzyńca",
        "Citizen" => "Mieszczanin",
        "Knight" => "Rycerz",
        "Hunter" => "Łowca",
        "Mage" => "Mag",
        "Monk" => "Mnich",
        "Wizard" => "Czarodziej",
        "Oriental" => "Strój orientalny",
        "Assassin" => "Zabójca",
        "Pirate" => "Pirat",
        "Shaman" => "Szaman",
        "Norseman" => "Nord",
        "Nightmare" => "Koszmar",
        "Jester" => "Błazen",
        "Brotherhood" => "Bractwo",
        "Demon Hunter" => "Łowca demonów",
        "Noblewoman" => "Szlachcianka",
        "Newly Wed" => "Nowożeńcy",
        "Horse" => "Koń",
        "Druid" => "Druid",
        "Warrior" => "Wojownik",
        "Nobleman" => "Szlachcic",
        "Summoner" => "Przywoływacz",
        "Sorcerer" => "Czarnoksiężnik",
        "Paladin" => "Paladyn",
        "Mount: on" => "Jazda: tak",
        "Mount: off" => "Jazda: nie",
        "Addon" => "Dodatek",
        "on" => "tak",
        "off" => "nie",
        "Create preset" => "Utwórz zestaw",
        "Update preset" => "Aktualizuj zestaw",
        "Rename preset" => "Zmień nazwę zestawu",
        "Delete preset" => "Usuń zestaw",
        "Save familiar" => "Zapisz towarzysza",
        "Reload familiars" => "Odśwież towarzyszy",
        "Saving familiar…" => "Zapisywanie towarzysza…",
        "Loading owned familiars…" => "Wczytywanie towarzyszy…",
        "No owned familiars" => "Brak towarzyszy",
        "Owned familiars" => "Twoi towarzysze",
        "Show owned appearances" => "Pokaż posiadane",
        "Show all appearances" => "Pokaż wszystkie",
        "Hide title" => "Ukryj tytuł",
        "Show title" => "Pokaż tytuł",
        "Previous gallery page" => "Poprzednia strona",
        "Next gallery page" => "Następna strona",
        "Browse owned appearances" => "Przeglądaj posiadane",
        "Browse familiars" => "Przeglądaj towarzyszy",
        "Hide familiar" => "Ukryj towarzysza",
        "Show familiar" => "Pokaż towarzysza",
        "No owned appearances found" => "Brak posiadanych wyglądów",
        "Full appearance catalogue unavailable" => "Pełny katalog jest niedostępny",
        "Source" => "Źródło",
        "All" => "Wszystkie",
        "Starter" => "Początkowe",
        "Store" => "Sklep",
        "Quest" => "Misja",
        "Item" => "Przedmiot",
        "Task Board" => "Tablica zadań",
        "Taming" => "Oswajanie",
        "Familiar Grant" => "Przyznany towarzysz",
        "Owned" => "Posiadane",
        "not owned" => "nieposiadane",
        "saved" => "zapisano",
        "selected" => "wybrano",
        "Customise Character" => "Wygląd postaci",
        "Preview" => "Podgląd",
        "Search" => "Szukaj",
        "Outfit" => "Strój",
        "Mount" => "Wierzchowiec",
        "Ride" => "Jazda",
        "Familiar" => "Towarzysz",
        "Presets" => "Zestawy",
        "Change Appearance" => "Zmiana wyglądu",
        "Configure" => "Ustawienia",
        "Filter" => "Filtr",
        "Only mine" => "Tylko moje",
        "Preset" => "Zestaw",
        "Show bars" => "Pokaż paski",
        "Head" => "Głowa",
        "Primary" => "Podstawowy",
        "Secondary" => "Dodatkowy",
        "Detail" => "Detale",
        "No mount" => "Bez wierzchowca",
        "Hide floor" => "Ukryj podłogę",
        "Show floor" => "Pokaż podłogę",
        "Hide character" => "Ukryj postać",
        "Show character" => "Pokaż postać",
        "Hide mount" => "Ukryj wierzchowca",
        "Show mount" => "Pokaż wierzchowca",
        "Turn left" => "Obróć w lewo",
        "Turn right" => "Obróć w prawo",
        "Movement on" => "Włącz ruch",
        "Movement off" => "Wyłącz ruch",
        "Cancel" => "Anuluj",
        _ => label,
    }
}
fn heading(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let bar = group(
        commands,
        parent,
        Node {
            width: percent(100.),
            height: px(17.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    let text = commands
        .spawn(source::text(
            caption(text),
            source::font(skin.font.clone(), false),
        ))
        .try_insert(TextColor(Color::srgb_u8(177, 177, 177)))
        .id();
    commands
        .entity(bar)
        .try_insert(BackgroundColor(Color::srgba_u8(0, 0, 0, 55)))
        .add_child(text);
}

type ProjectQueries<'w, 's> = (
    Res<'w, ButtonInput<KeyCode>>,
    Query<'w, 's, Entity, With<Window>>,
    Query<'w, 's, Entity, With<search::Field>>,
    Query<'w, 's, (Entity, &'static presets::NameField)>,
);
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (keys, windows, searches, names): ProjectQueries,
    skin: Res<Skins>,
    mut images: ResMut<Assets<Image>>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let generation = owner.generation();
    if state
        .rendered
        .as_ref()
        .is_some_and(|(old, _)| *old != generation)
    {
        state.reset_gallery();
        state.search.clear();
    }
    let Some(play) = &owner.play else {
        for entity in &windows {
            commands.entity(entity).despawn();
        }
        state.reset_gallery();
        return;
    };
    play.link.apply_committed_riding();
    if keys.just_pressed(KeyCode::Escape)
        && !owner.modal_active()
        && windows.iter().any(|entity| guard.allows(entity))
    {
        cancel(&play.link);
    }
    if state.rendered.is_none() && play.link.appearance_panel().open {
        restore_draft(&play.link);
    }
    let panel = play.link.appearance_panel();
    if !panel.open {
        for entity in &windows {
            commands.entity(entity).despawn();
        }
        state.reset_gallery();
        return;
    }
    if state.show_bars {
        let levels = play.link.actor_vitals().map_or([0, 0], |v| {
            let percent = |a: u64, b: u64| (a.saturating_mul(100) / b.max(1)).min(100) as u8;
            [
                percent(v.health as u64, v.max_health as u64),
                percent(v.mana as u64, v.max_mana as u64),
            ]
        });
        if levels != state.levels {
            state.levels = levels;
            state.dirty = true;
        }
    }
    state.refresh_familiar(&play.link);
    state.dirty |= state.gallery.refresh(&play.link);
    let riding = play.link.riding();
    state.dirty |= state.riding != riding;
    state.riding = riding;
    if !state.dirty
        && state
            .rendered
            .as_ref()
            .is_some_and(|(previous, rendered)| *previous == generation && rendered == &panel)
    {
        return;
    }
    let retained = searches.single().ok().filter(|_| {
        state
            .rendered
            .as_ref()
            .is_some_and(|(previous, _)| *previous == generation)
    });
    let retained_name = names
        .single()
        .ok()
        .filter(|(_, field)| {
            state
                .rendered
                .as_ref()
                .is_some_and(|(old, _)| *old == generation)
                && state.preset.as_deref() == Some(field.0.as_str())
        })
        .map(|(id, _)| id);
    if let Some(entity) = retained_name {
        commands.entity(entity).remove::<ChildOf>();
    }
    if let Some(field) = retained {
        commands.entity(field).remove::<ChildOf>();
    }
    for entity in &windows {
        commands.entity(entity).despawn();
    }
    let root = commands
        .spawn((
            Window,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("outfit"),
            GlobalZIndex(175),
            Node {
                position_type: PositionType::Absolute,
                left: percent(15.),
                top: percent(8.),
                width: px(super::otui::OUTFIT[0]),
                height: px(super::otui::OUTFIT[1]),
                max_height: percent(96.),
                row_gap: px(4.),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                padding: UiRect {
                    left: px(16.),
                    right: px(16.),
                    top: px(36.),
                    bottom: px(16.),
                },
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("outfit", 0),
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
        ))
        .id();
    let title = group(
        &mut commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            top: px(2.),
            left: px(3.),
            right: px(3.),
            height: px(21.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    );
    commands
        .entity(title)
        .try_insert((
            source::DialogCaption,
            Pickable::IGNORE,
            BackgroundColor(Color::srgba_u8(0, 0, 0, 48)),
        ))
        .with_child(source::text(
            caption("Customise Character"),
            source::font(skin.font.clone(), false),
        ));
    let body = group(
        &mut commands,
        root,
        Node {
            height: px(487.),
            flex_shrink: 0.,
            column_gap: px(4.),
            ..default()
        },
    );
    let left = group(
        &mut commands,
        body,
        Node {
            width: px(469.),
            row_gap: px(4.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let top = layout::panel(&mut commands, &skin, left, "Preview", 469., 220., true);
    let controls = group(
        &mut commands,
        top,
        Node {
            width: px(118.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            ..default()
        },
    );
    let scene = group(
        &mut commands,
        top,
        Node {
            width: px(335.),
            height: px(189.),
            overflow: Overflow::clip(),
            border: px(1.).all(),
            ..default()
        },
    );
    commands.entity(scene).try_insert((
        Name::new("outfit.preview"),
        BorderColor::all(Color::srgb_u8(34, 34, 34)),
        BackgroundColor(Color::srgb_u8(72, 72, 72)),
    ));
    let bottom = group(
        &mut commands,
        left,
        Node {
            height: px(263.),
            column_gap: px(4.),
            ..default()
        },
    );
    let settings = layout::panel(&mut commands, &skin, bottom, "Configure", 130., 263., false);
    let appearance = layout::panel(
        &mut commands,
        &skin,
        bottom,
        "Change Appearance",
        335.,
        263.,
        false,
    );
    commands
        .entity(appearance)
        .entry::<Node>()
        .and_modify(|mut n| n.row_gap = px(2.));
    let right = group(
        &mut commands,
        body,
        Node {
            width: px(230.),
            row_gap: px(4.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let filter = layout::panel(&mut commands, &skin, right, "Filter", 230., 50., true);
    layout::checkbox(
        &mut commands,
        &skin,
        filter,
        Action {
            generation,
            kind: Kind::Gallery(gallery::Action::Ownership),
        },
        "Only mine",
        !state.gallery.all,
        true,
    );
    if let Some(field) = retained {
        commands.entity(filter).add_child(field);
    } else {
        search::build(&mut commands, &skin, filter, &state.search);
    }
    let list = group(
        &mut commands,
        right,
        Node {
            height: px(433.),
            border: px(1.).all(),
            ..default()
        },
    );
    commands.entity(list).try_insert((
        Name::new("outfit.catalogue"),
        BorderColor::all(Color::srgb_u8(34, 34, 34)),
        BackgroundColor(Color::srgb_u8(72, 72, 72)),
    ));
    let catalogue_area = group(
        &mut commands,
        list,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            margin: UiRect::right(px(super::otui::SCROLL_W)),
            flex_direction: FlexDirection::Column,
            row_gap: px(2.),
            overflow: Overflow::scroll_y(),
            ..default()
        },
    );
    commands.entity(catalogue_area).try_insert((
        bevy::ui_widgets::ScrollArea,
        ScrollPosition::default(),
        super::install::RememberScroll(
            "outfit",
            if state.presets_tab {
                5
            } else if state.mount_tab {
                4
            } else {
                3
            },
        ),
    ));
    super::hud_panes::scroll::spawn(&mut commands, list, None, catalogue_area);
    let labels = outfit_labels(&panel);
    let tabs = group(
        &mut commands,
        appearance,
        Node {
            height: px(86.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(2.),
            padding: px(4.).all(),
            ..default()
        },
    );
    commands
        .entity(tabs)
        .try_insert(BackgroundColor(Color::srgb_u8(72, 72, 72)));
    let current_outfit = labels
        .get(panel.fields[0].as_str())
        .cloned()
        .unwrap_or_else(|| appearance_name(&panel.fields[0]));
    let current_mount = if panel.fields[2].is_empty() {
        caption("No mount").to_owned()
    } else {
        appearance_name(&panel.fields[2])
    };
    for (kind, label, value, active) in [
        (
            Kind::PresetsTab,
            "Preset",
            state.preset.as_deref().unwrap_or("-"),
            state.presets_tab,
        ),
        (
            Kind::MountTab(false),
            "Outfit",
            current_outfit.as_str(),
            !state.presets_tab && !state.mount_tab,
        ),
        (
            Kind::MountTab(true),
            "Mount",
            current_mount.as_str(),
            !state.presets_tab && state.mount_tab,
        ),
    ] {
        // The tab label and selected value are distinct. Riding has its own checkbox.
        let id = button(&mut commands, &skin, tabs, generation, kind, caption(label));
        commands.entity(id).entry::<Node>().and_modify(|mut node| {
            node.justify_content = JustifyContent::SpaceBetween;
            node.padding = UiRect::horizontal(px(6.));
        });
        let value_cell = commands
            .spawn((
                Pickable::IGNORE,
                BackgroundColor(Color::srgb_u8(72, 72, 72)),
                BorderColor::all(Color::srgb_u8(39, 39, 39)),
                Node {
                    width: px(213.),
                    height: px(18.),
                    border: px(1.).all(),
                    overflow: Overflow::clip(),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ))
            .with_child(source::text(
                value.to_owned(),
                source::font(skin.font.clone(), true),
            ))
            .id();
        commands.entity(id).add_child(value_cell);
        if active {
            mark_selected(&mut commands, id);
        }
    }
    if !state.mount_tab && !state.presets_tab {
        for key in outfits(&panel).into_iter().filter(|key| {
            search::matches(key, &state.search)
                || labels[*key]
                    .to_lowercase()
                    .contains(state.search.to_lowercase().trim())
        }) {
            let name = &labels[key];
            let option = button(
                &mut commands,
                &skin,
                catalogue_area,
                generation,
                Kind::Outfit(key.into()),
                name,
            );
            if panel.fields[0] == key {
                mark_selected(&mut commands, option);
            }
        }
    }
    if let Some(catalogue) = &panel.catalogue {
        let permitted = catalogue
            .outfits
            .iter()
            .find(|o| o.key == panel.fields[0])
            .map_or(0, |o| o.permitted_addons);
        for bit in [1, 2] {
            let enabled = permitted & bit != 0;
            let checked = panel.fields[1].parse::<u8>().unwrap_or(0) & bit != 0;
            layout::checkbox(
                &mut commands,
                &skin,
                settings,
                Action {
                    generation,
                    kind: Kind::Addon(bit),
                },
                &format!("{} {bit}", caption("Addon")),
                checked,
                enabled,
            );
        }
        let parts = group(
            &mut commands,
            appearance,
            Node {
                justify_content: JustifyContent::Center,
                column_gap: px(0.),
                flex_shrink: 0.,
                ..default()
            },
        );
        let part = state.colour_part;
        for (index, label) in PARTS.iter().enumerate() {
            let label = caption(label);
            let caption = if part == index {
                format!("[{label}]")
            } else {
                label.to_string()
            };
            button(
                &mut commands,
                &skin,
                parts,
                generation,
                Kind::ColourPart(index),
                &caption,
            );
        }
        let selected = panel.fields[3]
            .split(',')
            .nth(part)
            .and_then(|v| v.parse::<usize>().ok());
        let palette = group(
            &mut commands,
            appearance,
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(19, 15.),
                column_gap: px(2.),
                row_gap: px(2.),
                align_self: AlignSelf::Center,
                flex_shrink: 0.,
                ..default()
            },
        );
        for (index, rgb) in catalogue.palette.iter().enumerate() {
            let cell = commands
                .spawn((
                    Name::new(format!("{} {index}", PARTS[part])),
                    bevy::ui_widgets::Button,
                    Action {
                        generation,
                        kind: Kind::Colour(part, index),
                    },
                    Node {
                        width: px(15.),
                        height: px(15.),
                        border: UiRect::all(px(2.)),
                        ..default()
                    },
                    BorderColor::all(if selected == Some(index) {
                        Color::WHITE
                    } else {
                        Color::srgb_u8(22, 22, 22)
                    }),
                    BackgroundColor(Color::srgb_u8(rgb[0], rgb[1], rgb[2])),
                ))
                .observe(activate)
                .id();
            commands.entity(palette).add_child(cell);
        }
        if state.mount_tab && !state.presets_tab {
            let no_mount = button(
                &mut commands,
                &skin,
                catalogue_area,
                generation,
                Kind::Mount(String::new()),
                "No mount",
            );
            if panel.fields[2].is_empty() {
                mark_selected(&mut commands, no_mount);
            }
        }
        let riding = state.preset_riding.or_else(|| play.link.riding());
        layout::checkbox(
            &mut commands,
            &skin,
            settings,
            Action {
                generation,
                kind: Kind::Riding,
            },
            "Ride",
            riding.unwrap_or(false),
            riding.is_some(),
        );
        if state.mount_tab && !state.presets_tab {
            for key in catalogue
                .mounts
                .iter()
                .filter(|key| search::matches(key, &state.search))
            {
                let option = button(
                    &mut commands,
                    &skin,
                    catalogue_area,
                    generation,
                    Kind::Mount(key.clone()),
                    &appearance_name(key),
                );
                if &panel.fields[2] == key {
                    mark_selected(&mut commands, option);
                }
            }
        }
    }
    if let Some(art) = &state.artwork {
        state.metadata = art.mounts.clone();
    }
    if !state.presets_tab {
        heading(&mut commands, &skin, catalogue_area, "Familiar");
        familiar::build(
            &mut commands,
            &skin,
            catalogue_area,
            generation,
            &state.familiar,
            &state.search,
        );
        gallery::build(
            &mut commands,
            &skin,
            catalogue_area,
            generation,
            &state,
            &panel,
        );
    }
    heading(&mut commands, &skin, catalogue_area, "Presets");
    presets::build(
        &mut commands,
        &skin,
        catalogue_area,
        generation,
        &owner,
        state.preset.as_deref(),
        retained_name,
    );
    if panel.preview().is_some() {
        let handle = state
            .image
            .get_or_insert_with(|| images.add(Image::default()))
            .clone();
        let picture = commands
            .spawn((
                ImageNode::new(handle),
                Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Start,
                    position_type: PositionType::Absolute,
                    left: px(7.),
                    top: px(-63.),
                    width: px(192.),
                    height: px(192.),
                    ..default()
                },
            ))
            .id();
        state.gallery.attach_title(&mut commands, &skin, picture);
        commands.entity(scene).add_child(picture);
        if let Some(message) = &state.art_error {
            let label = commands
                .spawn(source::button_caption(
                    caption(message).to_owned(),
                    skin.font.clone(),
                ))
                .id();
            commands.entity(settings).add_child(label);
        }
    }
    layout::portrait_controls(&mut commands, &skin, scene, generation, &state);
    let layers = state.playback.layers;
    for (action, label, checked) in [
        (
            Kind::Preview(animation::Control::Floor),
            if layers.floor {
                "Hide floor"
            } else {
                "Show floor"
            },
            layers.floor,
        ),
        (
            Kind::Preview(animation::Control::Character),
            if layers.character {
                "Hide character"
            } else {
                "Show character"
            },
            layers.character,
        ),
        (
            Kind::Preview(animation::Control::Mount),
            if layers.mount {
                "Hide mount"
            } else {
                "Show mount"
            },
            layers.mount,
        ),
        (Kind::Bars, "Show bars", state.show_bars),
    ] {
        layout::checkbox(
            &mut commands,
            &skin,
            controls,
            Action {
                generation,
                kind: action,
            },
            label,
            checked,
            true,
        );
    }
    let separator = group(
        &mut commands,
        root,
        Node {
            height: px(2.),
            flex_shrink: 0.,
            border: UiRect::bottom(px(1.)),
            margin: UiRect::bottom(px(6.)),
            ..default()
        },
    );
    commands.entity(separator).try_insert((
        BorderColor::all(Color::srgb_u8(112, 112, 112)),
        BackgroundColor(Color::srgb_u8(31, 31, 31)),
    ));
    let footer = group(
        &mut commands,
        root,
        Node {
            column_gap: px(4.),
            height: px(20.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
        },
    );
    let preview = commands
        .spawn(source::button_caption(
            format!(
                "{}: {} / {}\n{}",
                caption("Preview"),
                labels
                    .get(panel.fields[0].as_str())
                    .cloned()
                    .unwrap_or_else(|| appearance_name(&panel.fields[0])),
                if panel.fields[2].is_empty() {
                    caption("No mount").to_owned()
                } else {
                    format!(
                        "{}: {}",
                        caption("Mount"),
                        appearance_name(&panel.fields[2])
                    )
                },
                caption(&panel.feedback)
            ),
            skin.font.clone(),
        ))
        .id();
    commands.entity(preview).try_insert(Node {
        flex_grow: 1.,
        min_width: px(0.),
        ..default()
    });
    commands.entity(footer).add_child(preview);
    button(&mut commands, &skin, footer, generation, Kind::Ok, "OK");
    button(
        &mut commands,
        &skin,
        footer,
        generation,
        Kind::Close,
        "Cancel",
    );
    state.dirty = false;
    state.playback.invalidate();
    state.rendered = Some((generation, panel));
}
#[path = "../../features/0025-appearance/preview.rs"]
pub(super) mod preview;
#[cfg(test)]
mod tests;
