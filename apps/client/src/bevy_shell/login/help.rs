use super::{front_page::label, *};
#[derive(Component)]
pub(in crate::bevy_shell) struct HelpMenu;
#[derive(Component)]
pub(super) struct HelpRow;
pub(super) const FORGET: &str = "Wylogować urządzenie?";
const GOLD: Color = Color::srgb_u8(231, 197, 138);
const LIGHT: Color = Color::srgb_u8(230, 233, 220);
const EDGE: Color = Color::srgba_u8(194, 164, 105, 150);
pub(super) fn button(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    control: LoginControl,
    caption: &str,
    menu: bool,
) -> Entity {
    let b = commands
        .spawn((
            HelpRow,
            bevy::ui_widgets::Button,
            TabIndex(4),
            control,
            Hovered::default(),
            Node {
                width: if menu { percent(100.) } else { Val::Auto },
                min_height: px(34.),
                flex_shrink: 0.,
                padding: UiRect::horizontal(px(12.)),
                align_items: AlignItems::Center,
                justify_content: if menu {
                    JustifyContent::SpaceBetween
                } else {
                    JustifyContent::Center
                },
                border: if menu {
                    UiRect::bottom(px(1.))
                } else {
                    px(1.).all()
                },
                column_gap: px(12.),
                ..default()
            },
            BorderColor::all(if menu {
                Color::srgba_u8(166, 164, 125, 38)
            } else {
                EDGE
            }),
            BackgroundColor(Color::NONE),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    commands.spawn((
        label(caption, face, 13., if menu { LIGHT } else { GOLD }),
        ChildOf(b),
    ));
    if menu {
        commands.spawn((
            Node {
                width: px(6.),
                height: px(6.),
                border: UiRect {
                    top: px(1.),
                    right: px(1.),
                    ..default()
                },
                ..default()
            },
            UiTransform::from_rotation(Rot2::degrees(45.)),
            BorderColor::all(EDGE),
            Pickable::IGNORE,
            ChildOf(b),
        ));
    }
    b
}
pub(super) fn menu(commands: &mut Commands, page: &front_page::Page) {
    let top = page.menu;
    let face = &page.sans;
    commands.spawn((
        label("Pomoc i konto", face, 15., GOLD),
        Node {
            margin: UiRect::axes(px(12.), px(7.)),
            ..default()
        },
        ChildOf(top),
    ));
    for (control, caption) in [
        (LoginControl::News, "Aktualności"),
        (LoginControl::About, "O kliencie"),
        (LoginControl::Survey, "Ankieta"),
        (LoginControl::Support, "Pomoc techniczna"),
        (LoginControl::Cookies, "Polityka plików cookie"),
        (LoginControl::Register, "Utwórz konto"),
        (LoginControl::Advanced, "Ustawienia połączenia"),
        (LoginControl::ForgetDevice, "Wyloguj urządzenie"),
    ] {
        button(commands, top, face, control, caption, true);
    }
    let hint = bulletin::featured_hint(commands, face);
    commands.entity(top).add_child(hint);
    button(
        commands,
        top,
        face,
        LoginControl::CloseHelp,
        "Zamknij",
        false,
    );
}
pub(super) fn hover(
    mut rows: Query<(&Hovered, Has<Pressed>, &mut BackgroundColor), With<HelpRow>>,
) {
    for (hover, pressed, mut fill) in &mut rows {
        let c = if pressed {
            Color::srgba_u8(224, 195, 130, 60)
        } else if hover.0 {
            Color::srgba_u8(224, 195, 130, 29)
        } else {
            Color::NONE
        };
        if fill.0 != c {
            fill.0 = c;
        }
    }
}

pub(in crate::bevy_shell) fn dismiss(
    commands: &mut Commands,
    menus: &Query<(Entity, &Node), With<HelpMenu>>,
) -> bool {
    let mut closed = false;
    for (entity, node) in menus {
        if node.display != Display::None {
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(|mut n| n.display = Display::None);
            closed = true;
        }
    }
    closed
}
#[derive(Component)]
pub(super) struct HelpTrigger;
pub(super) fn outside(
    event: On<PointerPress>,
    parents: Query<&ChildOf>,
    menus: Query<(Entity, &Node), With<HelpMenu>>,
    triggers: Query<(), With<HelpTrigger>>,
    mut commands: Commands,
) {
    let target = event.original_event_target();
    if event.entity != target
        || std::iter::once(target)
            .chain(parents.iter_ancestors(target))
            .any(|e| menus.contains(e) || triggers.contains(e))
    {
        return;
    }
    dismiss(&mut commands, &menus);
}
fn card() -> impl Bundle {
    (
        Node {
            width: px(490.),
            max_width: percent(94.),
            max_height: percent(92.),
            padding: px(22.).all(),
            border: px(1.).all(),
            flex_direction: FlexDirection::Column,
            row_gap: px(9.),
            ..default()
        },
        BackgroundColor(Color::srgb_u8(54, 56, 63)),
        BorderColor::all(EDGE),
    )
}
pub(super) fn connection(
    commands: &mut Commands,
    modal: Entity,
    advanced: Entity,
    face: &Handle<Font>,
) -> Entity {
    commands.entity(advanced).insert((
        Node {
            display: Display::None,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..layer()
        },
        ZIndex(5),
        BackgroundColor(Color::srgba_u8(0, 8, 7, 160)),
        ChildOf(modal),
    ));
    let body = commands.spawn((card(), ChildOf(advanced))).id();
    commands.spawn((
        label("Ustawienia połączenia", face, 19., GOLD),
        ChildOf(body),
    ));
    body
}
pub(super) fn alert(commands: &mut Commands, root: Entity, face: &Handle<Font>) {
    commands
        .entity(root)
        .insert(BackgroundColor(Color::srgba_u8(0, 8, 7, 160)));
    let panel = commands
        .spawn((
            card(),
            TabGroup {
                order: 3,
                modal: true,
            },
            Name::new("login.alert"),
            ChildOf(root),
        ))
        .id();
    let title = commands
        .spawn((AlertTitle, Node::default(), ChildOf(panel)))
        .id();
    commands.spawn((label("", face, 20., GOLD), ChildOf(title)));
    commands.spawn((
        AlertText,
        label("", face, 14., LIGHT),
        TextLayout::default(),
        ChildOf(panel),
    ));
    let actions = commands
        .spawn((
            Node {
                justify_content: JustifyContent::End,
                column_gap: px(10.),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    button(
        commands,
        actions,
        face,
        LoginControl::DismissAlert,
        "Zamknij",
        false,
    );
    button(
        commands,
        actions,
        face,
        LoginControl::ConfirmForget,
        "Wyloguj",
        false,
    );
}
