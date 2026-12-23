//! The Tibia Global control buttons at the bottom of the fixed sidebar panel: Store and the
//! drop-down toggle on top, then a five-column grid of 20x20 icon buttons with Options and
//! Logout side by side, and the button manager, on its right. Every toolbar entry has a grid
//! button; the button manager picks which are shown.
use super::{Control, HostOwner, TOOLBAR, open_toolbar};
use crate::bevy_shell::{
    game_ui::{
        art,
        hud_panes::{SidebarWidgets, Widget},
    },
    ui::Skins,
};
use bevy::{prelude::*, ui_widgets::Activate};

/// Tibia Global control widget geometry (ControlButtons.qml).
const LEFT_WIDTH: f32 = 108.;
const RIGHT_WIDTH: f32 = 42.;
const BUTTON: f32 = 20.;
const PITCH: f32 = 22.;
const COLUMNS: u16 = 5;

/// The grid buttons shown until the player picks their own set in the button manager: the
/// Tibia Global `controlButtonsOptions` defaults in their order, each mapped to the Oteryn
/// feature that serves it (`tibia.*` ids are the [`EXTRA`] buttons with no toolbar entry).
pub(in crate::bevy_shell) const DEFAULT: &[&str] = &[
    "shell.skills",            // skillsWidget
    "battle",                  // battleListWidget
    "shell.spells",            // spellListWidget
    "vip",                     // vipWidget
    "tibia.lens_help",         // lenshelpFunction
    "shell.quests",            // questDialog
    "shell.notices",           // compendiumDialog
    "cyclopedia",              // cyclopediaDialog
    "highscores",              // highscoresDialog
    "tibia.player_guide",      // playerGuide
    "bars",                    // manageShortcuts
    "wheel",                   // skillWheelDialog
    "tasks",                   // taskboard
    "prey",                    // preyDialog
    "tibia.prey_widget",       // preyWidget
    "shell.analysers",         // analyticsSelectorWidget
    "bestiary_tracker",        // bestiaryTrackerWidget
    "tibia.imbuement_tracker", // imbuementTrackerWidget
    "forge",                   // exaltationForgeDialog
    "proficiency",             // weaponProficiency
    "bosstiary",               // bosstiaryDialog
    "bosstiary_tracker",       // bosstiaryTrackerWidget
    "tibia.boss_slots",        // bossslotsDialog
    "tibia.friends",           // friendsDialog
    "rewards",                 // rewardWallDialog
];
/// A Tibia control button with no toolbar entry, opening the Oteryn view that serves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::bevy_shell) enum Extra {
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
}
impl Extra {
    pub(in crate::bevy_shell) fn id(self) -> &'static str {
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
    ("tibia.lens_help", "Lens Help", Extra::LensHelp),
    ("tibia.player_guide", "Player Guide", Extra::PlayerGuide),
    ("tibia.prey_widget", "Prey Widget", Extra::PreyWidget),
];
/// Entries that sit in the fixed columns instead of the grid.
const FIXED: &[&str] = &["shell.options", "store"];

/// One control button.
#[derive(Component, Clone, Copy, Debug)]
pub(in crate::bevy_shell) enum ControlButton {
    Grid(Control),
    Extra(Extra),
    Store,
    Options,
    Logout,
    Manage,
}
/// Editable buttons in their catalog order, shared by the sidebar and its editor.
pub(super) fn entries() -> impl Iterator<Item = (&'static str, &'static str, ControlButton)> {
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
pub(in crate::bevy_shell) struct ControlGrid;

#[derive(Component)]
pub(in crate::bevy_shell) struct UnusedPerk;

/// The art key of a toolbar entry: `control-` and its label in lowercase words.
pub(in crate::bevy_shell) fn key(label: &str) -> String {
    let words: Vec<String> = label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    format!("control-{}", words.join("-"))
}
/// Two-letter text fallback for an entry without its icon.
fn short(label: &str) -> String {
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
pub(in crate::bevy_shell) fn spawn(commands: &mut Commands, skins: &Skins, region: Entity) {
    let widget = commands
        .spawn((
            MenuBody,
            Name::new("Control buttons"),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
        ))
        .id();
    let header = commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    let store = fixed(
        commands,
        skins,
        ControlButton::Store,
        "control-store",
        "Store",
        LEFT_WIDTH,
    );
    let grid = commands
        .spawn((
            ControlGrid,
            Node {
                width: px(LEFT_WIDTH),
                flex_shrink: 0.,
                align_content: AlignContent::Start,
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(COLUMNS, BUTTON),
                grid_auto_rows: vec![GridTrack::px(BUTTON)],
                column_gap: px(PITCH - BUTTON),
                row_gap: px(PITCH - BUTTON),
                ..default()
            },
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
            .observe(activate);
        if id == "proficiency" {
            let badge = commands
                .spawn((
                    UnusedPerk,
                    Name::new("Unused weapon perk"),
                    Text::new("!"),
                    oteryn_client_ui_bevy::font(skins.font.clone(), true),
                    TextColor(Color::srgb(1., 0.8, 0.1)),
                    Node {
                        display: Display::None,
                        position_type: PositionType::Absolute,
                        right: px(0.),
                        top: px(0.),
                        ..default()
                    },
                    bevy::picking::Pickable::IGNORE,
                ))
                .id();
            commands.entity(button).add_child(badge);
        }
        commands.entity(grid).add_child(button);
    }
    let right = commands
        .spawn(Node {
            width: px(RIGHT_WIDTH),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(PITCH - BUTTON),
            ..default()
        })
        .id();
    let pair = commands
        .spawn(Node {
            column_gap: px(PITCH - BUTTON),
            ..default()
        })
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
        "Edit",
        RIGHT_WIDTH,
    );
    commands.entity(right).add_children(&[pair, manage]);
    commands.entity(widget).add_children(&[grid, right]);
    let controls = commands
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            ..default()
        })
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
        let text = commands
            .spawn(oteryn_client_ui_bevy::button_caption(
                label,
                skins.font.clone(),
            ))
            .id();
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
struct MenuBody;
#[derive(Clone, Copy, Component)]
pub(in crate::bevy_shell) enum MenuAction {
    Toggle,
    Zoom(i16),
}

fn menu_action(
    event: On<Activate>,
    controls: Query<(&MenuAction, &Node)>,
    bodies: Query<Entity, With<MenuBody>>,
    mut commands: Commands,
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
            for entity in &bodies {
                commands
                    .entity(entity)
                    .entry::<Node>()
                    .and_modify(|mut body| {
                        body.display = if body.display == Display::None {
                            Display::Flex
                        } else {
                            Display::None
                        };
                    });
            }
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
    let entity = art::spawn(commands, &skins.font, key, text, Vec2::new(width, BUTTON));
    commands
        .entity(entity)
        .insert((button, bevy::ui_widgets::Button))
        .observe(activate);
    entity
}

/// The grid buttons the player has enabled, in their order.
fn enabled(owner: &HostOwner) -> Vec<String> {
    owner
        .settings
        .preferences
        .toolbar_order
        .clone()
        .unwrap_or_else(|| DEFAULT.iter().map(|id| (*id).to_owned()).collect())
}

fn activate(
    event: On<Activate>,
    buttons: Query<&ControlButton>,
    mut owner: NonSendMut<HostOwner>,
    modal: crate::bevy_shell::game_ui::modal::ModalGuard,
    windows: crate::bevy_shell::ui::window_layout::OpenWindows,
    mut widgets: ResMut<SidebarWidgets>,
    mut manager: ResMut<super::Manager>,
) {
    if owner.modal_active() || owner.play.is_none() {
        return;
    }
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    let beside = matches!(
        button,
        ControlButton::Grid(_) | ControlButton::Extra(_) | ControlButton::Store
    ) && windows.only_windows();
    if !beside && !modal.allows(event.entity) {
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
        ControlButton::Manage => manager.open = true,
        // The skills and analytics buttons toggle their sidebar widgets; opening the skills
        // widget also asks the server for fresh values.
        ControlButton::Grid(Control::Skills) => {
            toggle_skills(&mut owner, &mut widgets);
        }
        ControlButton::Grid(Control::Analysers) => {
            widgets.toggle(Widget::AnalyticsSelector);
        }
        ControlButton::Grid(control) => {
            open_toolbar(&mut owner, control);
        }
        ControlButton::Extra(extra) => open_extra(&mut owner, extra),
    }
}

impl HostOwner {
    /// Reads the boss slots once no other boss request, as the catalogue, is pending.
    pub(in crate::bevy_shell) fn poll_boss_slots(&mut self) {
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

fn open_extra(owner: &mut HostOwner, extra: Extra) {
    match extra {
        Extra::PlayerGuide => {
            open_toolbar(owner, Control::Notices);
        }
        Extra::PreyWidget => {
            open_toolbar(owner, Control::Shortcut("prey"));
        }
        Extra::BossSlots => {
            if !owner.settings.preferences.panel_visible("bosstiary") {
                open_toolbar(owner, Control::Panel("bosstiary"));
            }
            owner.boss_slots_due = true;
            owner.poll_boss_slots();
        }
        Extra::LensHelp | Extra::ImbuementTracker | Extra::Friends => {
            let Some(play) = &owner.play else { return };
            match extra {
                Extra::LensHelp => {
                    play.link.lens_toggle();
                }
                Extra::ImbuementTracker => play.link.open_imbue_tracker(),
                _ => play.link.account_friends_open(),
            }
        }
    }
}

/// Shows the enabled grid buttons in the player's order.
pub(in crate::bevy_shell) fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut widgets: ResMut<SidebarWidgets>,
    grids: Query<(Entity, &Children), With<ControlGrid>>,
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
            node.display = if *saw_touch {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
    let enabled = enabled(owner);
    for (grid, children) in &grids {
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
            let rank = enabled.iter().position(|enabled| enabled == id);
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
        let current: Vec<Entity> = order.iter().map(|(_, entity)| *entity).collect();
        order.sort_by_key(|(rank, _)| *rank);
        if order.iter().map(|(_, entity)| *entity).ne(current) {
            let sorted: Vec<Entity> = order.into_iter().map(|(_, entity)| entity).collect();
            commands.entity(grid).insert_children(0, &sorted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        open_extra(&mut owner, Extra::BossSlots);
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
