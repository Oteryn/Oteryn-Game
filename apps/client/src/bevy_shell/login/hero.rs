//! Native geometry for the Oteryn login illustration, introduction and identity actions.
use super::{front_page::*, *};
use bevy::text::LineHeight;

#[derive(Resource, Clone)]
pub(in crate::bevy_shell) struct EntryArt {
    pub(in crate::bevy_shell) extras: bool,
    pub(in crate::bevy_shell) portraits: bool,
    pub(in crate::bevy_shell) gate: Handle<Image>,
    pub(in crate::bevy_shell) sans: Handle<Font>,
    pub(in crate::bevy_shell) serif: Handle<Font>,
    pub(in crate::bevy_shell) brook: Handle<Image>,
}

#[derive(Component)]
pub(super) struct Scene(usize);
#[derive(Resource)]
struct Gallery([Handle<Image>; 4]);
#[derive(Component)]
struct SceneTitle;
#[derive(Component)]
enum Part {
    Panel,
    Bottom,
    Nav,
    Primary,
    Word,
}
pub(super) fn install(app: &mut App) {
    quick::install(app);
    app.add_systems(Update, (fit, animate_actions));
}
fn fit(
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut nodes: Query<(&Part, &mut Node)>,
    mut scene: Query<(&Scene, &mut ImageNode)>,
    images: Res<Assets<Image>>,
    entry: Res<EntryArt>,
) {
    let Ok(w) = window.single() else { return };
    let size = Vec2::new(w.width().max(1.), (w.height() - 80.).max(1.));
    let Ok((index, mut im)) = scene.single_mut() else {
        return;
    };
    if let Some(pic) = images.get(&im.image) {
        let orig = pic.size_f32();
        let crop = size / (size / orig).max_element();
        let start = (orig - crop) * 0.5;
        let rect = Some(Rect::from_corners(start, start + crop));
        if im.rect != rect {
            im.rect = rect;
        }
    }
    for (part, mut n) in &mut nodes {
        let mut v = n.clone();
        match part {
            Part::Panel => {
                v.row_gap = px(if w.height() <= 660. {
                    4.
                } else if w.height() <= 750. {
                    6.
                } else {
                    12.
                });
                v.top = px(if index.0 == 0 {
                    (w.height() * 0.20 - 131.).clamp(6., w.height().max(60.) * 0.1)
                } else {
                    ((size.y - 280.) * 0.5 - 48.).max(6.)
                })
            }

            Part::Word => {
                let width = if w.height() <= 660. {
                    132.
                } else if w.height() <= 750. {
                    160.
                } else {
                    202.
                };
                v.width = px(width);
                v.height = px(width * 0.307);
                v.min_height = v.height;
            }
            Part::Bottom => {
                v.display = if entry.extras && size.y > 490. && size.x > 690. {
                    Display::Flex
                } else {
                    Display::None
                }
            }
            Part::Nav => {
                v.bottom = px(
                    if entry.extras && size.x < 1110. && size.y > 490. && size.x > 690. {
                        111.
                    } else {
                        15.
                    },
                )
            }
            _ => continue,
        }
        if *n != v {
            *n = v
        }
    }
}
fn row(w: Val, h: f32) -> Node {
    Node {
        width: w,
        height: px(h),
        min_height: px(h),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    }
}
fn surface() -> impl Bundle {
    (
        BackgroundColor(Color::srgb_u8(54, 56, 63)),
        BorderColor::all(Color::srgb_u8(20, 21, 23)),
        BoxShadow::new(
            Color::srgba_u8(0, 0, 0, 165),
            px(0.),
            px(3.),
            px(0.),
            px(13.),
        ),
    )
}
fn title(c: &mut Commands, parent: Entity, name: &str, font: &Handle<Font>) {
    let bar = c
        .spawn((
            row(percent(100.), 24.),
            BackgroundColor(Color::srgb_u8(34, 36, 43)),
            ChildOf(parent),
        ))
        .id();
    c.spawn((
        weighted(
            name,
            font,
            if name == "Logowanie" { 13. } else { 12. },
            Color::srgb_u8(235, 233, 226),
            650,
        ),
        ChildOf(bar),
    ));
}
fn control(c: &mut Commands, parent: Entity, width: Val, h: f32, tab: i32) -> Entity {
    c.spawn((
        bevy::ui_widgets::Button,
        TabIndex(tab),
        Hovered::default(),
        Motion::default(),
        Node {
            border: UiRect::all(px(1.)),
            column_gap: px(8.),
            ..row(width, h)
        },
        BackgroundColor(Color::srgb_u8(54, 56, 63)),
        BackgroundGradient::from(LinearGradient::to_top(vec![
            ColorStop::new(Color::srgba_u8(0, 0, 0, 60), percent(0.)),
            ColorStop::new(Color::NONE, percent(55.)),
            ColorStop::new(Color::srgba_u8(255, 255, 255, 9), percent(100.)),
        ])),
        BoxShadow::new(
            Color::srgba_u8(0, 0, 0, 150),
            px(0.),
            px(1.),
            px(0.),
            px(1.),
        ),
        BorderColor::all(Color::srgb_u8(19, 21, 24)),
        ChildOf(parent),
    ))
    .id()
}
const TITLES: [&str; 4] = [
    "Smocza przeprawa",
    "Jaskinia",
    "Most na szlaku",
    "Brama miasta",
];
pub(super) fn spawn(
    commands: &mut Commands,
    modal: Entity,
    images: &mut Assets<Image>,
    sans: &Handle<Font>,
    serif: &Handle<Font>,
    _caps: &Handle<Font>,
) -> Result<Entity> {
    let scene = png(images, include_bytes!("art/ferry.png"))?;
    let brook = png(images, include_bytes!("art/atlas.png"))?.image;
    let gate = png(images, include_bytes!("art/brama.png"))?.image;
    commands.insert_resource(Gallery([
        scene.image.clone(),
        png(images, include_bytes!("art/grotto.png"))?.image,
        brook.clone(),
        gate.clone(),
    ]));
    commands.insert_resource(EntryArt {
        extras: true,
        portraits: true,
        brook: scene.image.clone(),
        gate,
        sans: sans.clone(),
        serif: serif.clone(),
    });
    let board = commands
        .spawn((
            Name::new("login.frame"),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                right: px(0.),
                top: px(40.),
                bottom: px(40.),
                justify_content: JustifyContent::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(modal),
        ))
        .id();
    commands.spawn((Scene(0), scene, full(), Pickable::IGNORE, ChildOf(board)));
    commands.spawn((
        full(),
        BackgroundGradient::from(LinearGradient::to_top(vec![
            ColorStop::new(Color::srgba_u8(5, 4, 17, 66), percent(0.)),
            ColorStop::new(Color::NONE, percent(45.)),
            ColorStop::new(Color::srgba_u8(18, 19, 31, 21), percent(100.)),
        ])),
        Pickable::IGNORE,
        ChildOf(board),
    ));
    let stack = commands
        .spawn((
            Part::Panel,
            Node {
                position_type: PositionType::Absolute,
                width: px(294.),
                align_items: AlignItems::Center,
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
            ChildOf(board),
        ))
        .id();
    let word = commands
        .spawn((
            Part::Word,
            row(px(202.), 62.),
            Pickable::IGNORE,
            ChildOf(stack),
        ))
        .id();
    let logo = png(images, include_bytes!("art/word.png"))?;
    for (x, y, alpha) in [
        (0., 2., 235),
        (-1., 1., 135),
        (1., 1., 135),
        (0., -1., 100),
        (-2., 3., 60),
        (2., 3., 60),
        (0., 4., 70),
        (0., 0., 0),
    ] {
        let mut layer = logo.clone();
        if alpha > 0 {
            layer.color = Color::srgba_u8(12, 9, 18, alpha);
        }
        commands.spawn((
            layer,
            Node {
                left: px(x),
                top: px(y),
                ..full()
            },
            Pickable::IGNORE,
            ChildOf(word),
        ));
    }
    let panel = commands
        .spawn((
            Name::new("login.window"),
            Node {
                width: percent(100.),
                min_height: px(201.),
                padding: UiRect::all(px(4.)),
                border: UiRect::all(px(1.)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..default()
            },
            surface(),
            ChildOf(stack),
        ))
        .id();
    title(commands, panel, "Logowanie", sans);
    commands.spawn((
        label(
            "Potwierdź logowanie w przeglądarce, a następnie wybierz świat i postać.",
            sans,
            13.,
            Color::srgb_u8(233, 233, 230),
        ),
        TextLayout::justify(Justify::Center),
        LineHeight::Px(20.),
        Node {
            width: px(258.),
            margin: UiRect {
                top: px(20.),
                bottom: px(8.),
                ..default()
            },
            ..default()
        },
        ChildOf(panel),
    ));
    let nav = control(commands, board, px(175.), 30., 3);
    commands
        .entity(nav)
        .insert((
            Part::Nav,
            Name::new("login.next_scene"),
            Node {
                position_type: PositionType::Absolute,
                right: px(18.),
                bottom: px(15.),
                column_gap: px(8.),
                border: UiRect::all(px(1.)),
                ..row(px(175.), 30.)
            },
            BackgroundColor(Color::srgba_u8(17, 23, 32, 185)),
        ))
        .observe(next_scene);
    commands.spawn((
        png(images, include_bytes!("art/map.png"))?,
        row(px(13.), 13.),
        Pickable::IGNORE,
        ChildOf(nav),
    ));
    commands.spawn((
        SceneTitle,
        weighted(TITLES[0], sans, 12., Color::WHITE, 650),
        ChildOf(nav),
    ));
    commands.spawn((
        png(images, include_bytes!("art/chev.png"))?,
        row(px(12.), 12.),
        Pickable::IGNORE,
        ChildOf(nav),
    ));
    let bottom = commands
        .spawn((
            Part::Bottom,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(15.),
                column_gap: px(4.),
                ..row(px(660.), 90.)
            },
            ChildOf(board),
        ))
        .id();
    for (i, name) in ["Wskazówka", "Światy w podglądzie"].iter().enumerate() {
        let section = commands
            .spawn((
                Node {
                    width: px(if i == 0 { 408. } else { 248. }),
                    height: px(90.),
                    padding: UiRect::all(px(4.)),
                    border: UiRect::all(px(1.)),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                surface(),
                ChildOf(bottom),
            ))
            .id();
        title(commands, section, name, sans);
        let body = commands
            .spawn((
                Node {
                    column_gap: px(7.),
                    ..row(percent(100.), 55.)
                },
                ChildOf(section),
            ))
            .id();
        if i == 0 {
            commands.spawn((
                png(images, include_bytes!("art/compass.png"))?,
                row(px(39.), 39.),
                Pickable::IGNORE,
                ChildOf(body),
            ));
            let tip = commands
                .spawn((
                    label(
                        "Niższy ping oznacza krótszy czas odpowiedzi serwera.",
                        sans,
                        12.,
                        Color::WHITE,
                    ),
                    Node {
                        width: px(294.),
                        ..default()
                    },
                    ChildOf(body),
                ))
                .id();
            let next = control(commands, body, px(22.), 25., 6);
            commands.spawn((
                png(images, include_bytes!("art/chev.png"))?,
                row(px(12.), 12.),
                Pickable::IGNORE,
                ChildOf(next),
            ));
            commands.entity(next).observe(
                move |e: On<Activate>, guard: ModalGuard, mut q: Query<&mut Text>| {
                    if guard.allows(e.entity)
                        && let Ok(mut t) = q.get_mut(tip)
                    {
                        t.0 = if t.0.starts_with("Niższy") {
                            "Naciśnij Esc, aby wrócić do poprzedniego ekranu."
                        } else {
                            "Niższy ping oznacza krótszy czas odpowiedzi serwera."
                        }
                        .into();
                    }
                },
            );
        } else {
            for (j, world) in ["Veyra", "Nerath"].iter().enumerate() {
                let b = control(commands, body, px(112.), 43., 7 + j as i32);
                let mut shield = png(images, include_bytes!("../selection/world-shield.png"))?;
                if j == 1 {
                    shield.color = Color::srgb_u8(100, 185, 255);
                }
                commands.spawn((shield, row(px(22.), 25.), Pickable::IGNORE, ChildOf(b)));
                let info = commands
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(2.),
                            ..default()
                        },
                        Pickable::IGNORE,
                        ChildOf(b),
                    ))
                    .id();
                commands.spawn((weighted(world, sans, 12., Color::WHITE, 650), ChildOf(info)));
                commands.spawn((
                    label("5 kanałów", sans, 11., Color::srgb_u8(201, 202, 208)),
                    ChildOf(info),
                ));
                commands.entity(b).observe(move|e:On<Activate>,guard:ModalGuard,mut owner:NonSendMut<crate::bevy_shell::owner::HostOwner>|{
 if guard.allows(e.entity)&&owner.login.visible{crate::bevy_shell::preview_selection::open_world(&mut owner,j);}
 });
            }
        }
    }
    Ok(panel)
}
fn next_scene(
    e: On<Activate>,
    guard: ModalGuard,
    art: Res<Gallery>,
    mut entry: ResMut<EntryArt>,
    mut scene: Query<(&mut Scene, &mut ImageNode)>,
    mut captions: Query<&mut Text, With<SceneTitle>>,
) {
    if !guard.allows(e.entity) {
        return;
    }
    if let Ok((mut state, mut image)) = scene.single_mut() {
        state.0 = (state.0 + 1) % 4;
        image.image = art.0[state.0].clone();
        entry.brook = image.image.clone();
        for mut t in &mut captions {
            t.0 = TITLES[state.0].into();
        }
    }
}
pub(super) fn actions(
    commands: &mut Commands,
    page: &Page,
    footer: Entity,
    images: &mut Assets<Image>,
) -> Result {
    let button = control(commands, footer, px(260.), 34., 0);
    commands
        .entity(button)
        .insert((
            LoginControl::Submit,
            Name::new("login.primary"),
            Part::Primary,
            Node {
                margin: UiRect::horizontal(px(12.)),
                column_gap: px(12.),
                border: UiRect::all(px(1.)),
                ..row(px(260.), 34.)
            },
            BackgroundGradient::from(LinearGradient::to_top(vec![
                ColorStop::new(Color::srgb_u8(104, 67, 48), percent(0.)),
                ColorStop::new(Color::srgb_u8(135, 88, 60), percent(100.)),
            ])),
            BorderColor::all(Color::srgb_u8(20, 21, 23)),
        ))
        .observe(activate);
    let mut key = png(images, include_bytes!("art/lightkey.png"))?;
    key.color = Color::srgb_u8(255, 215, 132);
    commands.spawn((key, row(px(17.), 17.), Pickable::IGNORE, ChildOf(button)));
    commands.spawn((
        weighted(
            "Zaloguj się",
            &page.sans,
            14.,
            Color::srgb_u8(255, 239, 205),
            700,
        ),
        ChildOf(button),
    ));
    let bar = commands
        .spawn((
            Node {
                margin: UiRect::all(px(12.)),
                padding: UiRect::top(px(10.)),
                border: UiRect::top(px(1.)),
                justify_content: JustifyContent::SpaceBetween,
                ..row(px(260.), 40.)
            },
            BorderColor::all(Color::srgb_u8(31, 32, 36)),
            ChildOf(footer),
        ))
        .id();
    for (i, (caption, action)) in [
        ("Utwórz konto", LoginControl::Register),
        ("Podgląd światów", LoginControl::PreviewSelection),
    ]
    .into_iter()
    .enumerate()
    {
        let b = control(
            commands,
            bar,
            px(if i == 0 { 83. } else { 118. }),
            29.,
            1 + i as i32,
        );
        commands.entity(b).insert(action).observe(activate);
        if i == 0 {
            commands
                .entity(b)
                .remove::<BackgroundGradient>()
                .remove::<BoxShadow>();
            commands.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    bottom: px(5.),
                    width: px(75.),
                    height: px(1.),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(215, 209, 196)),
                Pickable::IGNORE,
                ChildOf(b),
            ));
        }
        if i == 0 {
            commands
                .entity(b)
                .insert((BackgroundColor(Color::NONE), BorderColor::all(Color::NONE)));
        }
        commands.spawn((
            weighted(
                caption,
                &page.sans,
                12.,
                Color::srgb_u8(232, 230, 222),
                if i == 0 { 500 } else { 650 },
            ),
            ChildOf(b),
        ));
    }
    Ok(())
}
#[derive(Component, Default)]
struct Motion(f32);

fn animate_actions(
    time: Res<Time<Real>>,
    mut actions: Query<(
        &Hovered,
        Has<Pressed>,
        &mut Motion,
        &mut UiTransform,
        Option<&mut BoxShadow>,
        Option<&Part>,
    )>,
) {
    for (hover, pressed, mut motion, mut transform, shadow, part) in &mut actions {
        let target = if pressed {
            -1.
        } else if hover.0 {
            1.
        } else {
            0.
        };
        if motion.0 == target {
            continue;
        }
        let step = time.delta_secs() * if pressed { 20. } else { 8. };
        motion.0 += (target - motion.0).clamp(-step, step);
        let t = motion.0;
        match part {
            Some(Part::Primary) => {
                transform.translation = Val2::px(0., -1.5 * t);
                if let Some(mut shadow) = shadow {
                    shadow.0[0].color = Color::srgba(1., 0.74, 0.32, 0.14 * t.max(0.));
                }
            }
            Some(Part::Nav) => transform.scale = Vec2::splat(1. + 0.08 * t),
            _ => transform.translation = Val2::px(0., -1. * t),
        }
    }
}

#[path = "quick.rs"]
pub(super) mod quick;
