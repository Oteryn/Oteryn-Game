//! Local hover/cursor projection over the existing confirmed play presentation.
use super::{owner::HostOwner, ui::Skins};
use crate::play::{HoverTooltip, PointerAction};
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;
use oteryn_client_ui_bevy as source;
pub mod cursor;
pub mod marks;
pub mod projection;

/// The tooltip of a window part, shown beside the pointer after the player's delay. An empty
/// text shows nothing. The part also needs `Hovered`.
#[derive(Component, Default, PartialEq, Eq)]
pub struct Hint(pub String);

impl Hint {
    /// Writes the text only when it differs, so an unchanged part stays unchanged.
    pub fn show(hint: &mut Mut<Self>, text: impl AsRef<str>) {
        if hint.0 != text.as_ref() {
            hint.0 = text.as_ref().to_owned();
        }
    }
}

#[derive(Component)]
pub struct HintRoot;
#[derive(Component)]
pub struct LensRoot;
#[derive(Component)]
pub enum LensHudTarget {
    Monk,
    Conditions,
}

impl LensHudTarget {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Monk => "monk",
            Self::Conditions => "conditions",
        }
    }
}

#[derive(Component)]
pub struct HintText;
#[derive(Resource)]
pub struct HintState {
    pub hover: HoverTooltip,
    pub generation: Option<u64>,
    pub pointer: Option<Vec2>,
    crosshair: Option<marks::Crosshair>,
    highlight: Option<marks::Highlight>,
    label: Option<String>,
    pub fresh: bool,
    pub cursor: SystemCursorIcon,
    /// What a click does here, shown while no other cursor applies.
    pub action: Option<PointerAction>,
}
impl Default for HintState {
    fn default() -> Self {
        Self {
            hover: HoverTooltip::default(),
            generation: None,
            pointer: None,
            crosshair: None,
            highlight: None,
            label: None,
            fresh: false,
            cursor: SystemCursorIcon::Default,
            action: None,
        }
    }
}
/// The tooltip that the player reads.
#[cfg(any(test, feature = "test-support"))]
pub fn shown_text(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    let shown = world
        .query_filtered::<&Node, With<HintRoot>>()
        .iter(world)
        .any(|node| node.display == Display::Flex);
    let text = world
        .query_filtered::<&Text, With<HintText>>()
        .iter(world)
        .next()
        .map(|text| text.0.clone());
    text.filter(|text| shown && !text.is_empty())
}

pub fn install(app: &mut App) {
    app.init_resource::<HintState>()
        .add_systems(Startup, (cursor::setup, marks::setup))
        .add_systems(Startup, setup.after(super::ui::setup))
        .add_systems(Update, projection::track_inputs)
        .add_systems(Update, lens_project.after(super::input::RouteInput))
        .add_systems(
            PostUpdate,
            (
                projection::resolve,
                lens_cursor,
                cursor::present,
                marks::present,
                projection::present,
            )
                .chain()
                .before(bevy::ui::UiSystems::Prepare),
        )
        .add_systems(
            PostUpdate,
            marks::follow
                .after(bevy::ui::UiSystems::Layout)
                .before(bevy::ui::UiSystems::PostLayout),
        )
        .add_systems(
            PostUpdate,
            projection::clamp
                .after(bevy::ui::UiSystems::PostLayout)
                .before(bevy::ui::UiSystems::Stack),
        );
}
pub fn setup(mut commands: Commands, skins: Res<Skins>) {
    commands
        .spawn((
            LensRoot,
            Name::new("Help lens"),
            super::game_ui::GameModal,
            GlobalZIndex(150),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                display: Display::None,
                ..default()
            },
        ))
        .observe(lens_click);
    let root = commands
        .spawn((
            HintRoot,
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                padding: UiRect {
                    left: px(8.),
                    right: px(8.),
                    top: px(21.),
                    bottom: px(8.),
                },
                max_width: px(400.),
                max_height: px(100.),
                overflow: Overflow::clip(),
                ..default()
            },
            GlobalZIndex(120),
            Pickable::IGNORE,
        ))
        .id();
    let text = commands
        .spawn((
            HintText,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .insert(TextLayout::default())
        .id();
    commands.entity(root).add_child(text);
}

fn lens_project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    guard: super::game_ui::modal::ModalGuard,
    roots: Query<(Entity, &Node), With<LensRoot>>,
) {
    for (entity, node) in &roots {
        let link = owner.play.as_ref().map(|play| &play.link);
        if !owner.modal_active()
            && guard.allows(entity)
            && keys
                .as_ref()
                .is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
            && let Some(link) = link.filter(|link| link.lens_active())
        {
            link.lens_click(None);
        }
        let display = if !owner.modal_active() && link.is_some_and(|link| link.lens_active()) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            commands.entity(entity).insert(Node {
                display,
                ..node.clone()
            });
        }
    }
}
/// The window geometry under the lens: it names the element at a physical point, for both the
/// hover text and the click, because the lens itself takes the pick.
#[derive(bevy::ecs::system::SystemParam)]
// The query tuples are the system's own access list; naming them would only move the types.
#[allow(clippy::type_complexity)]
struct LensTargets<'w, 's> {
    regions: Res<'w, super::game_ui::GameRegions>,
    status: Option<Res<'w, super::game_ui::StatusBar>>,
    viewport: Res<'w, super::game_ui::viewport::WorldViewport>,
    hud: Query<
        'w,
        's,
        (
            Entity,
            &'static LensHudTarget,
            &'static Node,
            &'static InheritedVisibility,
        ),
    >,
    geometry: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            Option<&'static bevy::ui::CalculatedClip>,
        ),
    >,
}
impl LensTargets<'_, '_> {
    pub fn key(&self, play: &super::owner::ActivePlay, point: Vec2) -> Option<&'static str> {
        let hit = |entity| {
            self.geometry
                .get(entity)
                .is_ok_and(|(node, transform, clip)| {
                    node.contains_point(*transform, point)
                        && clip.is_none_or(|clip| clip.contains_point(point))
                })
        };
        let key = self
            .hud
            .iter()
            .find_map(|(entity, target, node, visible)| {
                (node.display != Display::None && visible.get() && hit(entity))
                    .then(|| target.key())
            })
            .or_else(|| {
                [
                    (self.regions.world, "world"),
                    (self.regions.minimap, "minimap"),
                    (self.regions.vitals, "resources"),
                    (self.regions.battle, "combat"),
                ]
                .into_iter()
                .chain(self.status.as_ref().map(|bar| (bar.0, "resources")))
                .find_map(|(entity, key)| hit(entity).then_some(key))
            });
        if key != Some("world") {
            return key;
        }
        let (w, h) = play.view.scene().view().viewport_px();
        let creature = self
            .viewport
            .scene_point(point, UVec2::new(w, h))
            .and_then(|point| play.view.click_tile(f64::from(point.x), f64::from(point.y)))
            .and_then(|tile| play.view.scene().target_at(tile))
            .is_some_and(|target| target.entity.is_some() && target.item.is_none());
        Some(if creature { "creature" } else { "world" })
    }
}
// Picking is captured above gameplay; geometry identifies the original region without
// delivering the help-selection click to the underlying action.
fn lens_click(
    mut event: On<PointerClick>,
    owner: NonSend<HostOwner>,
    guard: super::game_ui::modal::ModalGuard,
    targets: LensTargets,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
) {
    use bevy::picking::pointer::PointerButton;
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let Some(play) = owner.play.as_ref().filter(|play| play.link.lens_active()) else {
        return;
    };
    event.propagate(false);
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    let primary = if swapped {
        PointerButton::Secondary
    } else {
        PointerButton::Primary
    };
    let point = event.pointer.position * windows.single().map_or(1., Window::scale_factor);
    // Any button ends the mode; only the primary one reads about the element.
    let key = (event.button == primary)
        .then(|| targets.key(play, point))
        .flatten();
    play.link.lens_click(key);
}

// The lens captures picking above the world; its own modal must retain the help cursor and
// show the help of the element under the pointer.
fn lens_cursor(
    owner: NonSend<HostOwner>,
    guard: super::game_ui::modal::ModalGuard,
    roots: Query<Entity, With<LensRoot>>,
    targets: LensTargets,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut state: ResMut<HintState>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    if owner.modal_active()
        || !play.link.lens_active()
        || !roots.iter().any(|root| guard.allows(root))
    {
        return;
    }
    if let Ok(window) = windows.single()
        && window.focused
        && let Some(pointer) = window.physical_cursor_position()
    {
        let (width, height) = play.view.scene().view().viewport_px();
        let help = targets
            .key(play, pointer)
            .and_then(oteryn_client_ui::lens_help::help_text);
        if help.is_some()
            || targets
                .viewport
                .scene_point(pointer, UVec2::new(width, height))
                .is_some()
        {
            state.cursor = SystemCursorIcon::Help;
        }
        state.pointer = help.map(|_| pointer);
        state.label = help.map(str::to_owned);
        // The new text may be larger than the last layout; `clamp` corrects the position.
        state.fresh = true;
    }
}
