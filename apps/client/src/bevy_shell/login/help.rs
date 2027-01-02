use super::{front_page::label, *};
use crate::bevy_shell::ui::sheet;
#[derive(Component)]
pub(in crate::bevy_shell) struct HelpMenu;
#[derive(Component)]
pub(super) struct HelpRow;
pub(super) const FORGET: &str = "Wylogować urządzenie?";
pub(super) fn button(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    control: LoginControl,
    caption: &str,
    menu: bool,
) -> Entity {
    let role = if menu {
        Role::HelpRow
    } else {
        Role::HelpButton
    };
    let b = commands
        .spawn((
            HelpRow,
            bevy::ui_widgets::Button,
            TabIndex(4),
            control,
            Hovered::default(),
            sheet::styled(
                "login.help.button",
                Node {
                    width: if menu { percent(100.) } else { Val::Auto },
                    flex_shrink: 0.,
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
                    ..default()
                },
            ),
            Paint(role),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    commands.spawn((label(caption, face, 13., role), ChildOf(b)));
    if menu {
        commands.spawn((
            sheet::styled("login.help.chevron", Node::default()),
            UiTransform::from_rotation(Rot2::degrees(45.)),
            Paint(Role::HelpChevron),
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
        label("Pomoc i konto", face, 15., Role::HelpTitle),
        sheet::styled("login.help.title", Node::default()),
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
    theme: Theme,
    mut rows: Query<(&Hovered, Has<Pressed>, &Paint, &mut BackgroundColor), With<HelpRow>>,
) {
    for (hover, pressed, rest, mut fill) in &mut rows {
        let c = theme.fill(if pressed {
            Role::HelpPressed
        } else if hover.0 {
            Role::HelpHover
        } else {
            rest.0
        });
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
fn card(name: &'static str) -> impl Bundle {
    (
        Name::new(name),
        sheet::styled_as(
            "login.card",
            Node {
                max_width: percent(94.),
                max_height: percent(92.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
        Paint(Role::HelpCard),
    )
}
pub(super) fn connection(
    commands: &mut Commands,
    modal: Entity,
    advanced: Entity,
    face: &Handle<Font>,
) -> Entity {
    commands.entity(advanced).insert((
        sheet::styled_as(
            "login.advanced_scrim",
            Node {
                display: Display::None,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..layer()
            },
        ),
        ZIndex(5),
        Paint(Role::HelpScrim),
        ChildOf(modal),
    ));
    let body = commands
        .spawn((card("login.connection"), ChildOf(advanced)))
        .id();
    commands.spawn((
        label("Ustawienia połączenia", face, 19., Role::HelpTitle),
        ChildOf(body),
    ));
    body
}
pub(super) fn alert(commands: &mut Commands, root: Entity, face: &Handle<Font>) {
    commands.entity(root).insert(Paint(Role::HelpScrim));
    let panel = commands
        .spawn((
            card("login.alert"),
            TabGroup {
                order: 3,
                modal: true,
            },
            ChildOf(root),
        ))
        .id();
    let title = commands
        .spawn((AlertTitle, Node::default(), ChildOf(panel)))
        .id();
    commands.spawn((label("", face, 20., Role::HelpTitle), ChildOf(title)));
    commands.spawn((
        AlertText,
        label("", face, 14., Role::HelpCard),
        TextLayout::default(),
        ChildOf(panel),
    ));
    let actions = commands
        .spawn((
            sheet::styled(
                "login.alert.actions",
                Node {
                    justify_content: JustifyContent::End,
                    ..default()
                },
            ),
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
