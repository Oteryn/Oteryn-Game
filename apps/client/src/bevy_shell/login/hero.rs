//! Native geometry for the Oteryn login illustration, introduction and identity actions.
use super::{front_page::*, *};
use crate::bevy_shell::ui::sheet;
use bevy::text::LineHeight;

#[derive(Resource, Clone)]
pub(in crate::bevy_shell) struct EntryArt {
    pub(in crate::bevy_shell) extras: bool,
    pub(in crate::bevy_shell) portraits: bool,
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
/// A button of the login page that opens a sample world.
#[derive(Component)]
struct SampleWorld;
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
    app.add_systems(Update, (fit, animate_actions, sample_worlds));
}
fn sample_worlds(
    mut commands: Commands,
    owner: NonSend<crate::bevy_shell::owner::HostOwner>,
    buttons: Query<(Entity, Has<InteractionDisabled>), With<SampleWorld>>,
) {
    let disabled = !crate::bevy_shell::preview_selection::available(&owner);
    for (button, shown) in &buttons {
        if disabled && !shown {
            commands.entity(button).insert(InteractionDisabled);
        } else if !disabled && shown {
            commands.entity(button).remove::<InteractionDisabled>();
        }
    }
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
/// `Paint` supplies the colour.
fn no_shadow() -> ShadowStyle {
    ShadowStyle {
        x_offset: px(0.),
        y_offset: px(0.),
        spread_radius: px(0.),
        blur_radius: px(0.),
        ..default()
    }
}
fn surface() -> impl Bundle {
    (
        Paint(Role::LoginCard),
        BoxShadow(vec![ShadowStyle {
            y_offset: px(3.),
            blur_radius: px(13.),
            ..no_shadow()
        }]),
    )
}
fn title(c: &mut Commands, parent: Entity, name: &str, font: &Handle<Font>) {
    let bar = c
        .spawn((
            sheet::styled("login.section.title", row(percent(100.), 24.)),
            Paint(Role::LoginCardTitle),
            ChildOf(parent),
        ))
        .id();
    c.spawn((
        weighted(
            name,
            font,
            if name == "Logowanie" { 13. } else { 12. },
            Role::LoginCardTitle,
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
        sheet::styled("login.control", row(width, h)),
        Paint(Role::LoginButton),
        BoxShadow(vec![ShadowStyle {
            y_offset: px(1.),
            blur_radius: px(1.),
            ..no_shadow()
        }]),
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
        gate,
    ]));
    commands.insert_resource(EntryArt {
        extras: true,
        portraits: true,
        brook: scene.image.clone(),
        sans: sans.clone(),
        serif: serif.clone(),
    });
    let board = commands
        .spawn((
            sheet::styled(
                "login.frame",
                Node {
                    position_type: PositionType::Absolute,
                    justify_content: JustifyContent::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            ChildOf(modal),
        ))
        .id();
    commands.spawn((
        Scene(0),
        scene,
        sheet::styled("login.scene", full()),
        Pickable::IGNORE,
        ChildOf(board),
    ));
    commands.spawn((
        sheet::styled("login.scene.shade", full()),
        Paint(Role::LoginSceneShade),
        Pickable::IGNORE,
        ChildOf(board),
    ));
    let stack = commands
        .spawn((
            Part::Panel,
            sheet::styled(
                "login.stack",
                Node {
                    position_type: PositionType::Absolute,
                    align_items: AlignItems::Center,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(4.),
                    ..default()
                },
            ),
            ChildOf(board),
        ))
        .id();
    let word = commands
        .spawn((
            Part::Word,
            sheet::styled("login.word", row(px(202.), 62.)),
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
        let mut layer = commands.spawn((
            logo.clone(),
            sheet::styled(
                "login.logo",
                Node {
                    left: px(x),
                    top: px(y),
                    ..full()
                },
            ),
            Pickable::IGNORE,
            ChildOf(word),
        ));
        if alpha > 0 {
            layer.insert(Drawn::faded(Role::LoginLogoShadow, alpha));
        }
    }
    let panel = commands
        .spawn((
            sheet::styled(
                "login.window",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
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
            Role::LoginBody,
        ),
        TextLayout::justify(Justify::Center),
        LineHeight::Px(20.),
        sheet::styled("login.intro", Node::default()),
        ChildOf(panel),
    ));
    let nav = control(commands, board, px(175.), 30., 3);
    commands
        .entity(nav)
        .insert((
            Part::Nav,
            sheet::styled(
                "login.next_scene",
                Node {
                    position_type: PositionType::Absolute,
                    bottom: px(15.),
                    ..row(px(175.), 30.)
                },
            ),
            Paint(Role::LoginSceneButton),
        ))
        .observe(next_scene);
    commands.spawn((
        png(images, include_bytes!("art/map.png"))?,
        sheet::styled("login.next_scene.icon", row(px(13.), 13.)),
        Pickable::IGNORE,
        ChildOf(nav),
    ));
    commands.spawn((
        SceneTitle,
        weighted(TITLES[0], sans, 12., Role::LoginSceneButton, 650),
        ChildOf(nav),
    ));
    commands.spawn((
        png(images, include_bytes!("art/chev.png"))?,
        sheet::styled("login.next_scene.arrow", row(px(12.), 12.)),
        Pickable::IGNORE,
        ChildOf(nav),
    ));
    let bottom = commands
        .spawn((
            Part::Bottom,
            sheet::styled(
                "login.bottom",
                Node {
                    position_type: PositionType::Absolute,
                    ..row(px(660.), 90.)
                },
            ),
            ChildOf(board),
        ))
        .id();
    for (i, name) in ["Wskazówka", "Światy w podglądzie"].iter().enumerate() {
        let section = commands
            .spawn((
                sheet::styled(
                    "login.bottom.section",
                    Node {
                        width: px(if i == 0 { 408. } else { 248. }),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                surface(),
                ChildOf(bottom),
            ))
            .id();
        title(commands, section, name, sans);
        let body = commands
            .spawn((
                sheet::styled(
                    "login.bottom.row",
                    Node {
                        ..row(percent(100.), 55.)
                    },
                ),
                ChildOf(section),
            ))
            .id();
        if i == 0 {
            commands.spawn((
                png(images, include_bytes!("art/compass.png"))?,
                sheet::styled("login.tip.icon", row(px(39.), 39.)),
                Pickable::IGNORE,
                ChildOf(body),
            ));
            let tip = commands
                .spawn((
                    label(
                        "Niższy ping oznacza krótszy czas odpowiedzi serwera.",
                        sans,
                        12.,
                        Role::LoginNote,
                    ),
                    sheet::styled("login.tip", Node::default()),
                    ChildOf(body),
                ))
                .id();
            let next = control(commands, body, px(22.), 25., 6);
            commands.spawn((
                png(images, include_bytes!("art/chev.png"))?,
                sheet::styled("login.tip.arrow", row(px(12.), 12.)),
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
                commands.entity(b).insert(SampleWorld);
                let shield = png(images, include_bytes!("../selection/world-shield.png"))?;
                let mut shield = commands.spawn((
                    shield,
                    sheet::styled("login.world.shield", row(px(22.), 25.)),
                    Pickable::IGNORE,
                    ChildOf(b),
                ));
                if j == 1 {
                    shield.insert(Drawn::new(Role::LoginShieldSecond));
                }
                let info = commands
                    .spawn((
                        sheet::styled(
                            "login.world.labels",
                            Node {
                                flex_direction: FlexDirection::Column,
                                ..default()
                            },
                        ),
                        Pickable::IGNORE,
                        ChildOf(b),
                    ))
                    .id();
                commands.spawn((
                    weighted(world, sans, 12., Role::LoginNote, 650),
                    ChildOf(info),
                ));
                commands.spawn((
                    label("5 kanałów", sans, 11., Role::LoginNoteMuted),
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
            Part::Primary,
            sheet::styled(
                "login.primary",
                Node {
                    ..row(px(260.), 34.)
                },
            ),
            Paint(Role::LoginPrimary),
        ))
        .observe(activate);
    commands.spawn((
        png(images, include_bytes!("art/lightkey.png"))?,
        Drawn::new(Role::LoginPrimaryIcon),
        sheet::styled("login.primary.icon", row(px(17.), 17.)),
        Pickable::IGNORE,
        ChildOf(button),
    ));
    commands.spawn((
        weighted("Zaloguj się", &page.sans, 14., Role::LoginPrimary, 700),
        ChildOf(button),
    ));
    let bar = commands
        .spawn((
            sheet::styled(
                "login.links",
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(px(260.), 40.)
                },
            ),
            Paint(Role::LoginRule),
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
                .insert(Paint(Role::LoginLink))
                .remove::<BoxShadow>();
            commands.spawn((
                sheet::styled(
                    "login.link.rule",
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ),
                Paint(Role::LoginLinkRule),
                Pickable::IGNORE,
                ChildOf(b),
            ));
        }
        commands.spawn((
            weighted(
                caption,
                &page.sans,
                12.,
                if i == 0 {
                    Role::LoginLink
                } else {
                    Role::LoginButton
                },
                if i == 0 { 500 } else { 650 },
            ),
            ChildOf(b),
        ));
    }
    Ok(())
}
#[derive(Component, Default)]
struct Motion(f32);

/// Login actions with their interaction state and animated parts.
type AnimatedActions<'w, 's> = Query<
    'w,
    's,
    (
        &'static Hovered,
        Has<Pressed>,
        &'static mut Motion,
        &'static mut UiTransform,
        Option<&'static mut BoxShadow>,
        Option<&'static Part>,
    ),
>;

fn animate_actions(time: Res<Time<Real>>, theme: Theme, mut actions: AnimatedActions) {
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
                    let glow = theme.shadow(Role::LoginPrimaryGlow);
                    shadow.0[0].color = glow.with_alpha(glow.alpha() * t.max(0.));
                }
            }
            Some(Part::Nav) => transform.scale = Vec2::splat(1. + 0.08 * t),
            _ => transform.translation = Val2::px(0., -t),
        }
    }
}

#[path = "quick.rs"]
pub(super) mod quick;
