//! Retained diagnostic console. Opening a page never starts or stops recording.
use super::{
    super::{
        game_ui::{
            GameModal, LocksInput,
            modal::{CapturesKeys, ModalGuard},
        },
        owner::HostOwner,
        ui::Skins,
        window_drag::DraggableDialog,
    },
    capture::Dashboard,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabGroup,
    prelude::*,
    ui_widgets::{Activate, ScrollArea},
};
use oteryn_client_ui_bevy as source;

#[derive(Resource, Default)]
pub(super) struct View {
    pub(super) open: bool,
    tab: usize,
    frozen: Option<Vec<(String, String)>>,
    large: bool,
}

#[derive(Component, Clone, Copy)]
enum Action {
    Page(usize),
    Freeze,
    Size,
    Send(&'static str),
    Record,
    Close,
}
#[derive(Component)]
enum Label {
    Button(Action),
    Report,
    Status,
}
#[derive(Component)]
struct Sheet;
#[derive(Component)]
struct ReportScroll;
#[derive(Default)]
struct Mounted {
    root: Option<Entity>,
    badge: Option<Entity>,
    names: Vec<String>,
    tab: usize,
    large: bool,
}

pub fn install(app: &mut App) {
    app.init_resource::<View>()
        .add_systems(PreUpdate, shortcut.after(bevy::input::InputSystems))
        .add_systems(Update, (mount, refresh).chain());
}

type TakesKeys = Or<(With<CapturesKeys>, With<LocksInput>)>;

fn shortcut(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut view: ResMut<View>,
    waiting_for_key: Query<(), TakesKeys>,
    owner: Option<NonSend<HostOwner>>,
) {
    let Some(keys) = keys else { return };
    // The hotkey pages show this chord when it is pressed for an action.
    if waiting_for_key.is_empty()
        && keys.just_pressed(KeyCode::KeyD)
        && keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
        && keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
        && !keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
        && !owner.is_some_and(|owner| {
            let chat = owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.preference_chat_open());
            owner.settings.preferences.chosen_key("CTRL+ALT+D", chat)
        })
    {
        view.open = !view.open;
    }
}

fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut view: ResMut<View>,
    mut data: ResMut<Dashboard>,
    guard: ModalGuard,
) {
    let Ok(action) = actions.get(event.entity).copied() else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    match action {
        Action::Page(index) => view.tab = index,
        Action::Close => view.open = false,
        Action::Freeze => {
            view.frozen = if view.frozen.is_some() {
                None
            } else {
                Some(data.pages.clone())
            }
        }
        Action::Size => view.large = !view.large,
        Action::Record => {
            data.action = Some(if data.recording { "stop" } else { "record" }.to_owned())
        }
        Action::Send(command) => data.action = Some(command.to_owned()),
    }
}

fn button(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    action: Action,
    width: f32,
    caption: &str,
) -> Entity {
    let id = commands
        .spawn((action, source::button(skins.buttons.clone(), width)))
        .observe(activate)
        .id();
    let label = commands
        .spawn((
            Label::Button(action),
            source::text(caption, source::font(skins.font.clone(), false)),
        ))
        .id();
    commands.entity(id).add_child(label);
    commands.entity(parent).add_child(id);
    id
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let id = commands
        .spawn(sheet::styled(
            "diagnostics.row",
            Node {
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(id);
    id
}
fn build(commands: &mut Commands, skins: &Skins, names: &[String], large: bool) -> Entity {
    let root = commands
        .spawn((
            GameModal,
            TabGroup {
                order: 10,
                modal: true,
            },
            GlobalZIndex(910),
            sheet::styled(
                "diagnostics.console",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0.02, 0.02, 0.03, 0.32)),
        ))
        .id();
    let panel = commands
        .spawn((
            Sheet,
            DraggableDialog,
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            sheet::styled(
                "diagnostics.panel",
                Node {
                    width: if large { percent(96.) } else { px(720.) },
                    height: if large { percent(96.) } else { px(530.) },
                    max_width: percent(96.),
                    max_height: percent(96.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(panel);
    source::dialog_caption(
        commands,
        panel,
        "Oteryn   /   Diagnostyka     Ctrl+Alt+D",
        skins.font.clone(),
    );
    let tabs = row(commands, panel);
    for (i, name) in names.iter().enumerate() {
        button(
            commands,
            tabs,
            skins,
            Action::Page(i),
            (name.chars().count() as f32 * 8. + 14.).max(46.),
            name,
        );
    }
    let scroll = commands
        .spawn((
            ReportScroll,
            ScrollArea,
            BackgroundColor(Color::srgba(0.075, 0.08, 0.10, 0.93)),
            sheet::styled(
                "diagnostics.scroll",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    let body = commands
        .spawn((
            Label::Report,
            Text::new(""),
            TextFont {
                font: skins.font.clone().into(),
                ..TextFont::from_font_size(13.)
            },
            sheet::text_color("diagnostics.report"),
            sheet::styled(
                "diagnostics.report",
                Node {
                    flex_shrink: 0.,
                    width: percent(100.),
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(scroll).add_child(body);
    commands.entity(panel).add_child(scroll);
    let status = commands
        .spawn((
            Label::Status,
            source::text("", source::font(skins.font.clone(), false)),
            sheet::styled(
                "diagnostics.status",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .insert(TextLayout::default())
        .id();
    commands.entity(panel).add_child(status);
    let actions = row(commands, panel);
    for (action, w, label) in [
        (Action::Send("save"), 91., "Zapisz 60 s"),
        (Action::Record, 75., "Nagraj"),
        (Action::Send("mark"), 68., "Oznacz"),
        (Action::Send("auto"), 93., "Auto"),
        (Action::Send("profile"), 101., "Profiluj ECS"),
        (Action::Send("folder"), 74., "Raporty"),
        (Action::Freeze, 90., "Wstrzymaj"),
        (Action::Size, 34., "+"),
        (Action::Close, 34., "X"),
    ] {
        button(commands, actions, skins, action, w, label);
    }
    root
}

fn mount(
    mut commands: Commands,
    skins: Option<Res<Skins>>,
    mut view: ResMut<View>,
    data: Res<Dashboard>,
    mut mounted: Local<Mounted>,
    mut scroll: Query<&mut ScrollPosition, With<ReportScroll>>,
) {
    let Some(skins) = skins else { return };
    if data.recording && !view.open {
        if mounted.badge.is_none() {
            let id = commands
                .spawn((
                    GlobalZIndex(405),
                    sheet::styled(
                        "diagnostics.recording",
                        Node {
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                    ),
                ))
                .id();
            button(
                &mut commands,
                id,
                &skins,
                Action::Record,
                115.,
                "REC  /  Stop",
            );
            mounted.badge = Some(id);
        }
    } else if let Some(id) = mounted.badge.take() {
        commands.entity(id).try_despawn();
    }
    if !view.open {
        if let Some(id) = mounted.root.take() {
            commands.entity(id).try_despawn();
            view.frozen = None;
        }
        return;
    }
    let count = view.frozen.as_ref().unwrap_or(&data.pages).len();
    if view.tab >= count && view.tab != 0 {
        view.tab = 0;
    }
    let pages = view.frozen.as_ref().unwrap_or(&data.pages);
    if mounted.root.is_none()
        || view.large != mounted.large
        || !mounted.names.iter().eq(pages.iter().map(|(name, _)| name))
    {
        if let Some(id) = mounted.root.take() {
            commands.entity(id).try_despawn();
        }
        mounted.names = pages.iter().map(|(name, _)| name.clone()).collect();
        mounted.large = view.large;
        let id = build(&mut commands, &skins, &mounted.names, view.large);
        mounted.root = Some(id);
    }
    if mounted.tab != view.tab {
        for mut position in &mut scroll {
            position.0.y = 0.;
        }
        mounted.tab = view.tab;
    }
}

fn refresh(
    view: Res<View>,
    data: Res<Dashboard>,
    mut labels: Query<(&Label, &mut Text, &mut TextColor)>,
) {
    if !view.open && !data.recording {
        return;
    }
    let pages = view.frozen.as_ref().unwrap_or(&data.pages);
    for (label, mut text, mut color) in &mut labels {
        let gold = Color::srgb_u8(245, 207, 132);
        let red = Color::srgb_u8(255, 154, 131);
        let normal = Color::srgb_u8(219, 221, 226);
        let (next, tint) = match label {
            Label::Report => (
                pages
                    .get(view.tab)
                    .map_or("Oczekiwanie na dane...", |(_, body)| body.as_str()),
                normal,
            ),
            Label::Status => (
                data.status.as_str(),
                if data.recording { red } else { gold },
            ),
            Label::Button(Action::Page(i)) => (
                pages.get(*i).map_or("", |(name, _)| name.as_str()),
                if *i == view.tab { gold } else { normal },
            ),
            Label::Button(Action::Freeze) => {
                if view.frozen.is_some() {
                    ("Wznów", gold)
                } else {
                    ("Wstrzymaj", normal)
                }
            }
            Label::Button(Action::Record) => {
                if data.recording {
                    ("REC / Stop", red)
                } else {
                    ("Nagraj", gold)
                }
            }
            Label::Button(Action::Size) => (if view.large { "-" } else { "+" }, normal),
            Label::Button(Action::Send("auto")) => {
                if data.auto {
                    ("Auto: tak", gold)
                } else {
                    ("Auto: nie", normal)
                }
            }
            _ => continue,
        };
        if text.0 != next {
            text.0 = next.to_owned();
        }
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_d_does_not_open_the_console() {
        let mut app = App::new();
        app.init_resource::<View>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(Update, shortcut);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyD);
        app.update();
        assert!(!app.world().resource::<View>().open);
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        keys.release(KeyCode::KeyD);
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::AltLeft);
        keys.press(KeyCode::KeyD);
        keys.press(KeyCode::ShiftLeft);
        app.update();
        assert!(!app.world().resource::<View>().open, "Ctrl+Alt+Shift+D");
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        keys.release(KeyCode::KeyD);
        keys.release(KeyCode::ShiftLeft);
        keys.press(KeyCode::KeyD);
        app.update();
        assert!(app.world().resource::<View>().open);
    }

    #[test]
    fn a_key_pressed_for_an_action_leaves_the_console_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        owner.settings.preferences.assign_custom_hotkey(
            "CTRL+ALT+D",
            crate::play::CustomAction::Text {
                text: "hello".into(),
                send: true,
            },
        )?;
        let mut app = App::new();
        app.init_resource::<View>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_systems(Update, shortcut);
        let press = |app: &mut App| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            keys.press(KeyCode::ControlLeft);
            keys.press(KeyCode::AltLeft);
            keys.press(KeyCode::KeyD);
            app.update();
            app.world().resource::<View>().open
        };
        let waiting = app.world_mut().spawn(CapturesKeys).id();
        assert!(!press(&mut app), "the hotkey page waits for a key");
        app.world_mut().despawn(waiting);
        app.insert_non_send(owner);
        assert!(!press(&mut app), "the player gave this key to a text");
        app.insert_non_send(HostOwner::new(None)?);
        assert!(press(&mut app));
        Ok(())
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    fn click(app: &mut App, predicate: impl Fn(Action) -> bool) -> Result<(), &'static str> {
        let entity = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(id, action)| predicate(*action).then_some(id))
            .ok_or("missing action")?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        Ok(())
    }

    #[test]
    fn opening_pages_freezing_and_closing_a_recording() -> Result<(), &'static str> {
        let mut app = App::new();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        });
        app.insert_resource(Dashboard {
            pages: vec![("A".into(), "first".into()), ("B".into(), "second".into())],
            ..default()
        });
        install(&mut app);
        app.world_mut().resource_mut::<View>().open = true;
        app.update();
        click(&mut app, |a| matches!(a, Action::Page(1)))?;
        assert_eq!(app.world().resource::<View>().tab, 1);
        click(&mut app, |a| matches!(a, Action::Freeze))?;
        app.world_mut().resource_mut::<Dashboard>().pages[1].1 = "new".into();
        app.update();
        assert!(
            app.world_mut()
                .query::<(&Label, &Text)>()
                .iter(app.world())
                .any(|(label, text)| matches!(label, Label::Report) && text.0 == "second")
        );
        click(&mut app, |a| matches!(a, Action::Freeze))?;
        assert!(
            app.world_mut()
                .query::<(&Label, &Text)>()
                .iter(app.world())
                .any(|(label, text)| matches!(label, Label::Report) && text.0 == "new")
        );
        for code in ["mark", "save", "profile", "auto", "folder"] {
            click(&mut app, |a| matches!(a,Action::Send(x) if x==code))?;
            assert_eq!(
                app.world_mut()
                    .resource_mut::<Dashboard>()
                    .action
                    .take()
                    .as_deref(),
                Some(code)
            );
        }
        click(&mut app, |a| matches!(a, Action::Record))?;
        assert_eq!(
            app.world_mut()
                .resource_mut::<Dashboard>()
                .action
                .take()
                .as_deref(),
            Some("record")
        );
        app.world_mut().resource_mut::<Dashboard>().recording = true;
        click(&mut app, |a| matches!(a, Action::Close))?;
        assert!(!app.world().resource::<View>().open);
        assert!(app.world().resource::<Dashboard>().action.is_none());
        click(&mut app, |a| matches!(a, Action::Record))?;
        assert_eq!(
            app.world().resource::<Dashboard>().action.as_deref(),
            Some("stop")
        );
        Ok(())
    }
}
