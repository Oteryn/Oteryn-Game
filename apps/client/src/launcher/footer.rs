//! Launcher status bar with keyboard-accessible changelog and language selection.
use super::{
    language::{LanguageCaption, LanguageOption, LauncherLanguage},
    latency::LoginLatency,
    launcher_ui::choose,
    music::{MusicButton, MusicState},
};
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::{FontVariationTag, FontVariations, FontWeight},
    ui_widgets::{Activate, Button},
    window::PrimaryWindow,
};
use oteryn_client_ui::localization::Language;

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
            Node {
                min_height: px(29.),
                justify_content: JustifyContent::Center,
                ..row(5.)
            },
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
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                ..default()
            },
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
            Name::new("launcher.footer"),
            ZIndex(2),
            Node {
                position_type: PositionType::Absolute,
                bottom: px(0.),
                left: px(0.),
                width: percent(100.),
                height: px(if status.is_none() { 36. } else { HEIGHT }),
                flex_shrink: 0.,
                border: UiRect::top(px(1.)),
                padding: UiRect::horizontal(vw(3.8)),
                ..row(12.)
            },
            BorderColor::all(Color::srgba_u8(164, 141, 89, 62)),
        ),
    );
    if let Some(status) = status {
        let keys = child(commands, bar, (Part::Shortcuts, row(8.)));
        let cap = child(
            commands,
            keys,
            (
                Node {
                    border: px(1.).all(),
                    padding: UiRect::horizontal(px(4.)),
                    ..default()
                },
                BorderColor::all(EDGE),
            ),
        );
        text(commands, cap, sans, "Enter", 10.5, MUTED, 450);
        text(commands, keys, sans, "Uruchom grę", 12., MUTED, 450);
        let status_text = text(commands, bar, sans, &status.message, 11., MUTED, 500);
        commands.entity(status_text).insert((
            Part::Status,
            StatusText,
            Node {
                display: Display::None,
                ..default()
            },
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
            Node {
                margin: UiRect::left(Val::Auto),
                flex_grow: if status.is_none() { 1. } else { 0. },
                ..row(14.)
            },
        ),
    );
    let ping = child(
        commands,
        tools,
        (
            Name::new("launcher.login-latency"),
            Part::Reading,
            Node {
                margin: UiRect::right(Val::Auto),
                ..row(8.)
            },
        ),
    );
    let bars = child(
        commands,
        ping,
        Node {
            align_items: AlignItems::FlexEnd,
            height: px(12.),
            column_gap: px(2.),
            ..default()
        },
    );
    for height in [4., 7., 10.] {
        child(
            commands,
            bars,
            (
                Meter,
                Node {
                    width: px(3.),
                    height: px(height),
                    ..default()
                },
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
            Node {
                width: px(2.),
                height: px(19.),
                margin: UiRect::horizontal(px(6.)),
                border: UiRect::left(px(1.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(68, 69, 75)),
            BorderColor::all(Color::srgb_u8(11, 11, 14)),
            Pickable::IGNORE,
        ),
    );
    let language = button(commands, tools, "Język");
    commands
        .entity(language)
        .insert((
            Menu::Languages,
            Part::Language,
            Node {
                min_width: px(105.),
                padding: UiRect::axes(px(8.), px(0.)),
                border: UiRect::left(px(1.)),
                min_height: px(29.),
                ..row(7.)
            },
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
        Node {
            margin: UiRect::left(Val::Auto),
            ..row(0.)
        },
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
            Name::new("launcher.footer.dialog"),
            TabGroup::modal(),
            GlobalZIndex(205),
            Node {
                position_type: PositionType::Absolute,
                top: px(0.),
                left: px(0.),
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
            Node {
                width: px(if languages { 184. } else { 480. }),
                max_width: percent(100.),
                max_height: percent(95.),
                flex_direction: FlexDirection::Column,
                border: px(1.).all(),
                padding: px(if languages { 8. } else { 22. }).all(),
                row_gap: px(if languages { 1. } else { 10. }),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(54, 56, 63)),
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
            Node {
                width: percent(100.),
                justify_content: JustifyContent::SpaceBetween,
                ..row(8.)
            },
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
                Node {
                    border: UiRect::vertical(px(1.)),
                    width: percent(100.),
                    justify_content: JustifyContent::SpaceBetween,
                    padding: UiRect::vertical(px(6.)),
                    ..row(8.)
                },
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
                Node {
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    row_gap: px(9.),
                    ..default()
                },
            ),
        );
        for &(heading, description) in NOTES {
            let section = child(
                &mut commands,
                list,
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    row_gap: px(2.),
                    ..default()
                },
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

#[derive(Resource)]
struct Glyphs {
    playing: Handle<Image>,
    muted: Handle<Image>,
    history: Handle<Image>,
    globe: Handle<Image>,
    chevron: Handle<Image>,
}

// Sample the same 24-unit speaker outline and globe strokes as the launcher design.
fn stroke(p: Vec2, path: &[(f32, f32)]) -> f32 {
    path.windows(2)
        .map(|pair| {
            let start = Vec2::from(pair[0]);
            let span = Vec2::from(pair[1]) - start;
            let progress = ((p - start).dot(span) / span.length_squared()).clamp(0., 1.);
            p.distance(start + span * progress)
        })
        .fold(f32::INFINITY, f32::min)
}
fn icon_image(kind: Glyph, muted: bool) -> Image {
    const SIZE: u32 = 72;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = (Vec2::new(x as f32, y as f32) + Vec2::splat(0.5)) * 24. / SIZE as f32;
            let distance = match kind {
                Glyph::Speaker => {
                    let outline = stroke(
                        p,
                        &[
                            (3., 9.),
                            (7., 9.),
                            (12., 5.),
                            (12., 19.),
                            (7., 15.),
                            (3., 15.),
                            (3., 9.),
                        ],
                    );
                    let sound = if muted {
                        stroke(p, &[(16., 9.), (21., 15.)]).min(stroke(p, &[(21., 9.), (16., 15.)]))
                    } else {
                        let inner = stroke(
                            p,
                            &[
                                (15.5, 8.),
                                (16.55, 9.8),
                                (17., 12.),
                                (16.55, 14.2),
                                (15.5, 16.),
                            ],
                        );
                        inner.min(stroke(
                            p,
                            &[
                                (18., 5.),
                                (19.6, 7.2),
                                (20.55, 9.6),
                                (20.85, 12.),
                                (20.55, 14.4),
                                (19.6, 16.8),
                                (18., 19.),
                            ],
                        ))
                    };
                    outline.min(sound)
                }
                Glyph::Chevron => stroke(p, &[(4., 8.), (12., 16.), (20., 8.)]) / 1.65,
                Glyph::History => {
                    let v = p - Vec2::splat(12.);
                    let rim = if v.x < 0. && v.y > 0. && v.y < 5. {
                        20.
                    } else {
                        (v.length() - 9.).abs()
                    };
                    rim.min(stroke(p, &[(12., 6.), (12., 12.), (16., 15.)]))
                        .min(stroke(p, &[(2., 5.), (2., 11.), (7., 11.)]))
                }
                Glyph::Globe => {
                    let center = p - Vec2::splat(12.);
                    let circle = (center.length() - 10.).abs();
                    let oval = (Vec2::new(center.x * 2.15, center.y).length() - 10.).abs() / 1.75;
                    circle.min(oval).min(stroke(p, &[(2., 12.), (22., 12.)]))
                }
            };
            let coverage = ((1. - distance) * 3. + 0.3).clamp(0., 1.);
            rgba.extend_from_slice(&[192, 194, 202, (coverage * 255.) as u8]);
        }
    }
    let mut im = Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        default(),
    );
    im.sampler = bevy::image::ImageSampler::linear();
    im
}
fn load_icons(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(Glyphs {
        playing: images.add(icon_image(Glyph::Speaker, false)),
        muted: images.add(icon_image(Glyph::Speaker, true)),
        history: images.add(icon_image(Glyph::History, false)),
        globe: images.add(icon_image(Glyph::Globe, false)),
        chevron: images.add(icon_image(Glyph::Chevron, false)),
    });
}
fn paint_icons(
    icons: Res<Glyphs>,
    music: Res<MusicState>,
    mut targets: Query<(&Glyph, &mut ImageNode)>,
) {
    for (glyph, mut node) in &mut targets {
        let current = match glyph {
            Glyph::History => &icons.history,
            Glyph::Globe => &icons.globe,
            Glyph::Chevron => &icons.chevron,
            Glyph::Speaker if music.is_muted() => &icons.muted,
            Glyph::Speaker => &icons.playing,
        };
        if node.image != *current {
            node.image = current.clone();
        }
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
