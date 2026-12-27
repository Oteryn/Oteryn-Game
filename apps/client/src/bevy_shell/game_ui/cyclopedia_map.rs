//! Capability-57 exploration: confirmed area/subarea footprints and visible POIs.
mod captions;
mod terrain;
use super::{GameModal, modal::ModalGuard};
use crate::bevy_shell::{
    owner::{HostOwner, Phase},
    ui::Skins,
};
use crate::play::feature_local_minimap::input::{AtlasFlag, AtlasFlagIcon};
use bevy::{
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui_widgets::{Activate, TextInput},
};
use oteryn_client_ui::cyclopedia_map::{
    Intent, Panel, atlas_view, discovery_speed_tooltip, region_atlas_text,
};
use oteryn_client_ui::localization::{Language, current};
use oteryn_client_ui_bevy as source;

#[derive(Resource, Default)]
struct State {
    language: Language,
    flags: Vec<AtlasFlag>,
    hidden_flags: u8,
    surface: bool,
    chosen_surface: Option<bool>,
    no_satellite: Option<([u16; 4], i8)>,
    faded: u8,
    generation: u64,
    root: Option<Entity>,
    controls: Option<Entity>,
    snapshot: Option<Panel>,
    serial: u64,
    /// A pressed Donate button (its window serial), sent once the gold editor settled.
    donate: Option<u64>,
}
#[derive(Component, Clone, Copy)]
struct Action {
    generation: u64,
    serial: u64,
    kind: Kind,
}
/// The donation gold the Donate button sends; the session keeps the last submitted amount.
#[derive(Component)]
struct Donation;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flag(u8),
    ShowFlags,
    RaidWarnings,
    Surface,
    Opacity,
    Atlas(usize),
    Explore(Intent),
    /// Cycles the floors present in the confirmed exploration result and region atlas.
    Floor {
        previous: bool,
    },
    Close,
}

#[derive(Component)]
struct AtlasViewport;

fn atlas_pane(commands: &mut Commands, parent: Entity, mut node: Node) -> Entity {
    node.overflow = Overflow::clip();
    let frame = commands.spawn((ChildOf(parent), node)).id();
    let area = commands
        .spawn((
            ChildOf(frame),
            bevy::ui_widgets::ScrollArea,
            ScrollPosition::default(),
            Node {
                width: percent(100.),
                height: percent(100.),
                padding: UiRect::right(px(18.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    super::hud_panes::scroll::spawn(commands, frame, None, area);
    area
}

// Keep the server projection in its native coordinates, including flags and markers.
fn fit_canvas(
    viewports: Query<(&ComputedNode, &Children), With<AtlasViewport>>,
    mut transforms: Query<&mut UiTransform>,
) {
    for (node, children) in &viewports {
        let size = node.size() * node.inverse_scale_factor();
        let scale = (size.x / 640.).min(size.y / 480.).max(0.001);
        for child in children.iter() {
            if let Ok(mut transform) = transforms.get_mut(child)
                && transform.scale != Vec2::splat(scale)
            {
                transform.scale = Vec2::splat(scale);
            }
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, fit_canvas);
    app.add_message::<bevy::input::keyboard::KeyboardInput>()
        .init_resource::<State>()
        .init_resource::<terrain::Cache>()
        .add_systems(Update, (escape, project, terrain::project).chain())
        .add_systems(PostUpdate, donate.after(bevy::text::EditableTextSystems));
}
fn escape(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    // Every message is read, so an earlier press cannot close the window later.
    let pressed = events
        .read()
        .filter(|event| {
            event.key_code == KeyCode::Escape
                && event.state == bevy::input::ButtonState::Pressed
                && !event.repeat
        })
        .count()
        > 0;
    if pressed
        && !owner.modal_active()
        && state.root.is_some_and(|root| guard.allows(root))
        && let Some(play) = &owner.play
    {
        play.link.cyclopedia_atlas_close();
    }
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if action.kind == Kind::Close && action.generation == owner.generation() {
        // Pages that are still loading redraw the window; Close must not wait for them.
        play.link.cyclopedia_atlas_close();
        return;
    }
    let panel = play.link.cyclopedia_map_panel();
    if action.generation != owner.generation()
        || action.serial != state.serial
        || !panel.geometry.open
    {
        return;
    }
    let Some(displayed) = &state.snapshot else {
        return;
    };
    match action.kind {
        Kind::Atlas(page @ (12 | 13)) => {
            play.link.cyclopedia_atlas_page(displayed, page == 12);
            return;
        }
        Kind::Explore(Intent::AtlasNext) => {
            play.link.cyclopedia_map_atlas_next(displayed);
            return;
        }
        _ => {}
    }
    if displayed != &panel {
        return;
    }
    match action.kind {
        Kind::Flag(index) => {
            state.hidden_flags ^= 1 << index;
            state.snapshot = None;
        }
        Kind::ShowFlags => {
            state.hidden_flags = 0;
            state.snapshot = None;
        }
        Kind::Surface => {
            if panel.geometry.floor > 7
                || panel.geometry.bounds.is_some_and(|bounds| {
                    state.no_satellite == Some((bounds, panel.geometry.floor))
                })
            {
                return;
            }
            state.chosen_surface = Some(!state.surface);
            state.surface = !state.surface;
            state.snapshot = None;
        }
        Kind::Opacity => {
            if !state.surface || panel.geometry.floor >= 7 {
                return;
            }
            state.faded = (state.faded + 25) % 125;
            state.snapshot = None;
        }
        Kind::RaidWarnings => play.link.cyclopedia_raid_warnings_refresh(true),
        Kind::Close => {}
        Kind::Atlas(index) => play.link.cyclopedia_atlas_action(index),
        Kind::Floor { previous } => play.link.cyclopedia_map_floor(previous),
        Kind::Explore(Intent::Donate) => state.donate = Some(state.serial),
        Kind::Explore(intent) => play.link.cyclopedia_map_request(intent),
    }
}
/// Sends a pressed Donate once pending edits and a pending paste reached the gold editor.
fn donate(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    donation: Query<(Entity, &EditableText), With<Donation>>,
) {
    let Some(serial) = state.donate else {
        return;
    };
    let Ok((field, gold)) = donation.single() else {
        state.donate = None;
        return;
    };
    if gold.pending_paste.is_some()
        || gold
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        return;
    }
    let Some(play) = &owner.play else {
        state.donate = None;
        return;
    };
    let panel = play.link.cyclopedia_map_panel();
    if serial != state.serial
        || state.generation != owner.generation()
        || owner.modal_active()
        || !guard.allows(field)
        || !panel.geometry.open
    {
        state.donate = None;
        return;
    }
    // A map update since the press redraws the window first; the press waits for that redraw.
    if state.snapshot.as_ref() != Some(&panel) {
        return;
    }
    state.donate = None;
    let gold = gold.value().to_string();
    let gold = gold.trim();
    if !oteryn_client_ui::modal_dialogs::TextEditor::accepts(gold, 64) {
        return;
    }
    play.link.cyclopedia_map_edit(0, gold.to_owned());
    play.link.cyclopedia_map_request(Intent::Donate);
}
fn label(commands: &mut Commands, skins: &Skins, parent: Entity, text: impl Into<String>) {
    let child = commands
        .spawn(source::text(
            text.into(),
            source::font(skins.font.clone(), false),
        ))
        .try_insert((
            TextLayout::default(),
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(child);
}
fn remove_root(
    state: &mut State,
    commands: &mut Commands,
    focus: &mut bevy::input_focus::InputFocus,
    parents: &Query<&ChildOf>,
) {
    if let Some(root) = state.root.take() {
        let mut current = focus.get();
        while let Some(entity) = current {
            if entity == root {
                focus.clear();
                break;
            }
            current = parents.get(entity).ok().map(ChildOf::parent);
        }
        commands.entity(root).despawn();
    }
}
#[allow(clippy::too_many_arguments)] // Projection owns the retained map, donation editor, scroll and focus together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (skins, terrain_cache): (Res<Skins>, Res<terrain::Cache>),
    mut state: ResMut<State>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    parents: Query<&ChildOf>,
    donation: Query<&EditableText, With<Donation>>,
    scroll: Query<&ScrollPosition>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .and_then(|play| {
            play.link.cyclopedia_atlas_pump();
            play.link.cyclopedia_raid_warnings_refresh(false);
            play.link.cyclopedia_atlas_panel()
        });
    if state.generation != owner.generation() || panel.is_none() {
        remove_root(&mut state, &mut commands, &mut focus, &parents);
        state.snapshot = None;
        state.controls = None;
        state.donate = None;
        state.flags.clear();
        state.hidden_flags = 0;
        state.surface = false;
        state.chosen_surface = None;
        state.no_satellite = None;
        state.faded = 0;
        state.generation = owner.generation();
    }
    let Some(panel) = panel else {
        return;
    };
    let missing = panel
        .geometry
        .bounds
        .is_some_and(|bounds| state.no_satellite == Some((bounds, panel.geometry.floor)));
    if panel.geometry.floor > 7 || missing {
        state.surface = false;
    } else if panel.geometry.bounds.is_some() {
        state.surface = state.chosen_surface.unwrap_or_else(|| {
            terrain_cache.root.is_some() || std::env::var_os(crate::map::ASSET_DIR_ENV).is_some()
        });
    }
    let flags = panel
        .geometry
        .bounds
        .and_then(|bounds| {
            Some(
                owner
                    .play
                    .as_ref()?
                    .view
                    .atlas_flags(bounds, panel.geometry.floor),
            )
        })
        .unwrap_or_default();
    if state.language == current()
        && state.snapshot.as_ref() == Some(&panel)
        && state.flags == flags
    {
        return;
    }
    // Let queued edits reach the old editor before preserving its draft and replacing it.
    let gold = state.root.and_then(|_| donation.single().ok());
    if gold.is_some_and(|gold| gold.pending_paste.is_some() || !gold.pending_edits.is_empty()) {
        return;
    }
    state.flags = flags;
    // The typed gold survives a redraw of the same window; only Donate submits it.
    let draft = gold.map(|gold| gold.value().to_string());
    remove_root(&mut state, &mut commands, &mut focus, &parents);
    let pressed = state.donate == Some(state.serial);
    state.serial = state.serial.wrapping_add(1);
    // A Donate pressed in the replaced window stays armed for the redrawn one.
    state.donate = pressed.then_some(state.serial);
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("cyclopedia_map"),
            GlobalZIndex(165),
            bevy::input_focus::tab_navigation::TabGroup {
                order: 3,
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
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(crate::bevy_shell::game_ui::otui::BOSS_W),
                max_width: percent(96.),
                height: px(crate::bevy_shell::game_ui::otui::BOSS_H),
                max_height: percent(94.),
                overflow: Overflow::clip(),
                padding: UiRect {
                    top: px(34.),
                    bottom: px(10.),
                    left: px(14.),
                    right: px(14.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(
        &mut commands,
        &skins,
        window,
        owner.generation(),
        Subject::Map,
    );
    source::dialog_caption(
        &mut commands,
        window,
        captions::caption("Cyclopedia Map"),
        skins.font.clone(),
    );
    let body = commands
        .spawn((
            ChildOf(window),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                column_gap: px(10.),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let controls = atlas_pane(
        &mut commands,
        body,
        Node {
            width: px(184.),
            flex_shrink: 0.,
            ..default()
        },
    );
    if let Some(pos) = state.controls.and_then(|e| scroll.get(e).ok()) {
        commands.entity(controls).try_insert(pos.clone());
    }
    state.controls = Some(controls);
    let right = commands
        .spawn((
            ChildOf(body),
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                overflow: Overflow::clip(),
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    let viewport = commands
        .spawn((
            ChildOf(right),
            AtlasViewport,
            Node {
                width: percent(100.),
                flex_basis: px(0.),
                min_height: px(0.),
                flex_grow: 1.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    let details = atlas_pane(
        &mut commands,
        right,
        Node {
            height: if panel.geometry.bounds.is_some() {
                px(78.)
            } else {
                percent(50.)
            },
            ..default()
        },
    );
    let bar = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            flex_shrink: 0.,
            column_gap: px(4.),
            row_gap: px(3.),
            width: percent(100.),
            ..default()
        })
        .id();
    commands.entity(controls).add_child(bar);
    for (caption, kind) in [
        (
            if state.surface {
                "Surface view"
            } else {
                "Map view"
            },
            Kind::Surface,
        ),
        (
            [
                "Background floors: 100%",
                "Background floors: 75%",
                "Background floors: 50%",
                "Background floors: 25%",
                "Background floors: 0%",
            ][usize::from(state.faded / 25)],
            Kind::Opacity,
        ),
        ("Red squares", Kind::Flag(0)),
        ("Blue squares", Kind::Flag(1)),
        ("Green squares", Kind::Flag(2)),
        ("Yellow squares", Kind::Flag(3)),
        ("Quest crosses", Kind::Flag(4)),
        ("Personal crosses", Kind::Flag(5)),
        ("Show all flags", Kind::ShowFlags),
        ("Regions", Kind::Atlas(0)),
        ("Previous area", Kind::Atlas(1)),
        ("Next area", Kind::Atlas(2)),
        ("Subareas", Kind::Atlas(3)),
        ("Load footprint", Kind::Atlas(5)),
        ("Previous floor", Kind::Atlas(7)),
        ("Next floor", Kind::Atlas(6)),
        ("Previous exploration floor", Kind::Floor { previous: true }),
        ("Next exploration floor", Kind::Floor { previous: false }),
        ("Previous page", Kind::Atlas(13)),
        ("Next page", Kind::Atlas(12)),
        ("Exploration status", Kind::Explore(Intent::Query)),
        ("Start exploration", Kind::Explore(Intent::Start)),
        ("Find POI", Kind::Explore(Intent::Find)),
        ("Reset POIs", Kind::Explore(Intent::Shuffle)),
        ("Donate", Kind::Explore(Intent::Donate)),
        ("Region atlas", Kind::Explore(Intent::RegionAtlas)),
        ("Next atlas page", Kind::Explore(Intent::AtlasNext)),
        ("Raid warnings", Kind::RaidWarnings),
        ("Close", Kind::Close),
    ] {
        if kind == Kind::RaidWarnings && !panel.raid_warnings.selected {
            continue;
        }
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 164.),
                Action {
                    generation: owner.generation(),
                    serial: state.serial,
                    kind,
                },
            ))
            .try_insert(Node {
                width: px(164.),
                min_height: px(24.),
                padding: UiRect::axes(px(3.), px(2.)),
                border: UiRect::all(px(1.)),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            })
            .observe(activate)
            .id();
        if kind != Kind::Close && (!panel.selected || panel.pending || panel.speed_pending)
            || kind == Kind::RaidWarnings && panel.raid_warnings.pending
            || kind == Kind::Surface && (panel.geometry.floor > 7 || missing)
            || kind == Kind::Opacity && (!state.surface || panel.geometry.floor >= 7)
        {
            commands
                .entity(button)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        commands
            .spawn((
                ChildOf(button),
                source::text(
                    captions::caption(caption),
                    source::font(skins.font.clone(), false),
                ),
                source::ButtonCaption,
                Node {
                    max_width: percent(100.),
                    ..default()
                },
            ))
            .try_insert(TextLayout::justify(Justify::Center));
        commands.entity(bar).add_child(button);
    }
    label(
        &mut commands,
        &skins,
        controls,
        captions::caption("Donation gold (1-10000000)"),
    );
    let mut gold = EditableText::new(draft.as_deref().unwrap_or(&panel.fields[0]));
    gold.max_characters = Some(64);
    gold.visible_lines = Some(1.);
    let field = commands
        .spawn((
            Donation,
            TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            gold,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::default(),
            TextCursorStyle::default(),
            Node {
                width: px(164.),
                flex_shrink: 0.,
                min_height: px(26.),
                padding: px(4.).all(),
                ..default()
            },
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    commands.entity(controls).add_child(field);
    label(
        &mut commands,
        &skins,
        details,
        if !panel.selected {
            captions::caption("Unavailable in this session").to_owned()
        } else if current() == Language::Pl {
            captions::details(&panel)
        } else {
            format!(
                "{}\n{}\n{}",
                atlas_view::text(&panel),
                region_atlas_text(&panel),
                panel.feedback
            )
        },
    );
    if panel.selected && (panel.map.is_some() || panel.speed_unavailable) && !panel.speed_pending {
        label(
            &mut commands,
            &skins,
            details,
            discovery_speed_tooltip(&panel),
        );
    }
    if let Some(message) = panel.raid_warnings.feedback {
        label(&mut commands, &skins, details, captions::feedback(message));
    } else if let Some(warnings) = &panel.raid_warnings.confirmed {
        let caption = if warnings.is_empty() {
            "No active raid warnings"
        } else {
            "Raid warnings: orange for areas, red for subareas"
        };
        label(&mut commands, &skins, details, captions::caption(caption));
    }
    let drawing = atlas_view::project(&panel);
    label(
        &mut commands,
        &skins,
        details,
        captions::map_heading(&panel, drawing.caption),
    );
    let canvas = commands
        .spawn((
            Node {
                width: px(640.),
                height: px(480.),
                min_height: px(480.),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    commands.entity(viewport).add_child(canvas);
    if let Some(bounds) = panel.geometry.bounds {
        commands.spawn((
            ChildOf(canvas),
            terrain::Terrain {
                bounds,
                floor: panel.geometry.floor,
                surface: state.surface,
                opacity: 100 - state.faded,
            },
            Node {
                position_type: PositionType::Absolute,
                width: px(640.),
                height: px(480.),
                ..default()
            },
        ));
    }
    let colors = [
        Color::srgb(0.25, 0.45, 0.3),
        Color::srgb(0.4, 0.4, 0.6),
        Color::srgb(0.6, 0.4, 0.3),
        Color::srgb(0.3, 0.5, 0.6),
        Color::srgb(0.6, 0.5, 0.3),
        Color::srgb(0.5, 0.3, 0.5),
    ];
    for rect in drawing.rects {
        use atlas_view::RaidWarningLayer;
        let [x, y, w, h] = rect.bounds;
        let (name, color) = match rect.warning {
            Some(RaidWarningLayer::Area) => {
                ("Area raid warning", Color::srgba(1., 0.5, 0.05, 0.60))
            }
            Some(RaidWarningLayer::Subarea) => {
                ("Subarea raid warning", Color::srgba(0.95, 0.12, 0.08, 0.75))
            }
            None => (
                "Cyclopedia footprint",
                colors[usize::from(rect.color)].with_alpha(0.32),
            ),
        };
        let cell = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x as f32),
                    top: px(y as f32),
                    width: px(w as f32),
                    height: px(h as f32),
                    ..default()
                },
                Name::new(name),
                BackgroundColor(color),
            ))
            .id();
        commands.entity(canvas).add_child(cell);
    }
    if let Some([left, top, right, bottom]) = panel.geometry.bounds {
        let (w, h) = (u32::from(right - left) + 1, u32::from(bottom - top) + 1);
        let (num, den) = if w * 400 >= h * 600 {
            (600, w)
        } else {
            (400, h)
        };
        let (ox, oy) = (
            16 + (600 - w * num / den) / 2,
            66 + (400 - h * num / den) / 2,
        );
        for (x, y, icon, name) in &state.flags {
            let filter = flag_filter(*icon);
            if state.hidden_flags & (1 << filter) != 0 {
                continue;
            }
            let left = (ox + u32::from(x - left) * num / den) as f32;
            let top = (oy + u32::from(y - top) * num / den) as f32;
            spawn_flag(&mut commands, canvas, &skins, [left, top], *icon, name);
        }
    }
    for [x, y] in drawing.points {
        let point = commands
            .spawn((
                source::text("◆", source::font(skins.font.clone(), false)),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(x as f32),
                    top: px(y as f32),
                    ..default()
                },
            ))
            .id();
        commands
            .entity(point)
            .try_insert(TextColor(Color::srgb(1., 0.85, 0.1)));
        commands.entity(canvas).add_child(point);
    }
    label(
        &mut commands,
        &skins,
        details,
        captions::caption(
            "Yellow diamonds: server-visible POIs. Exploration status refers to your current location, independently of the selected area.",
        ),
    );
    state.root = Some(root);
    state.language = current();
    state.snapshot = Some(panel);
}
fn spawn_flag(
    commands: &mut Commands,
    canvas: Entity,
    skins: &Skins,
    [left, top]: [f32; 2],
    icon: AtlasFlagIcon,
    name: &str,
) {
    let symbol = match icon {
        AtlasFlagIcon::Local(id) => {
            super::satellite_map::spawn_local_marker(
                commands,
                canvas,
                skins,
                [left, top],
                id,
                name,
            );
            return;
        }
        AtlasFlagIcon::Quest => "✚",
        AtlasFlagIcon::Personal => "×",
    };
    commands
        .spawn((
            ChildOf(canvas),
            source::text(
                format!("{symbol} {name}"),
                source::font(skins.font.clone(), false),
            ),
            Node {
                position_type: PositionType::Absolute,
                left: px(left),
                top: px(top),
                ..default()
            },
        ))
        .try_insert(TextColor(Color::srgb(1., 0., 0.)));
}

fn flag_filter(icon: AtlasFlagIcon) -> u8 {
    match icon {
        AtlasFlagIcon::Quest => 4,
        AtlasFlagIcon::Personal => 5,
        AtlasFlagIcon::Local(id @ 0..=3) => id,
        // The four legacy filters still group additional local icons under Tick.
        AtlasFlagIcon::Local(_) => 0,
    }
}

#[cfg(test)]
mod tests;
