//! Store and collapse handle above a configurable five-column toolbar.
//! The fixed right column keeps options, logout and the shortcut manager available.
use super::{Control, HostOwner, TOOLBAR, open_toolbar};
use crate::bevy_shell::local_art::controls::Sign;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{
        art,
        hud_panes::{SidebarWidgets, Widget},
    },
    ui::Skins,
};
use bevy::{prelude::*, ui_widgets::Activate};

use crate::bevy_shell::game_ui::otui;
const LEFT_WIDTH: f32 = otui::STORE_W;
const RIGHT_WIDTH: f32 = otui::MENU_W;
/// The Store button with its golden frame.
const HEADER_HEIGHT: f32 = otui::STORE_H + 2.;
/// The gap above the Store button, as the Tibia client has it.
const STORE_TOP: f32 = 1.;
const BUTTON: f32 = otui::CELL;
const PITCH: f32 = BUTTON + otui::GAP;
const COLUMNS: u16 = 5;
const SIDE_INSET: f32 = otui::STORE_LEFT - 2.; // The sidebar already supplies 2px per edge.
const GRID_INSET: f32 = (LEFT_WIDTH - (COLUMNS as f32 * PITCH - (PITCH - BUTTON))) / 2.;

/// Five-column layout for new profiles. An explicit toolbar_order always wins.
pub const DEFAULT: &[&str] = &[
    "shell.skills",
    "battle",
    "shell.spells",
    "vip",
    "tibia.lens_help",
    "shell.quests",
    "shell.notices",
    "cyclopedia",
    "highscores",
    "tibia.player_guide",
    "tibia.manage_shortcuts",
    "shell.party",
    "wheel",
    "tibia.quest_tracker",
    "shell.unjustified_points",
    "prey",
    "tibia.kill_tracker",
    "rewards",
    "shell.analysers",
    "bosstiary",
    "tibia.boss_slots",
    "bosstiary_tracker",
    "bestiary_tracker",
    "tibia.imbuement_tracker",
    "proficiency",
    "forge",
    "shell.social",
    "tasks",
    "tibia.prey_widget",
    "tibia.task_tracker",
];
/// A Tibia control button with no toolbar entry, opening the Oteryn view that serves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    ManageShortcuts,
    QuestTracker,
    KillTracker,
    /// Lens help mode (features/local-lens-help).
    LensHelp,
    /// The guide pages in the Notices window (feature_dialogs/guide.rs).
    PlayerGuide,
    /// The prey window (game_ui/prey.rs).
    PreyWidget,
    /// The equipped-item imbuement tracker (game_ui/imbuement_tracker.rs).
    ImbuementTracker,
    /// The boss slots of the Bosstiary window (game_ui/bosstiary.rs).
    BossSlots,
    /// The Account Friends form (features/0043-vip/account.rs).
    Friends,
    /// The progress of the bounty, weekly and prey tasks (game_ui/task_tracker.rs).
    TaskTracker,
}
impl Extra {
    pub fn id(self) -> &'static str {
        EXTRA
            .iter()
            .find(|entry| entry.2 == self)
            .map_or("", |entry| entry.0)
    }
}
/// The [`Extra`] buttons: grid id, label and view.
pub(in crate::bevy_shell) const EXTRA: &[(&str, &str, Extra)] = &[
    ("tibia.boss_slots", "Boss Slots", Extra::BossSlots),
    ("tibia.friends", "Friends", Extra::Friends),
    (
        "tibia.imbuement_tracker",
        "Imbuement Tracker",
        Extra::ImbuementTracker,
    ),
    ("tibia.kill_tracker", "Kill Tracker", Extra::KillTracker),
    (
        "tibia.manage_shortcuts",
        "Manage Shortcuts",
        Extra::ManageShortcuts,
    ),
    ("tibia.quest_tracker", "Quest Tracker", Extra::QuestTracker),
    ("tibia.lens_help", "Lens Help", Extra::LensHelp),
    ("tibia.player_guide", "Player Guide", Extra::PlayerGuide),
    ("tibia.prey_widget", "Prey Widget", Extra::PreyWidget),
    ("tibia.task_tracker", "Task Tracker", Extra::TaskTracker),
];
/// Entries that sit in the fixed columns instead of the grid.
const FIXED: &[&str] = &["shell.options", "store"];

/// One control button.
#[derive(Component, Clone, Copy, Debug)]
pub enum ControlButton {
    Grid(Control),
    Extra(Extra),
    Store,
    Options,
    Logout,
    Manage,
}
/// Editable buttons in their catalog order, shared by the sidebar and its editor.
pub fn entries() -> impl Iterator<Item = (&'static str, &'static str, ControlButton)> {
    TOOLBAR
        .iter()
        .filter(|(_, control)| !FIXED.contains(&control.id()))
        .map(|&(label, control)| (label, control.id(), ControlButton::Grid(control)))
        .chain(
            EXTRA
                .iter()
                .map(|&(id, label, extra)| (label, id, ControlButton::Extra(extra))),
        )
}

/// The grid that holds the [`ControlButton::Grid`] buttons.
#[derive(Component)]
pub struct ControlGrid;

#[derive(Component)]
pub struct UnusedPerk;

/// The art key of a toolbar entry: `control-` and its label in lowercase words.
pub fn key(label: &str) -> String {
    let words: Vec<String> = label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    format!("control-{}", words.join("-"))
}
/// Two-letter text fallback for an entry without its icon.
pub fn short(label: &str) -> String {
    let mut words = label.split_whitespace();
    match (words.next(), words.next()) {
        (Some(first), Some(second)) => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
        (Some(first), None) => first.chars().take(2).collect(),
        _ => String::new(),
    }
}

/// Spawns the control buttons into the sidebar panel's toolbar region.
pub fn spawn(commands: &mut Commands, skins: &Skins, region: Entity) {
    let widget = commands
        .spawn((
            MenuBody,
            sheet::styled(
                "Control buttons",
                Node {
                    width: percent(100.),
                    padding: UiRect::horizontal(px(SIDE_INSET)),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
            ),
        ))
        .id();
    let header = commands
        .spawn(sheet::styled(
            "control_buttons.header",
            Node {
                width: percent(100.),
                padding: UiRect::horizontal(px(SIDE_INSET)),
                margin: UiRect::top(px(STORE_TOP)),
                flex_shrink: 0.,
                justify_content: JustifyContent::SpaceBetween,
                height: px(HEADER_HEIGHT),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let store = fixed(
        commands,
        skins,
        ControlButton::Store,
        "control-store",
        "Store",
        LEFT_WIDTH + 2.,
    );
    commands
        .entity(store)
        .insert(BorderColor {
            top: Color::srgb_u8(246, 216, 104),
            left: Color::srgb_u8(246, 227, 171),
            right: Color::srgb_u8(140, 97, 31),
            bottom: Color::srgb_u8(161, 116, 34),
        })
        .entry::<Node>()
        .and_modify(|mut node| {
            node.border = UiRect::all(px(1.));
            node.margin = UiRect::horizontal(px(-1.));
        });
    let coins = art::spawn(
        commands,
        &skins.font,
        "store-coins",
        "",
        Vec2::new(19., 16.),
    );
    commands
        .entity(coins)
        .insert(Pickable::IGNORE)
        .entry::<Node>()
        .and_modify(|mut node| node.margin.right = px(4.));
    commands.entity(store).insert_children(0, &[coins]);
    let grid = commands
        .spawn((
            ControlGrid,
            sheet::styled(
                "control_buttons.grid",
                Node {
                    width: px(LEFT_WIDTH),
                    padding: UiRect::horizontal(px(GRID_INSET)),
                    flex_shrink: 0.,
                    align_content: AlignContent::Start,
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::px(COLUMNS, BUTTON),
                    grid_auto_rows: vec![GridTrack::px(BUTTON)],
                    column_gap: px(PITCH - BUTTON),
                    row_gap: px(PITCH - BUTTON),
                    ..default()
                },
            ),
        ))
        .id();
    for (label, id, control) in entries() {
        let button = art::spawn(
            commands,
            &skins.font,
            key(label),
            &short(label),
            Vec2::splat(BUTTON),
        );
        commands
            .entity(button)
            .insert((control, bevy::ui_widgets::Button))
            .observe(activate)
            .observe(right_click);
        if id == "proficiency" {
            let badge = commands
                .spawn((
                    UnusedPerk,
                    Sign::new("images/icon-exclamationmark.png", 4, 9),
                    sheet::styled(
                        "Unused weapon perk",
                        Node {
                            display: Display::None,
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                    ),
                    bevy::picking::Pickable::IGNORE,
                ))
                .with_child((
                    Text::new("!"),
                    oteryn_client_ui_bevy::font(skins.font.clone(), true),
                    TextColor(Color::srgb(1., 0.8, 0.1)),
                    bevy::picking::Pickable::IGNORE,
                ))
                .id();
            commands.entity(button).add_child(badge);
        }
        commands.entity(grid).add_child(button);
    }
    let right = commands
        .spawn(sheet::styled(
            "control_buttons.side",
            Node {
                width: px(RIGHT_WIDTH),
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(PITCH - BUTTON),
                ..default()
            },
        ))
        .id();
    let pair = commands
        .spawn(sheet::styled(
            "control_buttons.pair",
            Node {
                justify_content: JustifyContent::Center,
                column_gap: px(PITCH - BUTTON),
                ..default()
            },
        ))
        .id();
    for (button, key, text) in [
        (ControlButton::Options, "control-options", "Op"),
        (ControlButton::Logout, "control-logout", "Lo"),
    ] {
        let entity = fixed(commands, skins, button, key, text, BUTTON);
        commands.entity(pair).add_child(entity);
    }
    let manage = fixed(
        commands,
        skins,
        ControlButton::Manage,
        "control-manage",
        "Ed",
        BUTTON,
    );
    commands.entity(right).add_children(&[pair, manage]);
    let divider = commands
        .spawn((
            sheet::styled(
                "Toolbar separator",
                Node {
                    flex_shrink: 0.,
                    align_self: AlignSelf::Stretch,
                    ..default()
                },
            ),
            sheet::background("Toolbar separator"),
            sheet::border_color("Toolbar separator"),
            Pickable::IGNORE,
        ))
        .id();
    commands
        .entity(widget)
        .add_children(&[grid, divider, right]);
    let controls = commands
        .spawn(sheet::styled(
            "control_buttons.menu",
            Node {
                flex_direction: FlexDirection::Row,
                ..default()
            },
        ))
        .id();
    for (name, action) in [
        ("Toggle top menu", MenuAction::Toggle),
        ("Zoom in", MenuAction::Zoom(50)),
        ("Zoom out", MenuAction::Zoom(-50)),
    ] {
        let button = commands
            .spawn((
                Name::new(name),
                action,
                oteryn_client_ui_bevy::button(
                    skins.buttons.clone(),
                    if matches!(action, MenuAction::Toggle) {
                        RIGHT_WIDTH
                    } else {
                        30.
                    },
                ),
            ))
            .observe(menu_action)
            .id();
        let label = match action {
            MenuAction::Toggle => "Menu",
            MenuAction::Zoom(50) => "+",
            MenuAction::Zoom(_) => "−",
        };
        let text = if matches!(action, MenuAction::Toggle) {
            // The three lines of the player's own picture take the place of the word.
            let lines = art::spawn(
                commands,
                &skins.font,
                "toolbar-menu",
                label,
                Vec2::new(31., 13.),
            );
            commands.entity(lines).insert(Pickable::IGNORE);
            lines
        } else {
            commands
                .spawn(oteryn_client_ui_bevy::button_caption(
                    label,
                    skins.font.clone(),
                ))
                .id()
        };
        commands.entity(button).add_child(text);
        // The toggle sits beside Store; the touch zoom buttons keep their own row.
        if matches!(action, MenuAction::Toggle) {
            commands.entity(header).add_children(&[store, button]);
        } else {
            commands.entity(controls).add_child(button);
        }
    }
    commands
        .entity(region)
        .add_children(&[header, widget, controls]);
}
#[derive(Component)]
pub struct MenuBody;

// OTClient mainpanel.lua budgets 21px per row, though the OTUI grid uses
// 20px icons with 2px gaps. Keep hit boxes intact and adjust only the gutter.
fn grid_gutter_adjustment(visible: usize) -> f32 {
    let rows = visible.div_ceil(COLUMNS as usize).max(2) as f32;
    let budget = 28. + 20. + rows * 21. - 5.;
    let grid = rows * PITCH - otui::GAP;
    let chrome = otui::STORE_TOP + otui::STORE_H + otui::GRID_TOP + 8.;
    (budget - grid - chrome).max(-6.)
}
#[derive(Clone, Copy, Component)]
pub enum MenuAction {
    Toggle,
    Zoom(i16),
}

fn menu_action(
    event: On<Activate>,
    controls: Query<(&MenuAction, &Node)>,
    mut owner: NonSendMut<HostOwner>,
    guard: crate::bevy_shell::game_ui::modal::ModalGuard,
) {
    let Ok((action, node)) = controls.get(event.entity) else {
        return;
    };
    if owner.play.is_none()
        || owner.modal_active()
        || node.display == Display::None
        || !guard.allows(event.entity)
    {
        return;
    }
    match action {
        MenuAction::Toggle => {
            // `mainpanel_shrink_options`: the folded state stays for the next start.
            let mut prefs = owner.settings.preferences.clone();
            prefs.toolbar_folded = !prefs.toolbar_folded;
            owner.settings.apply(prefs);
        }
        MenuAction::Zoom(delta) => {
            let mut prefs = owner.settings.preferences.clone();
            prefs.interface_scale = prefs
                .interface_scale
                .saturating_add_signed(*delta)
                .clamp(80, 200);
            owner.settings.apply(prefs);
        }
    }
}
fn fixed(
    commands: &mut Commands,
    skins: &Skins,
    button: ControlButton,
    key: &str,
    text: &str,
    width: f32,
) -> Entity {
    let height = if matches!(button, ControlButton::Store) {
        HEADER_HEIGHT
    } else {
        BUTTON
    };
    let entity = art::spawn(commands, &skins.font, key, text, Vec2::new(width, height));
    commands
        .entity(entity)
        .insert((button, bevy::ui_widgets::Button))
        .observe(activate)
        .observe(right_click);
    entity
}

/// `onMouseRelease` of the control buttons in `mainpanel.lua`: the right button does the same as
/// the left one, only the middle button does nothing.
fn right_click(
    event: On<bevy::picking::events::PointerClick>,
    disabled: Query<(), With<bevy::ui::InteractionDisabled>>,
    mut commands: Commands,
) {
    if event.button == bevy::picking::pointer::PointerButton::Secondary
        && !disabled.contains(event.entity)
    {
        commands.trigger(Activate {
            entity: event.entity,
        });
    }
}

#[allow(clippy::too_many_arguments)] // One observer routes every grid button to its own widget state.
fn activate(
    event: On<Activate>,
    buttons: Query<&ControlButton>,
    mut prey_tracker: Option<ResMut<crate::bevy_shell::game_ui::PreyTracker>>,
    mut spell_dock: Option<ResMut<crate::bevy_shell::game_ui::spell_dock_state::Dock>>,
    mut owner: NonSendMut<HostOwner>,
    modal: crate::bevy_shell::game_ui::modal::ModalGuard,
    windows: crate::bevy_shell::ui::window_layout::OpenWindows,
    mut widgets: ResMut<SidebarWidgets>,
    mut manager: ResMut<super::Manager>,
) {
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    // The windows of the game open beside the options.
    let dialog = matches!(
        button,
        ControlButton::Options
            | ControlButton::Logout
            | ControlButton::Manage
            | ControlButton::Extra(Extra::ManageShortcuts)
    );
    if owner.input_locked() || dialog && owner.modal_active() || owner.play.is_none() {
        return;
    }
    let beside = matches!(
        button,
        ControlButton::Grid(_) | ControlButton::Extra(_) | ControlButton::Store
    ) && windows.only_windows();
    if modal.waits_for_key() || !beside && !modal.allows(event.entity) {
        return;
    }
    if super::closing::close(&mut owner, &mut manager, &windows, *button) {
        return;
    }
    match *button {
        ControlButton::Store => {
            open_toolbar(&mut owner, Control::Shortcut("store"));
        }
        ControlButton::Options => {
            open_toolbar(&mut owner, Control::Options);
        }
        ControlButton::Logout => owner.request_logout_confirmation(),
        ControlButton::Manage | ControlButton::Extra(Extra::ManageShortcuts) => manager.open = true,
        // The skills and analytics buttons toggle their sidebar widgets; opening the skills
        // widget also asks the server for fresh values.
        ControlButton::Grid(Control::Spells) if spell_dock.is_some() => {
            if let Some(dock) = spell_dock.as_deref_mut() {
                dock.toggle(&owner);
            }
        }
        ControlButton::Grid(Control::Skills) => {
            toggle_skills(&mut owner, &mut widgets);
        }
        ControlButton::Grid(Control::Analysers) => {
            widgets.toggle(Widget::AnalyticsSelector);
        }
        ControlButton::Grid(control) => {
            open_toolbar(&mut owner, control);
        }
        ControlButton::Extra(extra) => open_extra(&mut owner, extra, prey_tracker.as_deref_mut()),
    }
}

impl HostOwner {
    /// Reads the boss slots once no other boss request, as the catalogue, is pending.
    pub fn poll_boss_slots(&mut self) {
        if self.boss_slots_due
            && let Some(play) = &self.play
            && !play.link.boss_encounter_panel().pending
        {
            self.boss_slots_due = false;
            play.link
                .boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::SlotsDetailed);
        }
    }
}

fn toggle_skills(owner: &mut HostOwner, widgets: &mut SidebarWidgets) {
    if widgets.toggle(Widget::Skills) {
        open_toolbar(owner, Control::Skills);
    }
}

fn open_extra(
    owner: &mut HostOwner,
    extra: Extra,
    tracker: Option<&mut crate::bevy_shell::game_ui::PreyTracker>,
) {
    match extra {
        Extra::ManageShortcuts => {} // intercepted in activate
        Extra::QuestTracker => {
            if let Some(play) = &owner.play {
                if play.link.quest_tracker_visible() {
                    play.link.quest_close_tracker();
                } else {
                    play.link.open_quest_tracker();
                }
            }
        }
        Extra::KillTracker => {
            if let Some(play) = &owner.play
                && play.link.analyser_panel().selected
                && !play.view.gameplay_input_blocked(&play.link)
            {
                play.link
                    .analyser_select(oteryn_client_ui::analyser::Tool::Kills.key());
                play.link.analyser_open();
            }
        }
        Extra::PlayerGuide => {
            open_toolbar(owner, Control::Notices);
        }
        Extra::PreyWidget => {
            if let (Some(play), Some(tracker)) = (&owner.play, tracker) {
                tracker.toggle(owner.generation());
                if tracker.visible.is_some() {
                    play.link
                        .prey_request(oteryn_client_ui::prey::Intent::Refresh);
                }
            }
        }
        Extra::TaskTracker => {
            let generation = owner.generation();
            owner.task_tracker = (owner.task_tracker != Some(generation)).then_some(generation);
        }
        Extra::BossSlots => {
            if !owner.settings.preferences.panel_visible("bosstiary") {
                open_toolbar(owner, Control::Panel("bosstiary"));
            }
            owner.boss_tab = crate::bevy_shell::owner::BossTab::Slots;
            owner.boss_slots_due = true;
            owner.poll_boss_slots();
        }
        Extra::LensHelp | Extra::ImbuementTracker | Extra::Friends => {
            let Some(play) = &owner.play else { return };
            match extra {
                Extra::LensHelp => {
                    play.link.lens_toggle();
                }
                Extra::ImbuementTracker => {
                    if play.link.imbue_panel().tracker_open {
                        play.link.imbue_tracker_close();
                    } else {
                        play.link.open_imbue_tracker();
                    }
                }
                _ => play.link.account_friends_open(),
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Resource)]
struct TestPath(std::path::PathBuf);

pub struct GridPreview(pub super::live::Preview);
impl FromWorld for GridPreview {
    fn from_world(_world: &mut World) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(path) = _world.get_resource::<TestPath>() {
            return Self(super::live::Preview::watch(path.0.clone()));
        }
        Self(super::live::Live::default().0)
    }
}

/// Control grids, disjoint from buttons and menu parts.
pub type ControlGrids<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Children,
        &'static ChildOf,
        &'static mut Node,
    ),
    (
        With<ControlGrid>,
        Without<ControlButton>,
        Without<MenuAction>,
        Without<MenuBody>,
    ),
>;

/// Menu bodies, disjoint from buttons and menu rows.
pub type MenuBodies<'w, 's> =
    Query<'w, 's, &'static mut Node, (With<MenuBody>, Without<ControlButton>, Without<MenuAction>)>;

/// Shows the enabled grid buttons in the player's order.
#[allow(clippy::too_many_arguments)] // Grids, menu bodies, buttons and menu rows are disjoint queries.
pub fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut widgets: ResMut<SidebarWidgets>,
    mut grids: ControlGrids,
    live: Local<GridPreview>,
    #[cfg(feature = "live-ui")] editor: Option<Res<super::editor::Editor>>,
    mut bodies: MenuBodies,
    mut buttons: Query<(&ControlButton, &mut Node), Without<MenuAction>>,
    (touches, mut saw_touch): (Option<Res<Touches>>, Local<bool>),
    mut menu: Query<(&MenuAction, &mut Node), Without<ControlButton>>,
) {
    let owner = &mut *owner;
    if let Some(play) = &owner.play {
        let toggles = owner.settings.take_skills_toggles(&play.link);
        for _ in 0..toggles {
            toggle_skills(owner, &mut widgets);
        }
    }
    *saw_touch |= cfg!(any(target_os = "android", target_os = "ios"))
        || touches.is_some_and(|touches| touches.iter().next().is_some());
    for (action, mut node) in &mut menu {
        if matches!(action, MenuAction::Zoom(_)) {
            let display = if *saw_touch {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    let folded = if owner.settings.preferences.toolbar_folded {
        Display::None
    } else {
        Display::Flex
    };
    for mut body in &mut bodies {
        if body.display != folded {
            body.display = folded;
        }
    }
    let enabled = owner.settings.preferences.toolbar_order.as_ref();
    // The button of the fixed column stands in for the one the player took out of the grid.
    let manage = Extra::ManageShortcuts.id();
    let in_grid = enabled.map_or_else(
        || DEFAULT.contains(&manage),
        |items| items.iter().any(|id| id == manage),
    );
    for (button, mut node) in &mut buttons {
        let display = if in_grid {
            Display::None
        } else {
            Display::Flex
        };
        if matches!(button, ControlButton::Manage) && node.display != display {
            node.display = display;
        }
    }
    let layout = live.0.current();
    #[cfg(feature = "live-ui")]
    let layout = editor.as_ref().and_then(|e| e.draft).or(layout);
    for (grid, children, parent, mut grid_node) in &mut grids {
        if let Some(layout) = layout {
            let cell = f32::from(layout.cell);
            let gap = f32::from(layout.gap);
            let inset = (LEFT_WIDTH - cell * 5. - gap * 4.) * 0.5;
            if grid_node.column_gap != px(gap) || grid_node.padding.left != px(inset) {
                grid_node.padding = UiRect::horizontal(px(inset));
                grid_node.grid_template_columns = RepeatedGridTrack::px(COLUMNS, cell);
                grid_node.grid_auto_rows = vec![GridTrack::px(cell)];
                grid_node.column_gap = px(gap);
                grid_node.row_gap = px(gap);
            }
        }
        let mut order = Vec::new();
        for child in children.iter() {
            let Ok((button, mut node)) = buttons.get_mut(child) else {
                continue;
            };
            let id = match button {
                ControlButton::Grid(control) => control.id(),
                ControlButton::Extra(extra) => extra.id(),
                _ => continue,
            };
            if let Some(layout) = layout {
                let side = px(f32::from(layout.cell));
                if node.width != side || node.height != side {
                    node.width = side;
                    node.height = side;
                }
            }
            let rank = enabled.map_or_else(
                || DEFAULT.iter().position(|enabled| *enabled == id),
                |items| items.iter().position(|enabled| enabled == id),
            );
            let display = if rank.is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
            order.push((rank.unwrap_or(usize::MAX), child));
        }
        let visible = order.iter().filter(|(rank, _)| *rank != usize::MAX).count();
        let extra = layout.map_or(0., |l| {
            let rows = visible.div_ceil(COLUMNS as usize).max(2) as f32;
            rows * (PITCH - f32::from(l.cell + l.gap)) + f32::from(l.gap) - otui::GAP
        });
        let bottom = px(grid_gutter_adjustment(visible) + extra);
        if let Ok(mut body) = bodies.get_mut(parent.parent())
            && body.margin.bottom != bottom
        {
            body.margin.bottom = bottom;
        }
        if order.windows(2).all(|pair| pair[0].0 <= pair[1].0) {
            continue;
        }
        order.sort_by_key(|(rank, _)| *rank);
        {
            let sorted: Vec<Entity> = order.into_iter().map(|(_, entity)| entity).collect();
            commands.entity(grid).insert_children(0, &sorted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_grid_updates_existing_button() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("oteryn-grid-{}.otui", std::process::id()));
        let source =
            include_str!("../../../../../../apps/client/src/bevy_shell/game_ui/sidebar.otui");
        std::fs::write(&path, source)?;
        let mut app = App::new();
        app.insert_non_send(HostOwner::new(None)?)
            .init_resource::<SidebarWidgets>()
            .insert_resource(TestPath(path.clone()))
            .add_systems(Update, project);
        let body = app.world_mut().spawn((MenuBody, Node::default())).id();
        let grid = app
            .world_mut()
            .spawn((ControlGrid, Node::default(), ChildOf(body)))
            .id();
        let button = app
            .world_mut()
            .spawn((
                ControlButton::Grid(Control::Skills),
                Node::default(),
                ChildOf(grid),
            ))
            .id();
        for cell in [20, 16, 20] {
            std::fs::write(
                &path,
                source.replace("cell-size: 20 20", &format!("cell-size: {cell} {cell}")),
            )?;
            for _ in 0..80 {
                app.update();
                if app.world().get::<Node>(button).ok_or("grid button")?.width == px(cell as f32) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            assert_eq!(
                app.world().get::<Node>(button).ok_or("grid button")?.width,
                px(cell as f32)
            );
            assert_eq!(
                app.world()
                    .get::<Node>(grid)
                    .ok_or("control grid")?
                    .column_gap,
                px(2.)
            );
        }
        drop(app);
        std::fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn grid_reserves_the_native_height_without_hiding_shortcuts() {
        for (count, rows, expected) in [(7, 2., 85.), (28, 6., 169.)] {
            let height = 42. + rows * PITCH - otui::GAP + grid_gutter_adjustment(count);
            assert_eq!(height, expected);
        }
    }

    #[test]
    fn boss_slots_are_read_after_the_catalogue_reply() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_client_runtime::boss_encounter::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS;
        let mut owner = HostOwner::new(None)?;
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.bevy_bosstiary_initialize();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        // The hidden panel opens and asks for its catalogue first.
        open_extra(&mut owner, Extra::BossSlots, None);
        owner.poll_boss_slots();
        assert!(matches!(
            commands.try_recv(),
            Ok(crate::combat_input::PlayCommand::Feature(command))
                if command.kind != COMMAND_TYPE_BOSSTIARY_SLOTS
        ));
        assert!(commands.try_recv().is_err());
        outbox.bevy_bosstiary_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: Vec::new(),
        });
        owner.poll_boss_slots();
        assert!(matches!(
            commands.try_recv(),
            Ok(crate::combat_input::PlayCommand::Feature(command))
                if command.kind == COMMAND_TYPE_BOSSTIARY_SLOTS
        ));
        Ok(())
    }

    #[test]
    fn market_grid_opens_beside_prey() -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, _outbox) = crate::play::play_channel();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<SidebarWidgets>()
            .init_resource::<super::super::Manager>();
        app.world_mut().spawn((
            crate::bevy_shell::game_ui::GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("prey"),
            Node::default(),
        ));
        let button = app
            .world_mut()
            .spawn((ControlButton::Grid(Control::Market), Node::default()))
            .observe(activate)
            .observe(right_click)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| play.link.market_panel().open)
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod menu_tests;
