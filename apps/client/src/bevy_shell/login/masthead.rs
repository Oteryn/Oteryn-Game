//! Shared navigation and keyboard hints on the native account, realm and character screens.
use super::*;
use crate::bevy_shell::game_ui::options::theme::{Ink, Surface};
use crate::bevy_shell::ui::sheet;
use bevy::window::PrimaryWindow;

#[derive(Resource, Clone)]
pub(in crate::bevy_shell) struct Brand {
    pub(super) mark: ImageNode,
    pub(super) sans: Handle<Font>,
    pub(super) gear: ImageNode,
    pub(super) help: ImageNode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::bevy_shell) enum Stage {
    Account,
    Realms,
    Characters,
}

#[derive(Component)]
pub(in crate::bevy_shell) struct LoginFooterParent;

const MAST_HEIGHT: f32 = 40.;
const CONTROLS_WIDTH: f32 = 115.;

#[derive(Component)]
pub(super) enum Part {
    Mast,
    Steps,
    Footer,
    Keyboard,
    ToolLabel,
}

fn text(
    commands: &mut Commands,
    parent: Entity,
    caption: &str,
    face: &Handle<Font>,
    size: f32,
    role: Role,
) -> Entity {
    commands
        .spawn((
            Text::new(caption),
            TextFont {
                font: face.clone().into(),
                font_size: FontSize::Px(size),
                weight: bevy::text::FontWeight(if caption == "OTERYN" { 700 } else { 650 }),
                font_variations: bevy::text::FontVariations::builder()
                    .set(
                        bevy::text::FontVariationTag::WEIGHT,
                        (if caption == "OTERYN" { 700 } else { 650 }) as f32,
                    )
                    .build(),
                ..default()
            },
            TextLayout::no_wrap(),
            Drawn::new(role),
            if matches!(role, Role::MastBrand | Role::MastStepCurrent) {
                Ink::Accent
            } else {
                Ink::Text
            },
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

fn tool(
    commands: &mut Commands,
    parent: Entity,
    brand: &Brand,
    icon: &ImageNode,
    caption: &str,
    order: i32,
) -> Entity {
    let button = commands
        .spawn((
            bevy::ui_widgets::Button,
            TabIndex(order),
            Name::new("entry.tool"),
            sheet::styled_as(
                "entry.tool",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        icon.clone(),
        Drawn::new(Role::Mast),
        sheet::styled("entry.tool.icon", Node::default()),
        Pickable::IGNORE,
        ChildOf(button),
    ));
    let caption_entity = text(commands, button, caption, &brand.sans, 12., Role::Mast);
    commands.entity(caption_entity).insert(Part::ToolLabel);
    button
}

pub(in crate::bevy_shell) fn spawn(
    commands: &mut Commands,
    root: Entity,
    brand: &Brand,
    stage: Stage,
) -> (Entity, Entity) {
    let mast = commands
        .spawn((
            Part::Mast,
            ZIndex(2),
            Paint(Role::Mast),
            sheet::styled(
                "entry.mast",
                Node {
                    position_type: PositionType::Absolute,
                    height: px(if stage == Stage::Account {
                        MAST_HEIGHT
                    } else {
                        40.
                    }),
                    padding: mast_padding(false),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    // Keep the drag area behind the actions so a button press cannot move the window.
    commands
        .spawn((
            sheet::styled(
                "entry.drag",
                Node {
                    ..super::front_page::full()
                },
            ),
            ChildOf(mast),
        ))
        .observe(
            |event: On<PointerPress>, mut window: Single<&mut Window, With<PrimaryWindow>>| {
                if event.button == PointerButton::Primary {
                    window.start_drag_move();
                }
            },
        );
    let id = commands
        .spawn((
            sheet::styled(
                "entry.brand",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(mast),
        ))
        .id();
    commands.spawn((
        brand.mark.clone(),
        sheet::styled("entry.brand.mark", Node::default()),
        Pickable::IGNORE,
        ChildOf(id),
    ));
    let word = text(commands, id, "OTERYN", &brand.sans, 14., Role::MastBrand);
    commands
        .entity(word)
        .insert(bevy::text::LetterSpacing::Px(1.));
    if stage != Stage::Account {
        spawn_steps(commands, mast, brand, stage);
    }
    let actions = commands
        .spawn((
            sheet::styled(
                "entry.actions",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(mast),
        ))
        .id();
    let settings = tool(commands, actions, brand, &brand.gear, "Ustawienia", 2);
    commands
        .entity(settings)
        .insert((
            super::chrome::ChromeButton::new(super::chrome::Action::Settings),
            Hovered::default(),
            BackgroundColor::default(),
        ))
        .insert(Name::new("entry.settings"))
        .observe(super::hero::quick::settings);
    let help = tool(commands, actions, brand, &brand.help, "Pomoc", 3);
    commands
        .entity(help)
        .insert((Name::new("login.toggle_top_bar"), super::help::HelpTrigger));
    let menu = commands
        .spawn((
            super::help::HelpMenu,
            Paint(Role::HelpCard),
            ZIndex(3),
            sheet::styled(
                "login.top_bar",
                Node {
                    position_type: PositionType::Absolute,
                    top: percent(12.),
                    left: percent(50.),
                    margin: UiRect::left(px(-152.5)),
                    max_width: percent(92.),
                    flex_direction: FlexDirection::Column,
                    display: Display::None,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    if stage == Stage::Account {
        commands.entity(root).insert(LoginFooterParent);
    } else {
        spawn_selection_footer(commands, root, brand, stage);
        commands.entity(help).observe(super::hero::quick::help);
        text(
            commands,
            menu,
            "Wybierz świat i kanał, a następnie postać.",
            &brand.sans,
            14.,
            Role::Mast,
        );
    }
    (menu, help)
}

fn mast_padding(compact: bool) -> UiRect {
    UiRect {
        left: px(if compact { 10. } else { 14. }),
        right: px(CONTROLS_WIDTH + 12.),
        ..default()
    }
}

fn spawn_steps(commands: &mut Commands, mast: Entity, brand: &Brand, stage: Stage) {
    let steps = commands
        .spawn((
            Part::Steps,
            sheet::styled(
                "entry.steps",
                Node {
                    position_type: PositionType::Absolute,
                    right: percent(10.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(mast),
        ))
        .id();
    for (caption, current) in [
        ("Konto", false),
        ("Świat i kanał", stage == Stage::Realms),
        ("Postać", stage == Stage::Characters),
        ("Gra", false),
    ]
    .into_iter()
    {
        let group = commands
            .spawn((
                sheet::styled(
                    "entry.step",
                    Node {
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                ChildOf(steps),
            ))
            .id();
        let role = if current {
            Role::MastStepCurrent
        } else {
            Role::MastStep
        };
        commands.spawn((
            sheet::styled("entry.step.mark", Node::default()),
            UiTransform::from_rotation(Rot2::degrees(45.)),
            Paint(role),
            Pickable::IGNORE,
            ChildOf(group),
        ));
        text(commands, group, caption, &brand.sans, 12., role);
    }
}

fn spawn_selection_footer(commands: &mut Commands, root: Entity, brand: &Brand, stage: Stage) {
    let foot = commands
        .spawn((
            Part::Footer,
            Surface::Header,
            ZIndex(2),
            sheet::styled(
                "entry.footer",
                Node {
                    position_type: PositionType::Absolute,
                    height: px(41.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
            ),
            Paint(Role::MastFooter),
            ChildOf(root),
        ))
        .id();
    let keys = commands
        .spawn((
            Part::Keyboard,
            sheet::styled(
                "entry.keys",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(foot),
        ))
        .id();
    for (key, caption) in [
        (
            "Enter",
            if stage == Stage::Realms {
                "Zatwierdź wybór"
            } else {
                "Wejdź do gry"
            },
        ),
        ("Esc", "Wróć"),
    ] {
        let keycap = commands
            .spawn((
                sheet::styled("entry.key", Node::default()),
                Paint(Role::MastKey),
                Pickable::IGNORE,
                ChildOf(keys),
            ))
            .id();
        text(commands, keycap, key, &brand.sans, 11.5, Role::Mast);
        text(commands, keys, caption, &brand.sans, 11.5, Role::Mast);
    }
}

pub(super) fn fit(
    window: Query<&Window, With<PrimaryWindow>>,
    mut parts: Query<(&Part, &mut Node)>,
) {
    let Ok(window) = window.single() else { return };
    let (w, h) = (window.width(), window.height());
    let compact = w <= 600.;

    for (part, mut node) in &mut parts {
        let mut next = node.clone();
        match part {
            Part::Mast => {
                next.padding = mast_padding(compact);
            }
            Part::Steps => {
                next.display = if w < 890. {
                    Display::None
                } else {
                    Display::Flex
                }
            }
            Part::Footer => {
                next.height = px(if h <= 500. {
                    25.
                } else if compact {
                    29.
                } else {
                    36.
                });
                next.justify_content = if compact {
                    JustifyContent::End
                } else {
                    JustifyContent::SpaceBetween
                };
            }
            Part::Keyboard => {
                next.display = if w < 900. {
                    Display::None
                } else {
                    Display::Flex
                }
            }
            Part::ToolLabel => {
                next.display = if w <= 480. {
                    Display::None
                } else {
                    Display::Flex
                }
            }
        }
        if *node != next {
            *node = next;
        }
    }
}

pub(super) fn toggle_menu(commands: &mut Commands, menu: Entity) {
    commands
        .entity(menu)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.display = if node.display == Display::None {
                Display::Flex
            } else {
                Display::None
            };
        });
}
