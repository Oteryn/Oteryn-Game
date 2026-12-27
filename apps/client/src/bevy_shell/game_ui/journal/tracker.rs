use super::*;
use oteryn_client_ui::quest_log::QuestLine;

#[derive(Component)]
pub(super) struct Window {
    generation: u64,
    index: usize,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Control {
    Add,
    AutoAdd,
    AutoRemove,
    Close,
    Journal,
    Mission(u32, u32),
}
#[derive(Component)]
pub(super) struct ButtonAction {
    pub(super) kind: Control,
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
pub(super) fn install(app: &mut App) {
    app.init_resource::<Windows>()
        .add_systems(Update, (automate, project).chain());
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
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    owner: NonSend<HostOwner>,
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
                    crate::bevy_shell::window_drag::DraggableDialog,
                    GlobalZIndex(110),
                    BackgroundColor(Color::srgb_u8(65, 65, 65)),
                    crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
                    Node {
                        position_type: PositionType::Absolute,
                        right: px(10. + (index % 4) as f32 * 32.),
                        top: px(68. + index as f32 * 32.),
                        width: px(176.),
                        max_width: percent(94.),
                        row_gap: px(2.),
                        max_height: percent(75.),
                        overflow: Overflow::clip(),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect {
                            top: px(19.),
                            ..px(4.).all()
                        },
                        ..default()
                    },
                ))
                .id();
            #[cfg(feature = "live-ui")]
            if preview.is_some() {
                commands
                    .entity(entity)
                    .remove::<(
                        crate::bevy_shell::window_drag::DraggableDialog,
                        GlobalZIndex,
                    )>()
                    .try_insert((
                        super::super::hud_panes::PreviewTracker,
                        Name::new(format!("quest.tracker.{index}")),
                    ))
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
        source::dialog_caption(
            &mut commands,
            root,
            crate::bevy_shell::ui::toolbar::shortcut_label("Quest tracker"),
            skins.font.clone(),
        );
        let actions = commands
            .spawn(Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(2.),
                row_gap: px(2.),
                ..default()
            })
            .id();
        let body = commands
            .spawn((
                bevy::ui_widgets::ScrollArea,
                BackgroundColor(Color::srgb_u8(54, 54, 54)),
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2.),
                    padding: px(2.).all(),
                    max_height: px(200.),
                    height: px(75.),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_children(&[actions, body]);
        let button = |commands: &mut Commands, kind, label: &str| {
            let mission = matches!(kind, Control::Mission(..));
            let compact = matches!(kind, Control::Add | Control::Close);
            let entity = commands
                .spawn((
                    ButtonAction {
                        kind,
                        generation,
                        index,
                    },
                    source::button(
                        skins.buttons.clone(),
                        if compact {
                            83.
                        } else if mission {
                            160.
                        } else {
                            168.
                        },
                    ),
                ))
                .observe(activate)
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
                .spawn(source::button_caption(
                    if mission {
                        label
                    } else {
                        crate::bevy_shell::ui::toolbar::shortcut_label(label)
                    },
                    skins.font.clone(),
                ))
                .id();
            commands
                .entity(text)
                .entry::<TextFont>()
                .and_modify(|mut font| font.font_size = bevy::text::FontSize::Px(11.));
            commands.entity(text).try_insert((
                TextLayout::default(),
                Node {
                    max_width: percent(96.),
                    ..default()
                },
            ));
            commands.entity(entity).add_child(text);
            commands
                .entity(if mission { body } else { actions })
                .add_child(entity);
        };
        button(&mut commands, Control::Journal, "Open quest journal");
        if let Some((auto_add, auto_remove)) = automation {
            button(
                &mut commands,
                Control::AutoAdd,
                if auto_add {
                    "Auto-track new quests: On"
                } else {
                    "Auto-track new quests: Off"
                },
            );
            button(
                &mut commands,
                Control::AutoRemove,
                if auto_remove {
                    "Auto-untrack completed quests: On"
                } else {
                    "Auto-untrack completed quests: Off"
                },
            );
        }
        if !full {
            button(&mut commands, Control::Add, "New tracker window");
        }
        button(&mut commands, Control::Close, "Close tracker");
        let small_font = || {
            let mut font = source::font(skins.font.clone(), false);
            font.font_size = bevy::text::FontSize::Px(11.);
            font
        };
        if let Some(count) = &windows.mission_count {
            let text = commands.spawn(source::text(count, small_font())).id();
            commands.entity(text).try_insert((
                TextLayout::default(),
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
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
                TextColor(Color::srgb_u8(247, 247, 247)),
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ));
            commands.entity(body).add_child(heading);
            for mission in &line.missions {
                button(
                    &mut commands,
                    Control::Mission(line.quest_index, mission.mission_index),
                    &mission.name,
                );
                if !mission.text.is_empty() {
                    let description = commands
                        .spawn(source::text(&mission.text, small_font()))
                        .id();
                    commands.entity(description).try_insert((
                        TextLayout::default(),
                        Node {
                            width: percent(100.),
                            flex_shrink: 0.,
                            ..default()
                        },
                    ));
                    commands.entity(body).add_child(description);
                }
            }
        }
    }
}
fn activate(
    event: On<Activate>,
    actions: Query<&ButtonAction>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut windows: ResMut<Windows>,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    if !guard.allows(event.entity)
        || owner.modal_active()
        || action.generation != owner.generation()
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
        Control::Journal => {
            play.link.open_quest_log(true);
        }
        Control::Mission(q, m) => {
            play.link.quest_open_tracked_mission(q, m);
        }
    }
}
