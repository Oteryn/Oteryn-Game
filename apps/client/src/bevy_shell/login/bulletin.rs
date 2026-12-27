//! Retained admission news and calendar, independent of the connection form lifecycle.
use super::*;
use bevy::ui_widgets::ScrollArea;

#[derive(Default)]
pub(in crate::bevy_shell) struct State {
    browser: Option<crate::bulletin::Browser>,
    pub visible: bool,
    calendar: bool,
    body: String,
    news_day: Option<u64>,
}
impl State {
    pub fn receive(&mut self, document: &str) -> Result<(), String> {
        let mut browser = crate::bulletin::Browser::default();
        browser.replace(document)?;
        self.browser = Some(browser);
        self.calendar = false;
        self.visible = true;
        self.refresh();
        Ok(())
    }
    fn text(&self) -> &str {
        if self.body.is_empty() {
            if self.calendar {
                "Zaloguj się, aby zobaczyć kalendarz wydarzeń."
            } else {
                "Zaloguj się, aby zobaczyć aktualności i zapowiedzi wydarzeń."
            }
        } else {
            &self.body
        }
    }
    fn refresh(&mut self) {
        if let Some(browser) = &self.browser {
            let now = std::time::SystemTime::now();
            self.news_day = Some(day_number(now));
            self.body = if self.calendar {
                browser.month_pl()
            } else {
                browser.admission_news_pl(now)
            };
        }
    }
}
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
const GOLD: Color = Color::srgb_u8(231, 198, 134);
const CREAM: Color = Color::srgb_u8(246, 234, 209);
const LIGHT: Color = Color::srgb_u8(212, 221, 211);
const LINE: Color = Color::srgba_u8(205, 179, 116, 95);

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
            Name::new("login.featured_hint"),
            Node {
                width: percent(100.),
                min_height: px(62.),
                padding: UiRect::all(px(8.)),
                column_gap: px(10.),
                align_items: AlignItems::Center,
                border: UiRect::top(px(1.)),
                ..default()
            },
            BorderColor::all(LINE),
            BackgroundColor(Color::srgba_u8(6, 18, 14, 110)),
            Pickable::IGNORE,
        ))
        .id();
    let icon =
        crate::bevy_shell::game_ui::art::spawn(commands, sans, key, fallback, Vec2::splat(30.));
    let caption = commands
        .spawn((
            front_page::label(message, sans, 12., LIGHT),
            Node {
                width: px(220.),
                flex_grow: 1.,
                min_width: px(0.),
                ..default()
            },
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
            GlobalZIndex(160),
            Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..front_page::full()
            },
            BackgroundColor(Color::srgba_u8(1, 10, 7, 178)),
        ))
        .id();
    let panel = commands
        .spawn((
            super::super::window_drag::DraggableDialog,
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                width: px(606.),
                max_width: percent(94.),
                height: px(406.),
                max_height: percent(92.),
                padding: UiRect::axes(px(22.), px(18.)),
                flex_direction: FlexDirection::Column,
                border: UiRect::all(px(1.)),
                row_gap: px(14.),
                ..default()
            },
            BackgroundGradient::from(LinearGradient::to_right(vec![
                ColorStop::new(Color::srgb_u8(32, 49, 40), percent(0.)),
                ColorStop::new(Color::srgb_u8(19, 34, 28), percent(100.)),
            ])),
            BorderColor::all(Color::srgb_u8(158, 133, 86)),
            ChildOf(modal),
        ))
        .id();
    commands.spawn((
        front_page::label("Wieści z Oteryn", sans, 23., CREAM),
        ChildOf(panel),
    ));
    let nav = commands
        .spawn((
            Node {
                column_gap: px(7.),
                row_gap: px(5.),
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    let scroll = commands
        .spawn((
            NewsScroll,
            ScrollArea,
            ScrollPosition::default(),
            Node {
                flex_grow: 1.,
                min_height: px(0.),
                border: UiRect::all(px(1.)),
                padding: UiRect::all(px(17.)),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BorderColor::all(LINE),
            BackgroundColor(Color::srgba_u8(5, 17, 13, 135)),
            ChildOf(panel),
        ))
        .id();
    commands.spawn((
        Body,
        front_page::label("", sans, 14., LIGHT),
        bevy::text::LineHeight::RelativeToFont(1.52),
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
        ChildOf(scroll),
    ));
    let footer = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                flex_shrink: 0.,
                column_gap: px(12.),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    commands.spawn((
        MonthNavigation,
        front_page::label("←  →   Zmień miesiąc", sans, 12., LIGHT),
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
        let button = commands
            .spawn((
                action,
                bevy::ui_widgets::Button,
                TabIndex(index as i32),
                Hovered::default(),
                Node {
                    height: px(33.),
                    padding: UiRect::horizontal(px(12.)),
                    border: UiRect::all(px(1.)),
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(LINE),
                ChildOf(if close { footer } else { nav }),
            ))
            .observe(activate)
            .id();
        if matches!(action, Action::Previous | Action::Next) {
            commands.entity(button).insert(MonthNavigation);
        }
        commands.spawn((
            front_page::label(
                caption,
                sans,
                12.,
                if close {
                    Color::srgb_u8(39, 31, 15)
                } else {
                    CREAM
                },
            ),
            ChildOf(button),
        ));
    }
}

fn paint(
    owner: NonSend<HostOwner>,
    focus: Res<InputFocus>,
    mut buttons: Query<(
        Entity,
        &Action,
        &Hovered,
        Has<Pressed>,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    if !owner.login.bulletin.visible {
        return;
    }
    let calendar = owner.login.bulletin.calendar;
    for (id, action, hovered, pressed, mut fill, mut edge) in &mut buttons {
        let selected = *action
            == if calendar {
                Action::Calendar
            } else {
                Action::News
            };
        let hot = hovered.0 || focus.get() == Some(id);
        let color = match (*action == Action::Close, pressed, hot, selected) {
            (true, true, _, _) => Color::srgb_u8(210, 172, 111),
            (true, false, true, _) => Color::srgb_u8(247, 217, 158),
            (true, _, _, _) => GOLD,
            (_, true, _, _) => Color::srgb_u8(69, 77, 51),
            (_, _, true, _) => Color::srgb_u8(57, 77, 59),
            (_, _, _, true) => Color::srgb_u8(47, 66, 50),
            _ => Color::NONE,
        };
        fill.set_if_neq(BackgroundColor(color));
        edge.set_if_neq(BorderColor::all(if hot || selected { GOLD } else { LINE }));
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
fn day_number(now: std::time::SystemTime) -> u64 {
    now.duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400
}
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
            && state.news_day != Some(day_number(std::time::SystemTime::now()))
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
