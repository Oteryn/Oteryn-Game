//! Launcher status bar with keyboard-accessible changelog and language selection.
use super::{
    language::{LanguageCaption, LanguageOption, LauncherLanguage},
    latency::LoginLatency,
    launcher_ui::choose,
    music::MusicButton,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    prelude::*,
    text::{FontVariationTag, FontVariations, FontWeight},
    ui_widgets::{Activate, Button},
    window::PrimaryWindow,
};
use oteryn_client_ui::localization::Language;

#[path = "footer/icons.rs"]
mod icons;
use icons::{load_icons, paint_icons};

#[derive(Resource)]
pub(super) struct LauncherStatus {
    pub(super) message: String,
    pub(super) error: bool,
}

#[derive(Component)]
pub(super) struct StatusText;
pub(super) struct LauncherFooter;
impl Plugin for LauncherFooter {
    fn build(&self, app: &mut App) {
        app.init_resource::<FooterDialog>()
            .add_systems(Startup, load_icons)
            .add_observer(choose)
            .add_systems(Update, (fit, paint_icons, show_latency, hover_tint))
            // Let the client keyboard handlers see the modal fence before it closes.
            .add_systems(PostUpdate, escape.before(bevy::ui::UiSystems::Prepare));
    }
}

#[derive(Component)]
pub(super) struct FooterOverlay;

#[derive(Resource, Default)]
pub(super) struct FooterDialog {
    open: Option<(Entity, Entity)>,
    items: Vec<Entity>,
}
impl FooterDialog {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
    fn close(&mut self, commands: &mut Commands, focus: &mut InputFocus) {
        if let Some((overlay, button)) = self.open.take() {
            commands.entity(overlay).despawn();
            self.items.clear();
            focus.set(button, FocusCause::Navigated);
        }
    }
    /// A page transition cannot restore focus to the previous (now hidden) footer.
    pub(super) fn hide(&mut self, commands: &mut Commands, focus: &mut InputFocus) {
        if let Some((overlay, _)) = self.open.take() {
            commands.entity(overlay).despawn();
            if focus
                .get()
                .is_some_and(|entity| self.items.contains(&entity))
            {
                focus.clear();
            }
            self.items.clear();
        }
    }
}

#[derive(Component, Clone, Copy)]
enum Menu {
    History,
    Languages,
}
#[derive(Resource)]
struct Style {
    root: Entity,
    sans: Handle<Font>,
}
#[derive(Component)]
pub(super) enum Part {
    Bar,
    Shortcuts,
    Server,
    Reading,
    Language,
    History,
    Tools,
    Status,
    Speaker,
}
#[derive(Component)]
struct LatencyText;
#[derive(Component)]
struct Meter;
#[derive(Component, Clone, Copy)]
enum Glyph {
    Speaker,
    History,
    Globe,
    Chevron,
}

const MUTED: Color = Color::srgb_u8(192, 194, 202);
const GOLD: Color = Color::srgb_u8(227, 200, 141);
const IVORY: Color = Color::srgb_u8(228, 229, 234);
pub(crate) const HEIGHT: f32 = 41.;
const EDGE: Color = Color::srgba_u8(182, 152, 100, 92);
const NOTES: &[(&str, &str)] = &[
    (
        "Kompaktowe okno",
        "Przeciągnij górny pasek, aby przesunąć okno. Przeciągnij prawy dolny róg, aby zmienić rozmiar.",
    ),
    (
        "Wybór świata i postaci",
        "Po zalogowaniu wybierz świat, kanał i postać.",
    ),
    (
        "Muzyka na ekranie startowym",
        "Muzykę można wyciszyć przyciskiem na dolnym pasku.",
    ),
    (
        "Pomiar opóźnienia",
        "Pasek pokazuje czas połączenia TCP z serwerem logowania.",
    ),
];

fn child(commands: &mut Commands, parent: Entity, bundle: impl Bundle) -> Entity {
    commands.spawn((bundle, ChildOf(parent))).id()
}
fn text(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    value: &str,
    size: f32,
    color: Color,
    weight: u16,
) -> Entity {
    child(
        commands,
        parent,
        (
            Text::new(value),
            TextFont {
                font: face.clone().into(),
                font_size: FontSize::Px(size),
                weight: FontWeight(weight),
                font_variations: FontVariations::builder()
                    .set(FontVariationTag::WEIGHT, f32::from(weight))
                    .build(),
                ..default()
            },
            TextColor(color),
            Pickable::IGNORE,
        ),
    )
}
fn row(gap: f32) -> Node {
    Node {
        align_items: AlignItems::Center,
        column_gap: px(gap),
        ..default()
    }
}
fn button(commands: &mut Commands, parent: Entity, title: &'static str) -> Entity {
    child(
        commands,
        parent,
        (
            Button,
            TabIndex(0),
            Name::new(title),
            sheet::styled_as(
                "launcher.footer.button",
                Node {
                    justify_content: JustifyContent::Center,
                    ..row(5.)
                },
            ),
        ),
    )
}
fn glyph(commands: &mut Commands, parent: Entity, kind: Glyph, size: f32) {
    child(
        commands,
        parent,
        (
            kind,
            ImageNode::default(),
            sheet::styled(
                "launcher.footer.glyph",
                Node {
                    width: px(size),
                    height: px(size),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ),
    );
}

pub(super) fn spawn(
    commands: &mut Commands,
    root: Entity,
    sans: &Handle<Font>,
    status: Option<&LauncherStatus>,
) {
    commands.insert_resource(Style {
        root,
        sans: sans.clone(),
    });
    let bar = child(
        commands,
        root,
        (
            Part::Bar,
            ZIndex(2),
            sheet::styled(
                "launcher.footer",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: px(if status.is_none() { 36. } else { HEIGHT }),
                    flex_shrink: 0.,
                    padding: UiRect::horizontal(vw(3.8)),
                    ..row(12.)
                },
            ),
            sheet::border_color("launcher.footer"),
        ),
    );
    if let Some(status) = status {
        let keys = child(
            commands,
            bar,
            (
                Part::Shortcuts,
                sheet::styled("launcher.footer.shortcuts", row(8.)),
            ),
        );
        let cap = child(
            commands,
            keys,
            (
                sheet::styled("launcher.footer.key", Node::default()),
                BorderColor::all(EDGE),
            ),
        );
        text(commands, cap, sans, "Enter", 10.5, MUTED, 450);
        text(commands, keys, sans, "Uruchom grę", 12., MUTED, 450);
        let status_text = text(commands, bar, sans, &status.message, 11., MUTED, 500);
        commands.entity(status_text).insert((
            Part::Status,
            StatusText,
            sheet::styled(
                "launcher.footer.status",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
        ));
    } else {
        commands
            .entity(bar)
            .insert(BackgroundColor(Color::srgba_u8(6, 21, 16, 222)));
    }
    let tools = child(
        commands,
        bar,
        (
            Part::Tools,
            sheet::styled(
                "launcher.footer.tools",
                Node {
                    margin: UiRect::left(Val::Auto),
                    flex_grow: if status.is_none() { 1. } else { 0. },
                    ..row(14.)
                },
            ),
        ),
    );
    let ping = child(
        commands,
        tools,
        (
            Part::Reading,
            sheet::styled(
                "launcher.login-latency",
                Node {
                    margin: UiRect::right(Val::Auto),
                    ..row(8.)
                },
            ),
        ),
    );
    let bars = child(
        commands,
        ping,
        sheet::styled(
            "launcher.footer.bars",
            Node {
                align_items: AlignItems::FlexEnd,
                ..default()
            },
        ),
    );
    for height in [4., 7., 10.] {
        child(
            commands,
            bars,
            (
                Meter,
                sheet::styled(
                    "launcher.footer.meter",
                    Node {
                        height: px(height),
                        ..default()
                    },
                ),
                BackgroundColor(MUTED),
            ),
        );
    }
    let server = text(commands, ping, sans, "Serwer logowania", 12.5, MUTED, 450);
    commands.entity(server).insert(Part::Server);
    let time = text(commands, ping, sans, "…", 12.5, MUTED, 450);
    commands.entity(time).insert(LatencyText);

    let changes = button(commands, tools, "Historia zmian");
    commands
        .entity(changes)
        .insert((Menu::History, Part::History))
        .observe(open);
    glyph(commands, changes, Glyph::History, 16.);
    text(commands, changes, sans, "Historia zmian", 12., IVORY, 650);
    let speaker = button(commands, tools, "Muzyka");
    commands
        .entity(speaker)
        .insert((MusicButton, Part::Speaker));
    glyph(commands, speaker, Glyph::Speaker, 17.);
    child(
        commands,
        tools,
        (
            sheet::styled("launcher.footer.divider", Node::default()),
            sheet::background("launcher.footer.divider"),
            sheet::border_color("launcher.footer.divider"),
            Pickable::IGNORE,
        ),
    );
    let language = button(commands, tools, "Język");
    commands
        .entity(language)
        .insert((
            Menu::Languages,
            Part::Language,
            sheet::styled_as(
                "launcher.footer.language",
                Node {
                    min_width: px(105.),
                    min_height: px(29.),
                    padding: UiRect::axes(px(8.), px(0.)),
                    border: UiRect::left(px(1.)),
                    ..row(7.)
                },
            ),
            BorderColor::all(Color::srgba_u8(135, 147, 126, 115)),
        ))
        .observe(open);
    glyph(commands, language, Glyph::Globe, 15.);
    let lang = text(commands, language, sans, "Polski", 12., IVORY, 650);
    commands.entity(lang).insert(LanguageCaption);
    for id in [changes, speaker, language] {
        commands
            .entity(id)
            .insert((
                bevy::picking::hover::Hovered::default(),
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
                HoverPhase::default(),
            ))
            .entry::<Node>()
            .and_modify(|mut n| {
                n.height = px(30.);
                n.border = UiRect::all(px(1.));
                n.column_gap = px(7.);
                n.padding = UiRect::horizontal(px(9.));
            });
    }
    let arrow = child(
        commands,
        language,
        sheet::styled(
            "launcher.footer.arrow",
            Node {
                margin: UiRect::left(Val::Auto),
                ..row(0.)
            },
        ),
    );
    glyph(commands, arrow, Glyph::Chevron, 12.);
}

fn open(
    event: On<Activate>,
    menus: Query<&Menu>,
    style: Res<Style>,
    selected: Res<LauncherLanguage>,
    mut state: ResMut<FooterDialog>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    if state.is_open() {
        return;
    }
    let Ok(menu) = menus.get(event.entity) else {
        return;
    };
    let languages = matches!(menu, Menu::Languages);
    let overlay = child(
        &mut commands,
        style.root,
        (
            FooterOverlay,
            TabGroup::modal(),
            GlobalZIndex(205),
            sheet::styled(
                "launcher.footer.dialog",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: if languages {
                        AlignItems::FlexEnd
                    } else {
                        AlignItems::Center
                    },
                    justify_content: if languages {
                        JustifyContent::FlexEnd
                    } else {
                        JustifyContent::Center
                    },
                    padding: if languages {
                        UiRect {
                            right: vw(3.8),
                            bottom: px(42.),
                            ..default()
                        }
                    } else {
                        px(10.).all()
                    },
                    ..default()
                },
            ),
            BackgroundColor(if languages {
                Color::NONE
            } else {
                Color::srgba_u8(5, 11, 8, 186)
            }),
        ),
    );
    state.open = Some((overlay, event.entity));
    let panel = child(
        &mut commands,
        overlay,
        (
            sheet::styled(
                "launcher.footer.dialog.panel",
                Node {
                    width: px(if languages { 184. } else { 480. }),
                    max_width: percent(100.),
                    max_height: percent(95.),
                    flex_direction: FlexDirection::Column,
                    padding: px(if languages { 8. } else { 22. }).all(),
                    row_gap: px(if languages { 1. } else { 10. }),
                    ..default()
                },
            ),
            sheet::background("launcher.footer.dialog.panel"),
            BorderColor::all(EDGE),
        ),
    );
    commands.entity(overlay).observe(
        move |event: On<PointerClick>,
              mut state: ResMut<FooterDialog>,
              mut commands: Commands,
              mut focus: ResMut<InputFocus>| {
            if event.entity == overlay && event.button == PointerButton::Primary {
                state.close(&mut commands, &mut focus);
            }
        },
    );
    let target = if languages {
        let mut active = None;
        for lang in [
            Language::Pl,
            Language::En,
            Language::De,
            Language::Es,
            Language::Pt,
            Language::Sv,
        ] {
            let item = button(&mut commands, panel, lang.name());
            state.items.push(item);
            if lang == selected.0 {
                active = Some(item);
                commands
                    .entity(item)
                    .insert(BackgroundColor(Color::srgb_u8(80, 71, 55)));
            }
            text(
                &mut commands,
                item,
                &style.sans,
                lang.name(),
                13.,
                if lang == selected.0 { GOLD } else { MUTED },
                600,
            );
            commands
                .entity(item)
                .insert(LanguageOption(lang))
                .observe(dismiss);
        }
        active
    } else {
        let header = child(
            &mut commands,
            panel,
            sheet::styled(
                "launcher.footer.dialog.header",
                Node {
                    width: percent(100.),
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(8.)
                },
            ),
        );
        text(
            &mut commands,
            header,
            &style.sans,
            "Historia zmian",
            16.,
            IVORY,
            550,
        );
        let close = button(&mut commands, header, "Zamknij");
        state.items.push(close);
        text(&mut commands, close, &style.sans, "×", 23., MUTED, 600);
        commands.entity(close).observe(dismiss);
        let edition = child(
            &mut commands,
            panel,
            (
                sheet::styled(
                    "launcher.footer.dialog.edition",
                    Node {
                        width: percent(100.),
                        justify_content: JustifyContent::SpaceBetween,
                        ..row(8.)
                    },
                ),
                BorderColor::all(EDGE),
            ),
        );
        text(
            &mut commands,
            edition,
            &style.sans,
            "Oteryn",
            12.,
            GOLD,
            600,
        );
        text(
            &mut commands,
            edition,
            &style.sans,
            concat!("v", env!("CARGO_PKG_VERSION")),
            12.,
            GOLD,
            600,
        );
        let list = child(
            &mut commands,
            panel,
            (
                bevy::ui_widgets::ScrollArea,
                bevy::ui::ScrollPosition::default(),
                sheet::styled(
                    "launcher.footer.dialog.list",
                    Node {
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                ),
            ),
        );
        for &(heading, description) in NOTES {
            let section = child(
                &mut commands,
                list,
                sheet::styled(
                    "launcher.footer.dialog.section",
                    Node {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            );
            text(
                &mut commands,
                section,
                &style.sans,
                heading,
                15.,
                IVORY,
                650,
            );
            text(
                &mut commands,
                section,
                &style.sans,
                description,
                13.,
                MUTED,
                500,
            );
        }
        Some(close)
    };
    if let Some(button) = target {
        focus.set(button, FocusCause::Navigated);
    }
}
fn dismiss(
    _: On<Activate>,
    mut state: ResMut<FooterDialog>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    state.close(&mut commands, &mut focus);
}
fn escape(
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<FooterDialog>,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        state.close(&mut commands, &mut focus);
    }
}
fn fit(
    windows: Query<&Window, With<PrimaryWindow>>,
    status: Option<Res<LauncherStatus>>,
    mut parts: Query<(&Part, &mut Node)>,
) {
    let Ok(window) = windows.single() else { return };
    let width = window.width();
    let integrated = status.is_none();
    let notify = status.is_some_and(|s| s.error || s.message == "Uruchamianie klienta…");
    for (part, mut node) in &mut parts {
        let mut next = node.clone();
        match part {
            Part::Bar => {
                next.padding = UiRect::horizontal(px(if width <= 720. {
                    10.
                } else {
                    if integrated {
                        14.
                    } else {
                        (width * 0.038).clamp(16., 60.)
                    }
                }));
            }
            Part::Shortcuts => {
                next.display = if width <= 720. || notify {
                    Display::None
                } else {
                    Display::Flex
                }
            }
            Part::Server => {
                next.display = if width <= 550. {
                    Display::None
                } else {
                    Display::Flex
                }
            }
            Part::Tools => {
                next.column_gap = px(if width <= 400. {
                    5.
                } else if width <= 720. {
                    8.
                } else {
                    if integrated { 3. } else { 14. }
                })
            }
            Part::Speaker => next.width = px(if width <= 400. { 24. } else { 37. }),
            Part::Reading => next.min_width = px(if width <= 720. { 0. } else { 197.5 }),
            Part::History => next.min_width = px(if width <= 720. { 0. } else { 126. }),
            Part::Language => next.min_width = px(if width <= 720. { 76. } else { 105. }),
            Part::Status => {
                next.display = if notify { Display::Flex } else { Display::None };
                if width <= 720. {
                    next.position_type = PositionType::Absolute;
                    next.left = px(10.);
                    next.right = px(10.);
                    next.bottom = px(43.);
                } else {
                    next.position_type = PositionType::Relative;
                    next.left = Val::Auto;
                    next.right = Val::Auto;
                    next.bottom = Val::Auto;
                }
            }
        }
        if *node != next {
            *node = next;
        }
    }
}

fn latency_label(latency: LoginLatency) -> String {
    match latency {
        LoginLatency::Checking => "…".into(),
        LoginLatency::Unconfigured | LoginLatency::Unavailable => "Brak pomiaru".into(),
        LoginLatency::Measured(time) if time.as_millis() == 0 => "<1 ms".into(),
        LoginLatency::Measured(time) => format!("{} ms", time.as_millis()),
    }
}
fn show_latency(
    latency: Res<LoginLatency>,
    mut labels: Query<&mut Text, With<LatencyText>>,
    mut bars: Query<&mut BackgroundColor, With<Meter>>,
) {
    if !latency.is_changed() {
        return;
    }
    for mut text in &mut labels {
        text.0 = latency_label(*latency);
    }
    let color = if matches!(*latency, LoginLatency::Measured(_)) {
        Color::srgb_u8(155, 197, 145)
    } else {
        Color::srgb_u8(147, 158, 143)
    };
    for mut bar in &mut bars {
        bar.0 = color;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn latency_only_displays_a_number_for_a_measurement() {
        assert_eq!(latency_label(LoginLatency::Checking), "…");
        for state in [LoginLatency::Unconfigured, LoginLatency::Unavailable] {
            assert_eq!(latency_label(state), "Brak pomiaru");
        }
        assert_eq!(
            latency_label(LoginLatency::Measured(Duration::from_micros(450))),
            "<1 ms"
        );
        assert_eq!(
            latency_label(LoginLatency::Measured(Duration::from_millis(32))),
            "32 ms"
        );
    }
    #[test]
    fn opening_and_dismissing_each_dialog_restores_the_opening_button()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.init_resource::<InputFocus>()
            .init_resource::<FooterDialog>()
            .insert_resource(LauncherLanguage(Language::En));
        let root = app.world_mut().spawn_empty().id();
        app.insert_resource(Style {
            root,
            sans: Handle::default(),
        });
        let named = |app: &mut App, name: &str| {
            app.world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(e, n)| (n.as_str() == name).then_some(e))
        };
        for (menu, focus_name) in [(Menu::History, "Zamknij"), (Menu::Languages, "English")] {
            let origin = app
                .world_mut()
                .spawn((menu, ChildOf(root)))
                .observe(open)
                .id();
            app.world_mut().trigger(Activate { entity: origin });
            app.world_mut().flush();
            let overlay = named(&mut app, "launcher.footer.dialog").ok_or("missing dialog")?;
            let active = named(&mut app, focus_name).ok_or("missing focus target")?;
            assert!(app.world().resource::<FooterDialog>().is_open());
            assert!(
                app.world()
                    .get::<TabGroup>(overlay)
                    .is_some_and(|group| group.modal)
            );
            assert_eq!(app.world().resource::<InputFocus>().get(), Some(active));
            app.world_mut().trigger(Activate { entity: active });
            app.world_mut().flush();
            assert!(!app.world().resource::<FooterDialog>().is_open());
            assert_eq!(app.world().resource::<InputFocus>().get(), Some(origin));
            assert!(app.world().get_entity(overlay).is_err());
        }
        Ok(())
    }
}

#[derive(Component, Default)]
struct HoverPhase(f32);
/// Footer buttons with their hover state and tinted parts.
type HoverButtons<'w, 's> = Query<
    'w,
    's,
    (
        &'static bevy::picking::hover::Hovered,
        Has<bevy::ui::Pressed>,
        &'static mut HoverPhase,
        &'static mut BackgroundColor,
        &'static mut BorderColor,
        &'static mut UiTransform,
        &'static Children,
    ),
>;

fn hover_tint(
    time: Res<Time<Real>>,
    mut buttons: HoverButtons,
    mut texts: Query<&mut TextColor>,
    mut icons: Query<&mut ImageNode>,
) {
    for (hover, down, mut blend, mut bg, mut edge, mut transform, children) in &mut buttons {
        let target = if hover.0 { 1. } else { 0. };
        let step = time.delta_secs() / 0.12;
        blend.0 += (target - blend.0).clamp(-step, step);
        let t = blend.0;
        bg.set_if_neq(BackgroundColor(if down {
            Color::srgba(0., 0., 0., 0.2)
        } else {
            Color::srgba(1., 1., 1., t * 0.078)
        }));
        edge.set_if_neq(BorderColor::all(Color::srgba(1., 1., 1., t * 0.13)));
        let translation = Val2::px(0., if down { 1. } else { 0. });
        if transform.translation != translation {
            transform.translation = translation;
        }
        let tint = Color::srgb(
            (225. + 30. * t) / 255.,
            (226. + 17. * t) / 255.,
            (230. - 19. * t) / 255.,
        );
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child) {
                text.set_if_neq(TextColor(tint));
            }
            if let Ok(mut icon) = icons.get_mut(child) {
                let color = if hover.0 {
                    Color::srgb(1., 0.95, 0.82)
                } else {
                    Color::WHITE
                };
                if icon.color != color {
                    icon.color = color;
                }
            }
        }
    }
}
