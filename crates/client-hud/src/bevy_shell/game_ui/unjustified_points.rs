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
    last_query: Option<(u64, std::time::Duration)>,
}
#[derive(Component)]
pub struct Control(pub u64);
/// What the server refused or has not said yet.
#[derive(Component)]
pub struct Details;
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
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.party_skull_panel())
        .filter(|p| p.open);
    if state.generation == owner.generation() && same_display(state.panel.as_ref(), panel.as_ref())
    {
        return;
    }
    if (state.generation != owner.generation() || panel.is_none())
        && let Some(root) = state.root.take()
    {
        commands.entity(root).despawn();
        state.content = None;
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
        .spawn((frame::Below, sheet::named("unjustified.body")))
        .id();
    commands.entity(root).add_child(content);
    state.content = Some(content);
    let answered = panel.selected && panel.unjustified.is_some();
    let root = commands
        .spawn((
            Details,
            sheet::styled(
                "unjustified.details",
                Node {
                    display: if answered {
                        Display::None
                    } else {
                        Display::Flex
                    },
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
    } else if panel.unjustified.is_none() && !panel.pending {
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
        .try_insert((TextLayout::default(), sheet::named("unjustified.text")))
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
