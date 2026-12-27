//! Shared navigation and keyboard hints on the native account, realm and character screens.
use super::*;
use crate::bevy_shell::game_ui::options::theme::{Ink, Surface};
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
    Logo(bool),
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
    color: Color,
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
            TextColor(color),
            if color == GOLD {
                Ink::Accent
            } else if color == MUTED {
                Ink::Muted
            } else {
                Ink::Text
            },
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

const PALE: Color = Color::srgb_u8(210, 211, 195);
const GOLD: Color = Color::srgb_u8(227, 200, 142);
const MUTED: Color = Color::srgb_u8(166, 175, 164);
fn tool(
    commands: &mut Commands,
    parent: Entity,
    brand: &Brand,
    icon: &ImageNode,
    caption: &str,
    order: i32,
    color: Color,
) -> Entity {
    let button = commands
        .spawn((
            bevy::ui_widgets::Button,
            TabIndex(order),
            Node {
                height: px(36.),
                align_items: AlignItems::Center,
                column_gap: px(7.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let mut image = icon.clone();
    image.color = color;
    commands.spawn((
        image,
        Node {
            width: px(15.),
            height: px(15.),
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(button),
    ));
    let caption_entity = text(commands, button, caption, &brand.sans, 12., color);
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
            BackgroundColor(Color::srgb_u8(40, 42, 50)),
            Name::new("entry.mast"),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                right: px(0.),
                top: px(0.),
                height: px(if stage == Stage::Account {
                    MAST_HEIGHT
                } else {
                    40.
                }),
                padding: mast_padding(false),
                border: UiRect::bottom(px(1.)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
            BorderColor::all(Color::srgba_u8(243, 203, 128, 64)),
            ChildOf(root),
        ))
        .id();
    // Keep the drag area behind the actions so a button press cannot move the window.
    commands
        .spawn((
            Node {
                left: px(0.),
                top: px(0.),
                ..super::front_page::full()
            },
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
            Name::new("entry.brand"),
            Node {
                column_gap: px(9.),
                align_items: AlignItems::Center,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(mast),
        ))
        .id();
    commands.spawn((
        brand.mark.clone(),
        Node {
            width: px(23.),
            height: px(23.),
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(id),
    ));
    let word = text(commands, id, "OTERYN", &brand.sans, 14., GOLD);
    commands
        .entity(word)
        .insert(bevy::text::LetterSpacing::Px(1.));
    if stage != Stage::Account {
        spawn_steps(commands, mast, brand, stage);
    }
    let actions = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: px(17.),
                ..default()
            },
            ChildOf(mast),
        ))
        .id();
    let settings = tool(commands, actions, brand, &brand.gear, "Ustawienia", 2, PALE);
    commands
        .entity(settings)
        .insert((
            super::chrome::ChromeButton::new(super::chrome::Action::Settings),
            Hovered::default(),
            BackgroundColor(Color::NONE),
        ))
        .insert(Name::new("entry.settings"))
        .observe(super::hero::quick::settings);
    let help = tool(commands, actions, brand, &brand.help, "Pomoc", 3, PALE);
    commands
        .entity(help)
        .insert((Name::new("login.toggle_top_bar"), super::help::HelpTrigger));
    let menu = commands
        .spawn((
            Name::new("login.top_bar"),
            super::help::HelpMenu,
            BorderColor::all(Color::srgba_u8(194, 164, 105, 150)),
            ZIndex(3),
            Node {
                position_type: PositionType::Absolute,
                top: percent(12.),
                left: percent(50.),
                margin: UiRect::left(px(-152.5)),
                width: px(305.),
                border: px(1.).all(),
                max_width: percent(92.),
                padding: UiRect::all(px(10.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(1.),
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(54, 56, 63)),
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
            PALE,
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
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                right: percent(10.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                column_gap: px(17.),
                ..default()
            },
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
                Node {
                    align_items: AlignItems::Center,
                    column_gap: px(8.),
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(steps),
            ))
            .id();
        let edge = if current {
            GOLD
        } else {
            Color::srgb_u8(200, 202, 211)
        };
        commands.spawn((
            Node {
                width: px(6.),
                height: px(6.),
                border: UiRect::all(px(1.)),
                ..default()
            },
            UiTransform::from_rotation(Rot2::degrees(45.)),
            BorderColor::all(edge),
            BackgroundColor(if current { GOLD } else { Color::NONE }),
            Pickable::IGNORE,
            ChildOf(group),
        ));
        text(
            commands,
            group,
            caption,
            &brand.sans,
            12.,
            if current {
                GOLD
            } else {
                Color::srgb_u8(198, 201, 211)
            },
        );
    }
}

fn spawn_selection_footer(commands: &mut Commands, root: Entity, brand: &Brand, stage: Stage) {
    let foot = commands
        .spawn((
            Part::Footer,
            Surface::Header,
            ZIndex(2),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                right: px(0.),
                bottom: px(0.),
                height: px(41.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::left(px(223.)),
                ..default()
            },
            BackgroundColor(Color::srgba_u8(40, 42, 50, 255)),
            ChildOf(root),
        ))
        .id();
    let keys = commands
        .spawn((
            Part::Keyboard,
            Node {
                align_items: AlignItems::Center,
                column_gap: px(8.),
                ..default()
            },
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
                Node {
                    border: UiRect::all(px(1.)),
                    padding: UiRect::horizontal(px(5.)),
                    ..default()
                },
                BorderColor::all(Color::srgb_u8(102, 105, 115)),
                Pickable::IGNORE,
                ChildOf(keys),
            ))
            .id();
        text(commands, keycap, key, &brand.sans, 11.5, PALE);
        text(commands, keys, caption, &brand.sans, 11.5, PALE);
    }
}

fn open_settings(
    event: On<Activate>,
    guard: ModalGuard,
    fields: Query<(Entity, &LoginField, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
) {
    if guard.allows(event.entity) {
        if owner.login.visible {
            read_fields(&mut owner, &fields);
        }
        owner.open_entry_options();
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
            Part::Logo(selection) => {
                let side = if compact {
                    26.
                } else if *selection {
                    48.
                } else {
                    32.
                };
                next.width = px(side * 720. / 236.);
                next.height = px(side);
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
