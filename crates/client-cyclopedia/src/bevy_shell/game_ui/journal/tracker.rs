use super::{
    super::hud_panes::{
        context_menu,
        tracker::{self as chrome, Tool},
    },
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use oteryn_client_ui::quest_log::QuestLine;

#[derive(Component)]
pub struct Window {
    generation: u64,
    index: usize,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Add,
    AutoAdd,
    AutoRemove,
    Close,
    Journal,
    /// Opens the menu with the three above and the next one.
    Menu,
    /// Takes every quest out of the tracker, or only the completed ones.
    Clean(bool),
    Mission(u32, u32),
}
#[derive(Component)]
pub struct ButtonAction {
    pub kind: Control,
    generation: u64,
    index: usize,
}
#[derive(Resource, Default)]
struct Windows {
    generation: Option<u64>,
    slots: [bool; 8],
    lines: Vec<(String, QuestLine)>,
    mission_count: Option<String>,
    full: bool,
    automation: Option<(bool, bool)>,
}
pub fn install(app: &mut App) {
    app.init_resource::<Windows>()
        .add_systems(Update, (remember, automate, project).chain());
}

/// The generation and, once the tracker was restored, its settings.
type Kept = Option<(u64, Option<(bool, bool, bool)>)>;

/// The tracker gets its settings back at the next login of the character, and opens again
/// when it was open.
fn remember(owner: NonSend<HostOwner>, mut last: Local<Kept>) {
    let Some(play) = &owner.play else {
        *last = None;
        return;
    };
    let generation = owner.generation();
    if last.is_none_or(|(old, _)| old != generation) {
        if let Some((open, auto_add, auto_remove)) = owner.recall("quest_tracker") {
            play.link.quest_restore_tracker(open, auto_add, auto_remove);
        }
        *last = Some((generation, Some(play.link.quest_tracker_settings())));
        return;
    }
    let settings = Some(play.link.quest_tracker_settings());
    if *last != Some((generation, settings)) {
        *last = Some((generation, settings));
        owner.remember("quest_tracker", &settings);
    }
}
fn automate(owner: NonSend<HostOwner>, clock: Option<Res<Time<Real>>>) {
    if let Some(play) = &owner.play {
        let now = clock
            .and_then(|clock| clock.last_update())
            .unwrap_or_else(std::time::Instant::now);
        play.link.quest_tracker_tick(now);
    }
}
fn project(
    mut commands: Commands,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    owner: NonSend<HostOwner>,
    sidebar: Option<Res<super::super::Sidebar>>,
    skins: Res<Skins>,
    mut windows: ResMut<Windows>,
    roots: Query<(Entity, &Window)>,
) {
    let active = owner
        .play
        .as_ref()
        .filter(|p| p.link.quest_tracker_visible());
    let generation = active.map(|_| owner.generation());
    if generation != windows.generation {
        windows.slots = [false; 8];
        windows.slots[0] = active.is_some();
        windows.generation = generation;
    }
    let panel = active.map(|p| p.link.quest_panel());
    let automation = panel
        .as_ref()
        .filter(|p| p.tracker_automation_available())
        .map(|p| (p.tracker.auto_add, p.tracker.auto_remove));
    let mission_count = panel
        .as_ref()
        .filter(|p| p.state.mission_tracking)
        .map(labels::summary);
    let lines = panel
        .as_ref()
        .map(|panel| {
            oteryn_client_ui::quest_log::tracker_lines(panel)
                .into_iter()
                .map(|line| {
                    let mut line = line.clone();
                    if panel.tracker.hide_completed_missions {
                        line.missions.retain(|m| !m.done);
                    }
                    (panel.title(line.quest_index), line)
                })
                .collect()
        })
        .unwrap_or_default();
    let full = !windows.slots.contains(&false);
    let changed = windows.lines != lines
        || windows.full != full
        || windows.automation != automation
        || windows.mission_count != mission_count;
    windows.automation = automation;
    windows.full = full;
    let mut mounted = [None; 8];
    for (entity, window) in &roots {
        if Some(window.generation) == generation && windows.slots[window.index] {
            mounted[window.index] = Some(entity);
        } else {
            commands.entity(entity).despawn();
        }
    }
    windows.lines = lines;
    windows.mission_count = mission_count;
    let Some(generation) = generation else {
        return;
    };
    for (index, slot) in windows.slots.iter().enumerate() {
        if !slot {
            continue;
        }
        let root = if let Some(entity) = mounted[index] {
            if !changed {
                continue;
            }
            commands.entity(entity).despawn_related::<Children>();
            entity
        } else {
            let entity = commands
                .spawn((
                    Window { index, generation },
                    BackgroundColor(Color::srgb_u8(65, 65, 65)),
                    chrome::panel(&skins),
                    sheet::layout(
                        "quest_tracker.window",
                        Node {
                            position_type: PositionType::Absolute,
                            right: px(10. + (index % 4) as f32 * 32.),
                            top: px(68. + index as f32 * 32.),
                            width: px(176.),
                            max_width: percent(94.),
                            max_height: percent(75.),
                            overflow: Overflow::clip(),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    ),
                ))
                .observe(window_menu(generation, index))
                .id();
            #[cfg(feature = "live-ui")]
            let offline = preview.is_some();
            #[cfg(not(feature = "live-ui"))]
            let offline = false;
            #[cfg(feature = "live-ui")]
            if offline {
                commands.entity(entity).try_insert((
                    super::super::hud_panes::PreviewTracker,
                    Name::new(format!("quest.tracker.{index}")),
                ));
            }
            // The first tracker stands in the sidebar; the ones added to it float.
            let dock = sidebar
                .as_ref()
                .filter(|_| index == 0 && !offline)
                .map(|sidebar| sidebar.right_widgets);
            if let Some(dock) = dock {
                commands.entity(dock).add_child(entity);
            }
            if dock.is_none() && !offline {
                commands.entity(entity).try_insert((
                    crate::bevy_shell::window_drag::DraggableDialog,
                    GlobalZIndex(110),
                ));
            } else {
                commands
                    .entity(entity)
                    .entry::<Node>()
                    .and_modify(|mut node| {
                        node.position_type = PositionType::Relative;
                        node.right = Val::Auto;
                        node.top = Val::Auto;
                        node.width = percent(100.);
                        node.max_width = percent(100.);
                        node.max_height = Val::Auto;
                        node.flex_shrink = 0.;
                    });
            }
            entity
        };
        title_bar(&mut commands, &skins, root, generation, index);
        let body = commands
            .spawn((
                bevy::ui_widgets::ScrollArea,
                super::super::dialog::RememberScroll(
                    "quest_tracker",
                    u32::try_from(index).unwrap_or(u32::MAX),
                ),
                sheet::background("quest_tracker.body"),
                sheet::styled(
                    "quest_tracker.body",
                    Node {
                        width: percent(100.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(root).add_child(body);
        let button = |commands: &mut Commands, quest, mission, label: &str| {
            let entity = commands
                .spawn((
                    ButtonAction {
                        kind: Control::Mission(quest, mission),
                        generation,
                        index,
                    },
                    source::button(skins.buttons.clone(), 160.),
                ))
                .observe(activate)
                .observe(mission_menu(generation, quest, mission))
                .id();
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(move |mut node| {
                    node.flex_shrink = 0.;
                    node.max_width = percent(100.);
                    node.overflow = Overflow::clip();
                    node.height = Val::Auto;
                    node.min_height = px(20.);
                });
            let text = commands
                .spawn(source::button_caption(label, skins.font.clone()))
                .id();
            commands
                .entity(text)
                .entry::<TextFont>()
                .and_modify(|mut font| font.font_size = bevy::text::FontSize::Px(11.));
            commands.entity(text).try_insert((
                TextLayout::default(),
                sheet::styled(
                    "quest_tracker.title",
                    Node {
                        max_width: percent(96.),
                        ..default()
                    },
                ),
            ));
            commands.entity(entity).add_child(text);
            commands.entity(body).add_child(entity);
        };
        let small_font = || {
            let mut font = source::font(skins.font.clone(), false);
            font.font_size = bevy::text::FontSize::Px(11.);
            font
        };
        if let Some(count) = &windows.mission_count {
            let text = commands.spawn(source::text(count, small_font())).id();
            commands.entity(text).try_insert((
                TextLayout::default(),
                sheet::styled(
                    "quest_tracker.count",
                    Node {
                        max_width: percent(100.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ));
            commands.entity(body).add_child(text);
        }
        if windows.lines.is_empty() {
            let empty = commands
                .spawn(source::text(
                    labels::caption("No tracked entries"),
                    small_font(),
                ))
                .id();
            commands.entity(body).add_child(empty);
        }
        for (title, line) in &windows.lines {
            let heading = commands.spawn(source::text(title, small_font())).id();
            commands.entity(heading).try_insert((
                TextLayout::default(),
                sheet::text_color("quest_tracker.line"),
                sheet::styled(
                    "quest_tracker.line",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ));
            commands.entity(body).add_child(heading);
            for mission in &line.missions {
                button(
                    &mut commands,
                    line.quest_index,
                    mission.mission_index,
                    &mission.name,
                );
                if !mission.text.is_empty() {
                    let description = commands
                        .spawn(source::text(&mission.text, small_font()))
                        .observe(mission_menu(
                            generation,
                            line.quest_index,
                            mission.mission_index,
                        ))
                        .id();
                    commands.entity(description).try_insert((
                        // The text of a mission opens its menu too.
                        Pickable::default(),
                        TextLayout::default(),
                        sheet::styled(
                            "quest_tracker.mission",
                            Node {
                                width: percent(100.),
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                    ));
                    commands.entity(body).add_child(description);
                }
            }
        }
    }
}
/// The title bar of one window. What the player chooses seldom is in its menu.
fn title_bar(commands: &mut Commands, skins: &Skins, root: Entity, generation: u64, index: usize) {
    use crate::bevy_shell::{
        gameplay_dialogs::popup::context_caption, ui::toolbar::shortcut_label,
    };
    let bar = chrome::bar(
        commands,
        skins,
        root,
        super::super::parts::LocalPicture::whole(
            "images/skin/classic/icon-questtracker-widget.png",
            12,
            12,
        ),
        shortcut_label("Quest tracker"),
    );
    let action = |kind| ButtonAction {
        kind,
        generation,
        index,
    };
    let journal = Tool("widget-float", "»", shortcut_label("Open quest journal"));
    let options = Tool("widget-menu", "...", context_caption("Options", "Opcje"));
    let close = Tool("widget-close", "×", shortcut_label("Close tracker"));
    let journal = chrome::tool(commands, skins, bar, journal, action(Control::Journal));
    let options = chrome::tool(commands, skins, bar, options, action(Control::Menu));
    chrome::fold_tool(commands, skins, bar);
    let close = chrome::tool(
        commands,
        skins,
        bar,
        close,
        (
            action(Control::Close),
            super::super::hud_panes::room::DockClose,
        ),
    );
    for button in [journal, options, close] {
        // A button keeps its clicks, so the menu of the window hangs on it too.
        commands
            .entity(button)
            .observe(activate)
            .observe(window_menu(generation, index));
    }
}
/// What the entries of the trackers' menus need to act and to open.
#[derive(bevy::ecs::system::SystemParam)]
struct Menu<'w, 's> {
    owner: NonSend<'w, HostOwner>,
    guard: ModalGuard<'w, 's>,
    skins: Res<'w, Skins>,
    scale: Option<Res<'w, UiScale>>,
    commands: Commands<'w, 's>,
}
impl Menu<'_, '_> {
    fn open(&mut self, event: &On<PointerClick>, labels: &[&str]) -> Vec<Entity> {
        if event.button != PointerButton::Secondary
            || self.owner.input_locked()
            || !self.guard.allows(event.entity)
        {
            return Vec::new();
        }
        super::super::row_menu::open(
            &mut self.commands,
            &self.skins,
            self.scale.as_deref(),
            event.pointer.location().position,
            self.owner.generation(),
            labels,
        )
    }
}
/// The right button on a mission: take it out of the tracker.
fn mission_menu(
    generation: u64,
    quest: u32,
    mission: u32,
) -> impl Fn(On<PointerClick>, Menu) + Send + Sync + 'static {
    move |mut event, mut menu| {
        for entry in menu.open(&event, &[labels::caption("Remove")]) {
            event.propagate(false);
            menu.commands.entity(entry).observe(
                move |_: On<Activate>, owner: NonSend<HostOwner>| {
                    if owner.generation() == generation
                        && let Some(play) = &owner.play
                    {
                        play.link.quest_untrack(quest, mission);
                    }
                },
            );
        }
    }
}
/// The right button elsewhere on the tracker opens the menu of its title bar.
fn window_menu(
    generation: u64,
    index: usize,
) -> impl Fn(On<PointerClick>, Menu, Res<Windows>) + Send + Sync + 'static {
    move |mut event, mut menu, windows| {
        if event.button != PointerButton::Secondary
            || menu.owner.input_locked()
            || !menu.guard.allows(event.entity)
        {
            return;
        }
        event.propagate(false);
        let at = event.pointer.location().position;
        open_window_menu(&mut menu, &windows, at, generation, index);
    }
}
/// The settings of the tracker, one more window, and taking out all of it or what is completed.
fn open_window_menu(menu: &mut Menu, windows: &Windows, at: Vec2, generation: u64, index: usize) {
    use crate::bevy_shell::ui::toolbar::shortcut_label;
    let mut entries = Vec::new();
    if let Some((auto_add, auto_remove)) = windows.automation {
        entries.push((
            shortcut_label(if auto_add {
                "Auto-track new quests: On"
            } else {
                "Auto-track new quests: Off"
            }),
            Control::AutoAdd,
        ));
        entries.push((
            shortcut_label(if auto_remove {
                "Auto-untrack completed quests: On"
            } else {
                "Auto-untrack completed quests: Off"
            }),
            Control::AutoRemove,
        ));
    }
    if !windows.full {
        entries.push((shortcut_label("New tracker window"), Control::Add));
    }
    entries.push((labels::caption("Remove all quests"), Control::Clean(false)));
    entries.push((
        labels::caption("Remove completed quests"),
        Control::Clean(true),
    ));
    let captions: Vec<_> = entries.iter().map(|(caption, _)| *caption).collect();
    let opened = super::super::row_menu::open(
        &mut menu.commands,
        &menu.skins,
        menu.scale.as_deref(),
        at,
        generation,
        &captions,
    );
    for (entry, (_, kind)) in opened.into_iter().zip(entries) {
        menu.commands
            .entity(entry)
            .try_insert(ButtonAction {
                kind,
                generation,
                index,
            })
            .observe(activate);
    }
}
fn activate(
    event: On<Activate>,
    actions: Query<&ButtonAction>,
    places: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut menu: Menu,
    mut windows: ResMut<Windows>,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let Some(play) = &menu.owner.play else {
        return;
    };
    if !menu.guard.allows(event.entity)
        || menu.owner.input_locked()
        || action.generation != menu.owner.generation()
        || !play.link.quest_tracker_visible()
        || !windows.slots[action.index]
    {
        return;
    }
    match action.kind {
        Control::Add => {
            if let Some(slot) = windows.slots.iter_mut().find(|slot| !**slot) {
                *slot = true;
            }
        }
        Control::AutoAdd | Control::AutoRemove => play
            .link
            .quest_toggle_tracker_automation(action.kind == Control::AutoRemove),
        Control::Close => {
            windows.slots[action.index] = false;
            if !windows.slots.contains(&true) {
                play.link.quest_close_tracker();
            }
        }
        // The journal shows the quests and the spells in one window.
        Control::Journal => {
            play.link.spellbook_set_open(false);
            play.link.open_quest_log(true);
        }
        Control::Clean(completed) => {
            play.link.quest_clean_tracker(completed);
        }
        Control::Menu => {
            if let Ok((node, place)) = places.get(event.entity) {
                let at = context_menu::below(node, place, menu.scale.as_deref());
                open_window_menu(&mut menu, &windows, at, action.generation, action.index);
            }
        }
        Control::Mission(q, m) => {
            play.link.spellbook_set_open(false);
            play.link.quest_open_tracked_mission(q, m);
        }
    }
}

#[cfg(test)]
#[test]
fn a_closed_tracker_gets_its_settings_back_and_stays_closed()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, _outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    let mut owner = HostOwner::new(None)?;
    owner.enter_character(Some([1; 16]));
    owner.remember("quest_tracker", &Some((false, true, true)));
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(owner).add_systems(Update, remember);
    app.update();
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("no play")?;
    assert_eq!(play.link.quest_tracker_settings(), (false, true, true));
    Ok(())
}
