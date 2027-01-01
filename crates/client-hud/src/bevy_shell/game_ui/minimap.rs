//! Sidebar projection of the existing Scene minimap, rendered through an upstream image target.
mod mark_menu;
mod markers;
pub mod mouse;
pub mod strips;
use super::{
    super::{
        owner::HostOwner,
        ui::{
            Skins,
            window_layout::{self, Scaled},
        },
    },
    GameRegions, art,
    shared::{MINIMAP_SIZE as SIZE, MINIMAP_TARGET_SIZE as TARGET_SIZE},
};
use crate::bevy_shell::hints::Hint;
use crate::bevy_shell::ui::sheet;
use crate::scene::Scene;
use bevy::{
    camera::{RenderTarget, visibility::RenderLayers},
    picking::hover::Hovered,
    prelude::*,
    render::render_resource::TextureFormat,
    ui::RelativeCursorPosition,
};
use oteryn_client_ui_bevy as source;
#[derive(Resource)]
pub struct State {
    pub image: Handle<Image>,
    panel: Option<Entity>,
    pub generation: Option<u64>,
}
#[derive(Component)]
pub struct MiniImage(pub u64);
#[derive(Component)]
pub struct CaptionImage;
/// The minimap with its controls, under the mouse or not.
#[derive(Component)]
struct Panel;
/// A control the original map does not have: it shows while the mouse is over the minimap.
#[derive(Component)]
#[require(Visibility::Hidden)]
pub struct UnderMouse;
pub mod subarea;
pub fn install(app: &mut App) {
    markers::install(app);
    app.add_systems(Startup, setup.after(super::setup))
        .add_systems(
            Update,
            (
                project,
                shortcuts,
                camera_label,
                strips::update,
                caption,
                subarea::project,
                mark_menu::hints,
                under_mouse,
            )
                .chain(),
        );
}
pub fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let image = images.add(Image::new_target_texture(
        TARGET_SIZE.x,
        TARGET_SIZE.y,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.spawn((
        Camera2d,
        Camera {
            order: -1,
            ..default()
        },
        RenderTarget::Image(image.clone().into()),
        RenderLayers::layer(2),
    ));
    commands.insert_resource(State {
        image,
        panel: None,
        generation: None,
    });
}
pub fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    regions: Res<GameRegions>,
    skins: Res<Skins>,
    strips: Option<Res<art::MapStrips>>,
) {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if state.generation == generation {
        return;
    }
    if let Some(panel) = state.panel.take() {
        commands.entity(panel).despawn();
    }
    state.generation = generation;
    let Some(generation) = generation else {
        return;
    };
    let zoom = owner.settings.preferences.minimap_zoom;
    if let Some(play) = &mut owner.play
        && let Err(error) = play.view.set_minimap_zoom(zoom)
    {
        owner.report_failure(format!("Minimap zoom failed: {error}"));
    }
    // OTClient 4.2 minimap: a 115x111 framed viewport, the 43x43 rose at the top right and
    // the layer and zoom buttons below the rose.
    let panel = commands
        .spawn((
            // A floating minimap follows its own window zoom.
            Scaled {
                height: Some(VIEWPORT.y),
                ..default()
            },
            sheet::styled(
                "Minimap",
                Node {
                    width: percent(100.),
                    height: px(VIEWPORT.y),
                    flex_shrink: 0.,
                    // The dock already contributes two pixels on each side.
                    margin: UiRect::top(px(otui::MAP_TOP - 2.)),
                    padding: UiRect::left(px(otui::MAP_LEFT - 2.)),
                    column_gap: px(ROSE_LEFT),
                    ..default()
                },
            ),
        ))
        .id();
    let viewport = commands
        .spawn((
            Scaled {
                width: Some(VIEWPORT.x),
                height: Some(VIEWPORT.y),
                ..default()
            },
            sheet::styled(
                "Minimap viewport",
                Node {
                    width: px(VIEWPORT.x),
                    height: px(VIEWPORT.y),
                    border: UiRect::all(px(otui::MAP_BORDER)),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            BorderColor {
                top: Color::BLACK,
                left: Color::BLACK,
                right: Color::srgb_u8(106, 106, 106),
                bottom: Color::srgb_u8(106, 106, 106),
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    // The rendered map keeps its full size, so clicks and drags map 1:1 to camera pixels; the
    // viewport crops its edges to the size of the original.
    let image = commands
        .spawn((
            MiniImage(generation),
            // Its own menu and Ctrl+wheel (the floor) replace those of the window around it.
            (window_layout::ContentMenu, window_layout::ContentWheel),
            mouse::DragState::default(),
            ImageNode {
                rect: Some(Rect::from_corners(Vec2::ZERO, SIZE.as_vec2())),
                ..ImageNode::new(state.image.clone())
            },
            RelativeCursorPosition::default(),
            Hovered::default(),
            Hint::default(),
            Scaled {
                width: Some(SIZE.x as f32),
                height: Some(SIZE.y as f32),
                ..default()
            },
            sheet::styled(
                "minimap.map",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(-CROP.x / MAP_INNER.x * 100.),
                    top: percent(-CROP.y / MAP_INNER.y * 100.),
                    width: px(SIZE.x as f32),
                    height: px(SIZE.y as f32),
                    ..default()
                },
            ),
        ))
        .observe(click)
        .observe(mark_menu::open)
        .observe(mouse::press)
        .observe(mouse::drag)
        .observe(mouse::drag_end)
        .observe(mouse::cancel)
        .observe(mouse::scroll)
        .id();
    commands.entity(viewport).add_child(image);
    let clock = commands
        .spawn((
            ClockLabel,
            UnderMouse,
            source::text("", source::font(skins.font.clone(), true)),
            sheet::styled(
                "Minimap clock",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.7)),
        ))
        .id();
    commands.entity(viewport).add_child(clock);
    let controls = commands
        .spawn(sheet::styled(
            "minimap.controls",
            Node {
                width: px(ROSE),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(otui::ROSE_GAP),
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_children(&[viewport, controls]);
    navigation_controls(
        &mut commands,
        &skins,
        controls,
        viewport,
        generation,
        strips.as_deref(),
    );
    let caption = commands
        .spawn((
            CaptionImage,
            ImageNode::new(state.image.clone()),
            Scaled {
                width: Some(SIZE.x as f32),
                height: Some(0.),
                ..default()
            },
            sheet::styled(
                "Quest mark caption",
                Node {
                    width: px(SIZE.x as f32),
                    flex_shrink: 0.,
                    display: Display::None,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    let area = subarea::setup(&mut commands, &skins, generation);
    let sidebar = commands
        .spawn((
            Panel,
            Hovered::default(),
            sheet::styled(
                "minimap.panel",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .add_children(&[panel, area, caption])
        .id();
    commands.entity(regions.minimap).add_child(sidebar);
    state.panel = Some(sidebar);
}

fn under_mouse(
    panels: Query<&Hovered, With<Panel>>,
    mut parts: Query<&mut Visibility, With<UnderMouse>>,
) {
    let shown = if panels.iter().any(Hovered::get) {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut part in &mut parts {
        part.set_if_neq(shown);
    }
}

pub fn caption(
    owner: NonSend<HostOwner>,
    mut captions: Query<(&mut ImageNode, &mut Node, &mut Scaled), With<CaptionImage>>,
) {
    let Some(play) = &owner.play else { return };
    let height = play.view.scene().minimap_caption_height();
    for (mut image, mut node, mut scaled) in &mut captions {
        if scaled.height == Some(height) {
            continue;
        }
        scaled.height = Some(height);
        node.height = px(height);
        node.display = if height > 0. {
            Display::Flex
        } else {
            Display::None
        };
        let top = Scene::MINIMAP_CAPTION_TOP as f32;
        image.rect = Some(Rect::new(0., top, SIZE.x as f32, top + height));
    }
}

pub fn click(
    event: On<PointerClick>,
    mut nodes: Query<(&MiniImage, &RelativeCursorPosition, &mut mouse::DragState)>,
    mut owner: NonSendMut<HostOwner>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    guard: super::modal::ModalGuard,
) {
    if button_role(&owner, event.button) != bevy::picking::pointer::PointerButton::Primary
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok((node, cursor, mut drag)) = nodes.get_mut(event.entity) else {
        return;
    };
    if mouse::was_dragged(&mut drag) || node.0 != owner.generation() {
        return;
    }
    let Some(point) = image_position(cursor) else {
        return;
    };
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    focus.clear();
    play.view.drop_replaced_walks(&play.link);
    play.view.minimap_click(
        f64::from(point.x) * f64::from(SIZE.x),
        f64::from(point.y) * f64::from(SIZE.y),
    );
}

/// Convert Bevy's centred node coordinates to the full, uncropped image.
fn image_position(cursor: &RelativeCursorPosition) -> Option<Vec2> {
    let point = cursor.normalized? + Vec2::splat(0.5);
    ((0.0..1.0).contains(&point.x) && (0.0..1.0).contains(&point.y)).then_some(point)
}

#[derive(Component)]
struct NavigationControl {
    generation: u64,
    action: crate::play::MinimapNavigation,
}
/// OTClient game_minimap/minimap.otui. See OTCLIENT-LICENSE.txt.
use super::{hud::vip::menu::button_role, otui};
/// The viewport of the Tibia client is as wide as the equipment below it; OTClient's is wider.
const VIEWPORT: Vec2 = Vec2::new(108., otui::MAP_H);
const ROSE_LEFT: f32 = otui::MAP_GAP + otui::MAP_W - VIEWPORT.x;
const ROSE: f32 = otui::ROSE;
pub const TRACK: f32 = otui::TRACK_H;
const MAP_INNER: Vec2 = Vec2::new(
    VIEWPORT.x - 2. * otui::MAP_BORDER,
    VIEWPORT.y - 2. * otui::MAP_BORDER,
);
/// What the viewport crops from each side of the rendered map.
const CROP: Vec2 = Vec2::new(
    (SIZE.x as f32 - MAP_INNER.x) / 2.,
    (SIZE.y as f32 - MAP_INNER.y) / 2.,
);
fn navigation_controls(
    commands: &mut Commands,
    skins: &Skins,
    panel: Entity,
    viewport: Entity,
    generation: u64,
    strips: Option<&art::MapStrips>,
) {
    use crate::play::MinimapNavigation as Nav;
    if let Some(time) = strips.and_then(|s| s.time.as_ref()) {
        strips::clock(commands, panel, time);
    }
    let floors = strips.and_then(|s| s.floors.as_ref());
    // The rose: its eight points pan five tiles that way and its centre resumes following.
    let rose = art::fixed(commands, &skins.font, "minimap-rose", Vec2::splat(ROSE));
    let grid = commands
        .spawn(sheet::styled(
            "minimap.rose.grid",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(rose).add_child(grid);
    // The reset target sits behind the directional buttons where they overlap.
    for (name, action) in [
        ("Rose centre", Nav::Centre),
        ("Rose N", Nav::Pan(0, -5)),
        ("Rose NE", Nav::Pan(5, -5)),
        ("Rose E", Nav::Pan(5, 0)),
        ("Rose SE", Nav::Pan(5, 5)),
        ("Rose S", Nav::Pan(0, 5)),
        ("Rose SW", Nav::Pan(-5, 5)),
        ("Rose W", Nav::Pan(-5, 0)),
        ("Rose NW", Nav::Pan(-5, -5)),
    ] {
        let point = commands
            .spawn((
                sheet::styled(
                    name,
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ),
                NavigationControl { generation, action },
                bevy::ui_widgets::Button,
            ))
            .observe(navigate)
            .id();
        commands.entity(grid).add_child(point);
    }
    commands.entity(panel).add_child(rose);
    let buttons = commands
        .spawn(sheet::styled(
            "minimap.buttons",
            Node {
                width: px(ROSE),
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(
                    if floors.is_some() { 1 } else { 2 },
                    20.,
                ),
                justify_content: if floors.is_some() {
                    JustifyContent::Start
                } else {
                    JustifyContent::Center
                },
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_child(buttons);
    let float = art::fixed(commands, &skins.font, "minimap-float", Vec2::splat(20.));
    commands.entity(float).try_insert((
        Name::new("Minimap float"),
        UnderMouse,
        bevy::ui_widgets::Button,
        super::hud_panes::float::FloatToggle(super::hud_panes::float::MINIMAP),
    ));
    commands
        .entity(float)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.top = px(0.);
            node.left = px(0.);
        });
    commands.entity(viewport).add_child(float);
    // Row by row: the left column is the reference's zoom-out, zoom-in, map; the floor
    // controls and the centre button keep the right column.
    for (key, (action, width, height)) in [
        ("minimap-zoom-out", otui::OUT_BUTTON),
        ("minimap-floor-up", (Some(Nav::FloorUp), 20., 20.)),
        ("minimap-zoom-in", otui::IN_BUTTON),
        ("minimap-floor-down", (Some(Nav::FloorDown), 20., 20.)),
        ("minimap-full-map", otui::MAP_BUTTON),
        ("minimap-centre", (Some(Nav::Centre), 20., 20.)),
    ] {
        if floors.is_some()
            && matches!(
                key,
                "minimap-floor-up" | "minimap-floor-down" | "minimap-centre"
            )
        {
            continue;
        }
        let button = art::fixed(commands, &skins.font, key, Vec2::new(width, height));
        commands
            .entity(button)
            .try_insert(bevy::ui_widgets::Button)
            .observe(navigate);
        match action {
            Some(action) => commands
                .entity(button)
                .try_insert(NavigationControl { generation, action }),
            None => commands.entity(button).try_insert(FullMap(generation)),
        };
        commands.entity(buttons).add_child(button);
    }
    if let Some(handle) = floors {
        strips::layers(commands, skins, panel, handle, generation);
        return;
    }
    // The layer indicator: the shown floor as a slider-style track of the 16 floors.
    let layer = commands
        .spawn((
            Name::new("Minimap layer"),
            sheet::styled_as(
                "minimap.layer",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(ROSE),
                    top: px(ROSE + otui::ROSE_GAP),
                    height: px(TRACK),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    let knob = commands
        .spawn((
            LayerKnob([0., (TRACK - 5.) / 15.]),
            sheet::styled(
                "minimap.layer.knob",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.75, 0.75, 0.75)),
        ))
        .id();
    commands.entity(layer).add_child(knob);
    commands.entity(panel).add_child(layer);
}
/// The full map button of one session generation.
#[derive(Component)]
struct FullMap(u64);
/// The marker of the shown floor: its top on the highest floor and the step to the next one.
#[derive(Component)]
pub struct LayerKnob(pub [f32; 2]);
fn apply_navigation(owner: &mut HostOwner, action: crate::play::MinimapNavigation) {
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    if let Err(error) = play.view.navigate_minimap(action) {
        owner.report_failure(format!("Minimap navigation failed: {error}"));
        return;
    }
    // `uiminimap.lua:save`: the next login opens the map at this zoom.
    let zoom = play.view.minimap_camera().3;
    if owner.settings.preferences.minimap_zoom != zoom {
        let mut preferences = owner.settings.preferences.clone();
        preferences.minimap_zoom = zoom;
        owner.settings.apply(preferences);
    }
}
fn navigate(
    event: On<bevy::ui_widgets::Activate>,
    controls: Query<&NavigationControl>,
    full_map: Query<&FullMap>,
    mut owner: NonSendMut<HostOwner>,
    guard: super::modal::ModalGuard,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
) {
    if owner.modal_active() || !guard.allows(event.entity) {
        return;
    }
    if let Ok(full_map) = full_map.get(event.entity) {
        if full_map.0 == owner.generation() {
            focus.clear();
            super::super::ui::toolbar::open_toolbar(
                &mut owner,
                super::super::ui::Control::CyclopediaMap,
            );
        }
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.generation != owner.generation() {
        return;
    }
    focus.clear();
    apply_navigation(&mut owner, control.action);
}
fn shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mut owner: NonSendMut<HostOwner>,
    regions: Res<GameRegions>,
    guard: super::modal::ModalGuard,
    focus: Res<bevy::input_focus::InputFocus>,
    // The chat field has the keyboard for most of the game; it does not use Alt+arrows.
    editors: Query<
        (),
        (
            With<bevy::text::EditableText>,
            Without<crate::bevy_shell::input::ChatComposer>,
        ),
    >,
) {
    if !(keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight))
        || [
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]
        .iter()
        .any(|key| keys.pressed(*key))
        || owner.modal_active()
        || !guard.allows(regions.minimap)
        || !owner.settings.preferences.panel_visible("minimap")
        || focus.get().is_some_and(|entity| editors.contains(entity))
    {
        return;
    }
    use crate::play::MinimapNavigation as Nav;
    let chat = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.preference_chat_open());
    for (key, chord, action) in [
        (KeyCode::ArrowLeft, "ALT+ARROWLEFT", Nav::Pan(-5, 0)),
        (KeyCode::ArrowRight, "ALT+ARROWRIGHT", Nav::Pan(5, 0)),
        (KeyCode::ArrowUp, "ALT+ARROWUP", Nav::Pan(0, -5)),
        (KeyCode::ArrowDown, "ALT+ARROWDOWN", Nav::Pan(0, 5)),
        (KeyCode::Home, "ALT+HOME", Nav::ZoomOut),
        (KeyCode::End, "ALT+END", Nav::ZoomIn),
        (KeyCode::PageUp, "ALT+PAGEUP", Nav::FloorUp),
        (KeyCode::PageDown, "ALT+PAGEDOWN", Nav::FloorDown),
    ] {
        if matches!(action, Nav::Pan(..)) && owner.settings.preferences.rotation_modifier == "ALT" {
            continue;
        }
        // A key that the player gave to an action runs that action alone.
        if keys.just_pressed(key) && !owner.settings.preferences.chosen_key(chord, chat) {
            apply_navigation(&mut owner, action);
        }
    }
}
/// World time beside the area lookup, below the rendered map.
#[derive(Component)]
struct ClockLabel;
fn camera_label(
    owner: NonSend<HostOwner>,
    mut knobs: Query<(&mut Node, &LayerKnob)>,
    mut clocks: Query<&mut Text, With<ClockLabel>>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    for mut clock in &mut clocks {
        let value = play.view.world_clock_text().unwrap_or_default();
        if clock.0 != value {
            clock.0 = value;
        }
    }
    let (_, _, floor, _, _) = play.view.minimap_camera();
    // The top stop is the highest floor. Match the up/down arrows.
    let floor = f32::from(strips::shown_floor(floor));
    for (mut node, LayerKnob([first, step])) in &mut knobs {
        let top = px(first + floor * step);
        if node.top != top {
            node.top = top;
        }
    }
}
