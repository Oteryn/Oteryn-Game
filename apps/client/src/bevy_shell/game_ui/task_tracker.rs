//! Nonmodal task progress beside the map; the session remains the sole data owner.
use super::{
    super::{owner::HostOwner, ui::Skins},
    Sidebar,
    modal::ModalGuard,
};
use bevy::{
    prelude::*,
    ui_widgets::{Activate, Button},
};
use oteryn_client_ui::{prey, task_board};
use oteryn_client_ui_bevy as source;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
#[cfg(test)]
mod tests;
/// The name of the saved visibility of the character.
const REMEMBERED: &str = "task_tracker";
const REFRESH: Duration = Duration::from_secs(5);
#[derive(Component)]
struct Tracker(u64);
#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Weekly,
    Prey,
    Toggle,
    Close,
}
#[derive(Component)]
struct TrackerControl {
    generation: u64,
    kind: Destination,
}
#[derive(Resource, Default)]
struct State {
    generation: Option<u64>,
    next_refresh: Duration,
    root: Option<Entity>,
    text: String,
    collapsed: bool,
    remembered: Option<bool>,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(Update, project);
}
fn duration(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}
fn progress(name: &str, current: u32, required: u32) -> String {
    format!(
        "{name}: {current}/{required}{}",
        if current >= required {
            " (complete)"
        } else {
            ""
        }
    )
}
fn content(
    board: &task_board::TaskBoardPanel,
    prey: &prey::PreyPanel,
    names: &BTreeMap<u32, String>,
    server_time: Option<Duration>,
) -> String {
    let mut rows = vec!["Task tracker".to_owned()];
    if !prey.selected {
        rows.push("Prey unavailable in this session".into());
    } else if let Some(reply) = &prey.confirmed {
        let mut active = false;
        for slot in &reply.slots {
            if slot.state != 2 || slot.selected.is_empty() {
                continue;
            }
            active = true;
            rows.push(format!("Prey · {}", prey::slot_text(slot)));
            rows.push(format!(
                "Hunting time: {}",
                duration(u64::from(slot.hunting_seconds))
            ));
            if let Some(remaining) = super::prey::reroll_remaining(slot.free_reroll_at, server_time)
                && !remaining.is_zero()
            {
                let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
                rows.push(format!("Free reroll in {}", duration(seconds)));
            }
        }
        if !active {
            rows.push("No active Prey".into());
        }
    } else {
        rows.push("Loading Prey…".into());
    }
    if !board.selected {
        rows.push("Task Board unavailable in this session".into());
    } else if let Some(reply) = &board.weekly {
        let bounty = &reply.bounty;
        if bounty.selected != 0 {
            if let Some(offer) = bounty
                .active
                .as_ref()
                .or_else(|| bounty.offers.get(usize::from(bounty.selected - 1)))
            {
                rows.push(format!(
                    "Bounty · {}",
                    progress(
                        &task_board::creature_name(&offer.race),
                        bounty.current,
                        offer.required
                    )
                ));
                rows.push(format!(
                    "{} · {} XP · {} points · {} dust",
                    task_board::rarity_name(offer.grade),
                    offer.experience,
                    offer.points,
                    offer.dust
                ));
            }
        } else {
            rows.push("No active Bounty".into());
        }
        let weekly = &reply.weekly;
        if weekly.started {
            rows.push(format!(
                "Weekly · week {} · x{}",
                reply.period, weekly.multiplier
            ));
            for task in &weekly.kills {
                let name = if task.race.is_empty() {
                    "Any creature".into()
                } else {
                    task_board::creature_name(&task.race)
                };
                rows.push(progress(&name, task.current, task.required));
            }
            for task in &weekly.deliveries {
                let name = names
                    .get(&task.item)
                    .cloned()
                    .unwrap_or_else(|| format!("Item {}", task.item));
                rows.push(format!(
                    "{}{}",
                    progress(&name, task.current, task.required),
                    if task.delivered { " (delivered)" } else { "" }
                ));
            }
            rows.push(format!(
                "{} points · {} soulseals",
                weekly.pending_points, weekly.pending_soulseals
            ));
            rows.push(format!(
                "Kill XP {} · Delivery XP {}",
                weekly.kill_experience, weekly.delivery_experience
            ));
        } else {
            rows.push("No active Weekly Tasks".into());
        }
    } else {
        rows.push("Loading tasks…".into());
    }
    if let Some(feedback) = board.feedback() {
        rows.push(feedback.into());
    }
    if let Some(feedback) = prey.feedback {
        rows.push(feedback.into());
    }
    rows.push("Click to open Task Board".into());
    use oteryn_client_ui::localization::{Language, current};
    if current() == Language::Pl {
        for row in &mut rows {
            let translated = match row.as_str() {
                "Task tracker" => "Cele",
                "Loading Prey…" => "Wczytywanie zdobyczy…",
                "Loading tasks…" => "Wczytywanie zadań…",
                "This action is temporarily unavailable." => {
                    "Ta czynność jest chwilowo niedostępna."
                }
                "The server is busy. Try again shortly." => {
                    "Serwer jest zajęty. Spróbuj ponownie za chwilę."
                }
                "You are sending requests too quickly. Try again shortly." => {
                    "Zbyt wiele żądań. Spróbuj ponownie za chwilę."
                }
                "No active Prey" => "Brak aktywnej zdobyczy",
                "No active Bounty" => "Brak aktywnego zlecenia",
                "No active Weekly Tasks" => "Brak zadań tygodniowych",
                "Click to open Task Board" => "Otwórz tablicę zadań",
                _ => continue,
            };
            *row = translated.to_owned();
        }
    }
    rows.join("\n")
}
fn project(
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    sidebar: Res<Sidebar>,
    skins: Res<Skins>,
    time: Res<Time>,
    mut state: ResMut<State>,
) {
    #[cfg(feature = "live-ui")]
    if preview.is_some() {
        return;
    }
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if generation != state.generation {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        *state = State {
            generation,
            ..default()
        };
        if generation.is_some() && owner.recall::<bool>(REMEMBERED) == Some(true) {
            owner.task_tracker = generation;
        }
    }
    let visible = generation.is_some() && owner.task_tracker == generation;
    if generation.is_some() && state.remembered != Some(visible) {
        // The first look at a session only takes note of what it found.
        if state.remembered.is_some() {
            owner.remember(REMEMBERED, &visible);
        }
        state.remembered = Some(visible);
    }
    let Some(play) = &owner.play else {
        return;
    };
    let board = play.link.task_board_panel();
    let prey = play.link.prey_panel();
    if time.elapsed() >= state.next_refresh {
        state.next_refresh = time.elapsed().saturating_add(REFRESH);
        // Read-only queries use the existing capability and pending guards. Do not
        // interrupt selections or confirmation flows in either full editor.
        if !board.open {
            play.link
                .task_board_full_request(task_board::FullIntent::Refresh);
        }
        if !prey.open {
            play.link.prey_request(prey::Intent::Refresh);
        }
    }
    // The queries above also feed the prey tracker, so they go on while this one is hidden.
    if !visible {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        return;
    }
    let names = if board.daily_bounty_selected {
        let items: Vec<u32> = board
            .weekly
            .iter()
            .flat_map(|reply| &reply.weekly.deliveries)
            .map(|task| task.item)
            .collect();
        play.link.item_names(&items)
    } else {
        BTreeMap::new()
    };
    let server_time = super::prey::server_time_at(&play.link, Instant::now());
    let text = if state.collapsed {
        String::new()
    } else {
        content(&board, &prey, &names, server_time)
    };
    if state.root.is_some() && state.text == text {
        return;
    }
    if let Some(root) = state.root.take() {
        commands.entity(root).despawn();
    }
    let root = commands
        .spawn((
            Tracker(owner.generation()),
            Button,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                padding: UiRect::all(px(4.)),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .observe(open_board)
        .id();
    let label = commands
        .spawn(source::text(&text, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            // Keep the 11 px face's original 13 px leading, including wrapped
            // lines when the live editor changes the font size.
            bevy::text::LineHeight::RelativeToFont(13. / 11.),
            Node {
                width: percent(100.),
                min_width: px(0.),
                flex_shrink: 0.,
                padding: UiRect::bottom(px(2.)),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(label);
    for (kind, caption) in [
        (
            Destination::Toggle,
            if state.collapsed {
                "Show task tracker"
            } else {
                "Hide task tracker"
            },
        ),
        (Destination::Weekly, "Open weekly tasks"),
        (Destination::Prey, "Open Prey"),
        (Destination::Close, "Close task tracker"),
    ] {
        if state.collapsed && kind != Destination::Toggle {
            continue;
        }
        let control = commands
            .spawn((
                Button,
                TrackerControl {
                    generation: owner.generation(),
                    kind,
                },
            ))
            .observe(control)
            .id();
        if kind == Destination::Close {
            commands
                .entity(control)
                .try_insert(super::hud_panes::room::DockClose);
        }
        let text = commands
            .spawn(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(control).add_child(text);
        commands.entity(root).add_child(control);
    }
    commands.entity(sidebar.right_widgets).add_child(root);
    state.root = Some(root);
    state.text = text;
}
fn control(
    event: On<Activate>,
    nodes: Query<&TrackerControl>,
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let Ok(control) = nodes.get(event.entity) else {
        return;
    };
    if owner.modal_active()
        || !guard.allows(event.entity)
        || control.generation != owner.generation()
    {
        return;
    }
    if control.kind == Destination::Close {
        owner.task_tracker = None;
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    match control.kind {
        Destination::Close => {}
        Destination::Toggle => {
            state.collapsed = !state.collapsed;
        }
        Destination::Weekly => play.link.open_task_board_tab(true),
        Destination::Prey => play.link.open_prey(),
    }
}
fn open_board(
    event: On<Activate>,
    nodes: Query<&Tracker>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if owner.modal_active() || !guard.allows(event.entity) {
        return;
    }
    let Ok(tracker) = nodes.get(event.entity) else {
        return;
    };
    if tracker.0 != owner.generation() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.open_task_board();
    }
}
