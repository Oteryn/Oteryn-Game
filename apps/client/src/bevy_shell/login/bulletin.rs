//! Retained admission news and calendar, independent of the connection form lifecycle.
use super::{login_state::Bulletin as State, *};
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::ScrollArea;

#[derive(Component)]
struct Dialog;
#[derive(Component)]
struct Body;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Action {
    News,
    Calendar,
    Previous,
    Next,
    Close,
}

pub(super) fn install(app: &mut App) {
    app.add_message::<bevy::input::keyboard::KeyboardInput>();
    app.add_systems(
        Update,
        (keyboard, project, paint).chain().after(super::project),
    );
}
pub(super) fn featured_hint(commands: &mut Commands, sans: &Handle<Font>) -> Entity {
    use std::hash::{BuildHasher, RandomState};
    let hints = [
        (
            "control-battle",
            "Lista",
            "Filtry listy walki pomogą Ci znaleźć pobliskie stworzenia.",
        ),
        (
            "control-spellbook",
            "Czary",
            "W księdze zaklęć sprawdzisz wymagania każdego czaru.",
        ),
    ];
    let index = RandomState::new().hash_one("login hint") as usize % hints.len();
    let (key, fallback, message) = hints[index];
    let hint = commands
        .spawn((
            sheet::styled(
                "login.featured_hint",
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Paint(Role::NewsHint),
            Pickable::IGNORE,
        ))
        .id();
    let icon =
        crate::bevy_shell::game_ui::art::spawn(commands, sans, key, fallback, Vec2::splat(30.));
    let caption = commands
        .spawn((
            front_page::label(message, sans, 12., Role::NewsHint),
            sheet::styled(
                "login.featured_hint.text",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(hint).add_children(&[icon, caption]);
    hint
}
#[derive(Component)]
struct NewsScroll;
#[derive(Component)]
struct MonthNavigation;

pub(super) fn setup(commands: &mut Commands, sans: &Handle<Font>) {
    let modal = commands
        .spawn((
            Dialog,
            GameModal,
            // Over the sign-in's own message box, which can still be open under the news.
            GlobalZIndex(161),
            sheet::styled(
                "login.news.overlay",
                Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..front_page::full()
                },
            ),
            Paint(Role::NewsScrim),
        ))
        .id();
    let panel = commands
        .spawn((
            super::super::window_drag::DraggableDialog,
            TabGroup {
                order: 3,
                modal: true,
            },
            sheet::styled(
                "login.news.panel",
                Node {
                    max_width: percent(94.),
                    max_height: percent(92.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            Paint(Role::NewsPanel),
            ChildOf(modal),
        ))
        .id();
    commands.spawn((
        front_page::label("Wieści z Oteryn", sans, 23., Role::NewsPanel),
        ChildOf(panel),
    ));
    let nav = commands
        .spawn((
            sheet::styled(
                "login.news.months",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    let scroll = commands
        .spawn((
            NewsScroll,
            ScrollArea,
            ScrollPosition::default(),
            sheet::styled(
                "login.news.scroll",
                Node {
                    flex_grow: 1.,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            Paint(Role::NewsPage),
            ChildOf(panel),
        ))
        .id();
    commands.spawn((
        Body,
        front_page::label("", sans, 14., Role::NewsPage),
        bevy::text::LineHeight::RelativeToFont(1.52),
        sheet::styled(
            "login.news.text",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
        ChildOf(scroll),
    ));
    let footer = commands
        .spawn((
            sheet::styled(
                "login.news.footer",
                Node {
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    commands.spawn((
        MonthNavigation,
        front_page::label("←  →   Zmień miesiąc", sans, 12., Role::NewsPage),
        ChildOf(footer),
    ));
    for (index, (action, caption)) in [
        (Action::News, "Aktualności"),
        (Action::Calendar, "Kalendarz"),
        (Action::Previous, "‹  Poprzedni miesiąc"),
        (Action::Next, "Następny miesiąc  ›"),
        (Action::Close, "Zamknij  ·  Esc"),
    ]
    .into_iter()
    .enumerate()
    {
        let close = action == Action::Close;
        let role = if close {
            Role::NewsClose
        } else {
            Role::NewsButton
        };
        let button = commands
            .spawn((
                action,
                bevy::ui_widgets::Button,
                TabIndex(index as i32),
                Hovered::default(),
                sheet::styled(
                    "login.news.button",
                    Node {
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                Paint(role),
                ChildOf(if close { footer } else { nav }),
            ))
            .observe(activate)
            .id();
        if matches!(action, Action::Previous | Action::Next) {
            commands.entity(button).insert(MonthNavigation);
        }
        commands.spawn((front_page::label(caption, sans, 12., role), ChildOf(button)));
    }
}

/// Bulletin buttons with their resting paint and interaction state.
type PaintedButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Action,
        &'static Paint,
        &'static Hovered,
        Has<Pressed>,
        &'static mut BackgroundColor,
        &'static mut BorderColor,
    ),
>;

fn paint(
    owner: NonSend<HostOwner>,
    focus: Res<InputFocus>,
    theme: Theme,
    mut buttons: PaintedButtons,
) {
    if !owner.login.bulletin.visible {
        return;
    }
    let calendar = owner.login.bulletin.calendar;
    for (id, action, rest, hovered, pressed, mut fill, mut edge) in &mut buttons {
        let selected = *action
            == if calendar {
                Action::Calendar
            } else {
                Action::News
            };
        let hot = hovered.0 || focus.get() == Some(id);
        let shown = match (*action == Action::Close, pressed, hot, selected) {
            (true, true, _, _) => Role::NewsClosePressed,
            (true, false, true, _) => Role::NewsCloseHover,
            (_, true, _, _) => Role::NewsButtonPressed,
            (_, _, true, _) => Role::NewsButtonHover,
            (_, _, _, true) => Role::NewsButtonSelected,
            _ => rest.0,
        };
        let outline = match (*action == Action::Close, hot, selected) {
            (true, true, _) => Role::NewsCloseHover,
            (_, true, _) => Role::NewsButtonHover,
            (_, _, true) => Role::NewsButtonSelected,
            _ => rest.0,
        };
        fill.set_if_neq(BackgroundColor(theme.fill(shown)));
        edge.set_if_neq(theme.border(outline));
    }
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
) {
    if !owner.login.bulletin.visible || !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    apply(&mut owner.login.bulletin, *action);
}
fn apply(state: &mut State, action: Action) {
    match action {
        Action::Close => state.visible = false,
        Action::News => state.calendar = false,
        Action::Calendar => state.calendar = true,
        Action::Previous | Action::Next => {
            if let Some(browser) = &mut state.browser {
                state.calendar = true;
                if matches!(action, Action::Previous) {
                    browser.previous_month();
                } else {
                    browser.next_month();
                }
            }
        }
    }
    state.refresh();
}
fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    dialogs: Query<Entity, With<Dialog>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
) {
    if owner.login.bulletin.visible && dialogs.iter().any(|entity| guard.allows(entity)) {
        for key in keys.read() {
            if key.repeat || key.state != bevy::input::ButtonState::Pressed {
                continue;
            }
            let action = match key.key_code {
                KeyCode::Escape => Action::Close,
                KeyCode::ArrowLeft => Action::Previous,
                KeyCode::ArrowRight => Action::Next,
                _ => continue,
            };
            apply(&mut owner.login.bulletin, action);
            if action == Action::Close {
                break;
            }
        }
    } else {
        keys.clear();
    }
}
#[allow(clippy::too_many_arguments)] // Dialog, navigation, body and scroll of one bulletin are separate queries.
fn project(
    mut owner: NonSendMut<HostOwner>,
    mut dialogs: Query<&mut Node, With<Dialog>>,
    mut navigation: Query<&mut Node, (With<MonthNavigation>, Without<Dialog>)>,
    mut bodies: Query<&mut Text, With<Body>>,
    mut scrolls: Query<&mut ScrollPosition, With<NewsScroll>>,
    actions: Query<(Entity, &Action)>,
    mut focus: ResMut<InputFocus>,
    mut shown: Local<bool>,
) {
    let visible = owner.login.bulletin.visible;
    for mut node in &mut dialogs {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if visible {
        let state = &mut owner.login.bulletin;
        for mut node in &mut navigation {
            let display = if state.browser.is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
        if !state.calendar
            && state.browser.is_some()
            && state.news_day != Some(login_state::day_number(std::time::SystemTime::now()))
        {
            state.refresh();
        }
        let value = state.text();
        for mut text in &mut bodies {
            if text.0 != value {
                text.0 = value.to_owned();
                for mut scroll in &mut scrolls {
                    scroll.0.y = 0.;
                }
            }
        }
    }
    if visible && !*shown {
        if let Some((entity, _)) = actions
            .iter()
            .find(|(_, action)| matches!(action, Action::Close))
        {
            focus.set(entity, FocusCause::Navigated);
        }
    } else if !visible
        && *shown
        && focus
            .get()
            .is_some_and(|entity| actions.get(entity).is_ok())
    {
        focus.clear();
    }
    *shown = visible;
}

#[cfg(test)]
#[path = "bulletin_tests.rs"]
mod tests;
