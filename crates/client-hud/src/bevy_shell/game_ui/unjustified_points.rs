//! Unjustified points: server-observed counters and skull risk, without inferred kill limits.
use super::super::{
    owner::{HostOwner, Phase},
    ui::Skins,
};
use super::modal::ModalGuard;
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::party_skull::{Intent, Panel};
use oteryn_client_ui_bevy as source;
pub mod frame;
pub mod summary;
#[derive(Resource, Default)]
pub struct State {
    pub generation: u64,
    pub panel: Option<Panel>,
    pub root: Option<Entity>,
    content: Option<Entity>,
    expanded: bool,
    last_query: Option<(u64, std::time::Duration)>,
}
#[derive(Component)]
pub struct Control(pub u64);
#[derive(Component)]
pub struct RiskFill;
#[derive(Component)]
pub struct Details;
#[derive(Component)]
pub struct Toggle(pub u64);
#[derive(Component)]
struct TimerLabel;
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<frame::Shape>()
        .add_systems(
            Update,
            (
                frame::remember,
                observe,
                project,
                frame::shape,
                summary::draw,
                summary::hint,
            )
                .chain(),
        );
}
// Read-only polling is bounded and never overlaps the owning query.
fn observe(owner: NonSend<HostOwner>, time: Res<Time<Real>>, mut state: ResMut<State>) {
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
    else {
        state.last_query = None;
        return;
    };
    let panel = play.link.party_skull_panel();
    if !panel.open {
        state.last_query = None;
        return;
    }
    let now = time.elapsed();
    let generation = owner.generation();
    match state.last_query {
        Some((old, at)) if old == generation => {
            if now.saturating_sub(at) >= std::time::Duration::from_secs(2)
                && !panel.pending
                && !owner.input_locked()
                && !play.view.gameplay_input_blocked(&play.link)
            {
                play.link.party_skull_request(Intent::PvpStatus);
                state.last_query = Some((generation, now));
            }
        }
        _ => state.last_query = Some((generation, now)),
    }
}
fn pl() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
pub fn timer_text(panel: &Panel, elapsed_ms: u64) -> String {
    let Some(timer) = panel.skull_timer else {
        return if pl() {
            "Brak czasu oznaczenia".into()
        } else {
            "Skull duration unavailable".into()
        };
    };
    // Keep the authoritative skull until a new observation; reaching zero is not a removal event.
    let name = match timer.skull {
        0 => "No",
        1 => "Yellow",
        2 => "Green",
        3 => "White",
        4 => "Red",
        5 => "Black",
        6 => "Orange",
        _ => "Unknown",
    };
    if pl() {
        if timer.skull == 0 {
            return "Brak czaszki".into();
        }
        let colour = [
            "",
            "żółta",
            "zielona",
            "biała",
            "czerwona",
            "czarna",
            "pomarańczowa",
        ]
        .get(timer.skull as usize)
        .unwrap_or(&"nieznana");
        return match timer.remaining_seconds(elapsed_ms) {
            Some(n) => format!("Czaszka ({colour}) • {n} s"),
            None => format!("Czaszka ({colour}) • brak czasu"),
        };
    }
    match timer.remaining_seconds(elapsed_ms) {
        Some(seconds) => format!("{name} skull: {seconds}s remaining"),
        None => format!("{name} skull: expiry unavailable"),
    }
}
/// The window asks again every two seconds. Neither the question nor an equal answer may draw it
/// anew: a line that comes and goes would move everything under it.
fn same_display(shown: Option<&Panel>, next: Option<&Panel>) -> bool {
    let (Some(shown), Some(next)) = (shown, next) else {
        return shown.is_none() && next.is_none();
    };
    if next.pending && shown.unjustified.is_some() && next.unjustified.is_some() {
        return true;
    }
    let (mut shown, mut next) = (shown.clone(), next.clone());
    for panel in [&mut shown, &mut next] {
        panel.pending &= panel.unjustified.is_none();
        panel.status_received_at = None;
    }
    shown == next
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut timers: Query<&mut Text, With<TimerLabel>>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.party_skull_panel())
        .filter(|p| p.open);
    let timer = panel
        .as_ref()
        .map(|p| {
            timer_text(
                p,
                p.status_received_at.map_or(0, |at| {
                    u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
                }),
            )
        })
        .unwrap_or_default();
    for mut text in &mut timers {
        if text.0 != timer {
            text.0.clone_from(&timer);
        }
    }
    if state.generation == owner.generation() && same_display(state.panel.as_ref(), panel.as_ref())
    {
        return;
    }
    if (state.generation != owner.generation() || panel.is_none())
        && let Some(root) = state.root.take()
    {
        commands.entity(root).despawn();
        state.content = None;
        state.expanded = false;
    }
    state.generation = owner.generation();
    state.panel = panel;
    let Some(panel) = state.panel.clone() else {
        return;
    };
    let root = if let Some(root) = state.root {
        root
    } else {
        let root = commands
            .spawn((
                GlobalZIndex(150),
                bevy::ui_widgets::ScrollArea,
                bevy::input_focus::tab_navigation::TabGroup::new(5),
                crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
                sheet::styled(
                    "unjustified_points.window",
                    crate::bevy_shell::ui::window_layout::window(
                        frame::ID,
                        Node {
                            position_type: PositionType::Absolute,
                            min_height: px(super::otui::UNJUSTIFIEDPOINTS[1]),
                            max_width: percent(95.),
                            max_height: percent(85.),
                            overflow: Overflow::scroll_y(),
                            // `frame::shape` changes the padding of a minimised window.
                            padding: UiRect {
                                top: px(22.),
                                bottom: px(6.),
                                left: px(6.),
                                right: px(6.),
                            },
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    )
                    .1,
                ),
            ))
            .id();
        let caption = source::dialog_caption(
            &mut commands,
            root,
            crate::bevy_shell::ui::toolbar::shortcut_label("Unjustified Points"),
            skins.font.clone(),
        );
        crate::bevy_shell::game_ui::parts::caption_icon(
            &mut commands,
            &skins,
            caption,
            "images/skin/classic/icon-unjustified-points-widget.png",
        );
        frame::title(&mut commands, &skins, root, caption, owner.generation());
        let actions = commands
            .spawn((
                frame::Below,
                sheet::styled(
                    "unjustified.actions",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(root).add_child(actions);
        let toggle = commands
            .spawn((
                source::button(skins.buttons.clone(), 60.),
                Toggle(owner.generation()),
            ))
            .observe(toggle_details)
            .id();
        let caption = commands
            .spawn(source::button_caption(
                if pl() { "Szczegóły" } else { "Details" },
                skins.font.clone(),
            ))
            .id();
        commands.entity(toggle).add_child(caption);
        commands.entity(actions).add_child(toggle);
        let summary = summary::spawn(&mut commands, &skins);
        commands.entity(summary).try_insert(frame::Below);
        commands.entity(root).add_child(summary);
        state.root = Some(root);
        root
    };
    if let Some(content) = state.content.take() {
        commands.entity(content).despawn();
    }
    let content = commands
        .spawn((
            frame::Below,
            sheet::styled(
                "unjustified.body",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(content);
    state.content = Some(content);
    // A server error is told even while the details are closed.
    let compact = panel.selected && panel.unjustified.is_some();
    let root = commands
        .spawn((
            Details,
            sheet::styled(
                "unjustified.details",
                Node {
                    display: if compact && !state.expanded {
                        Display::None
                    } else {
                        Display::Flex
                    },
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(content).add_child(root);
    label(
        &mut commands,
        &skins,
        root,
        if panel.pending && panel.unjustified.is_none() {
            if pl() {
                "Oczekiwanie na serwer"
            } else {
                "Waiting for the server"
            }
        } else {
            &panel.feedback
        },
    );
    if !panel.selected {
        label(
            &mut commands,
            &skins,
            root,
            if pl() {
                "Punkty PvP niedostępne w tej sesji"
            } else {
                "Unjustified points unavailable in this session"
            },
        );
    } else if let Some(snapshot) = &panel.unjustified {
        label(&mut commands, &skins, root, &snapshot.text());
        if let Some(situations) = &snapshot.open_situations {
            label(
                &mut commands,
                &skins,
                root,
                &if pl() {
                    format!("Aktywne sytuacje PvP: {}", situations.len())
                } else {
                    format!("Open PvP situations: {} (at observation)", situations.len())
                },
            );
        }
        let timer = label(&mut commands, &skins, root, &timer);
        commands.entity(timer).try_insert(TimerLabel);
        for (index, window) in snapshot.windows.iter().enumerate() {
            for (name, limit, color) in [
                ("Red", Some(window.limit_milli), Color::srgb_u8(200, 55, 55)),
                (
                    "Black",
                    panel.black_limits_milli.map(|limits| limits[index]),
                    Color::srgb_u8(100, 100, 100),
                ),
            ] {
                let period = if pl() {
                    ["Dzień", "Tydzień", "Miesiąc"][index]
                } else {
                    ["Daily", "Weekly", "Monthly"][index]
                };
                let name = if pl() {
                    if name == "Red" { "czerwona" } else { "czarna" }
                } else {
                    name
                };
                let Some(limit) = limit.filter(|limit| *limit > 0) else {
                    label(
                        &mut commands,
                        &skins,
                        root,
                        &if pl() {
                            format!("{period} • {name}: brak limitu")
                        } else {
                            format!("{period} {name} threshold unavailable")
                        },
                    );
                    continue;
                };
                let remaining = limit.saturating_sub(window.points_milli);
                label(
                    &mut commands,
                    &skins,
                    root,
                    &format!(
                        "{period} {name}: {}.{:03} {} / {}.{:03}",
                        remaining / 1000,
                        remaining % 1000,
                        if pl() { "pozostało" } else { "points left" },
                        limit / 1000,
                        limit % 1000
                    ),
                );
                let track = commands
                    .spawn((
                        sheet::styled(
                            "unjustified.bar",
                            Node {
                                width: percent(100.),
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                        sheet::background("unjustified.bar"),
                    ))
                    .id();
                let ratio = window.points_milli.min(limit) as f64 / limit as f64;
                let fill = commands
                    .spawn((
                        RiskFill,
                        crate::bevy_shell::local_art::skin::Dress::Points,
                        sheet::styled(
                            "unjustified.bar.fill",
                            Node {
                                width: percent((ratio * 100.) as f32),
                                height: percent(100.),
                                ..default()
                            },
                        ),
                        BackgroundColor(color),
                    ))
                    .id();
                commands.entity(track).add_child(fill);
                commands.entity(root).add_child(track);
            }
        }
    } else if !panel.pending {
        label(
            &mut commands,
            &skins,
            root,
            if pl() {
                "Brak danych PvP."
            } else {
                "No PvP observation received."
            },
        );
    }
}
fn label(commands: &mut Commands, skins: &Skins, root: Entity, text: &str) -> Entity {
    let child = commands
        .spawn(source::text(text, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "unjustified.text",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(child);
    child
}
pub fn period_color(i: usize, ratio: f64) -> Color {
    let (green, yellow) = [(1. / 3., 2. / 3.), (0.4, 0.6), (0.4, 0.8)][i];
    if ratio <= green {
        Color::srgb_u8(60, 178, 71)
    } else if ratio <= yellow {
        Color::srgb_u8(226, 168, 48)
    } else {
        Color::srgb_u8(230, 30, 30)
    }
}
fn toggle_details(
    event: On<Activate>,
    toggles: Query<&Toggle>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) || owner.phase != Phase::Playing || owner.input_locked() {
        return;
    }
    if toggles
        .get(event.entity)
        .is_ok_and(|toggle| toggle.0 == owner.generation())
        && state
            .panel
            .as_ref()
            .is_some_and(|panel| panel.selected && panel.unjustified.is_some())
    {
        state.expanded = !state.expanded;
        state.panel = None;
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || owner.phase != Phase::Playing || owner.input_locked() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.0 != owner.generation() {
        return;
    }
    if let Some(play) = &owner.play {
        if !play.link.party_skull_panel().open {
            return;
        }
        play.link.party_skull_close();
    }
}
