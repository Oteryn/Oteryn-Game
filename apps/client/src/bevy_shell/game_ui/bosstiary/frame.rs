//! The window with its tabs, and the parts of a page that stay while its content changes.
use super::*;
use parts::LocalPicture;

/// The parts of the window that stay while its pages change.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub root: Entity,
    pub notice: Entity,
    strip: Entity,
    body: Entity,
    bottom: Entity,
}

/// The open page. `main` and `pager` are drawn from the page's model.
#[derive(Clone, Copy, Debug)]
pub(super) struct Page {
    pub tab: BossTab,
    pub body: Entity,
    pub bottom: Entity,
    pub main: Entity,
    pub pager: Entity,
}

/// The ink of the three stages and of a stage that is not reached.
const STARS: [Color; 3] = [
    Color::srgb_u8(201, 145, 98),
    Color::srgb_u8(191, 203, 219),
    Color::srgb_u8(239, 197, 102),
];
const DARK: Color = Color::srgb_u8(44, 44, 44);

/// `ICONS` with `ICON_TOOLTIPS` of bosstiary.lua; the letter stands for the icon.
fn kind(category: u8) -> (&'static str, Color, &'static str) {
    match category {
        2 => (
            "A",
            Color::srgb_u8(134, 165, 203),
            caption(
                "Archfoe\n\nFor unlocking a level, you will receive the following boss points:\n\
                 Prowess: 10\nExpertise: 30\nMastery: 60",
                "Arcywróg\n\nZa odblokowanie poziomu otrzymasz punkty bossów:\n\
                 Biegłość: 10\nEkspertyza: 30\nMistrzostwo: 60",
            ),
        ),
        3 => (
            "N",
            Color::srgb_u8(199, 139, 92),
            caption(
                "Nemesis\n\nFor unlocking a level, you will receive the following boss points:\n\
                 Prowess: 10\nExpertise: 30\nMastery: 60",
                "Nemezis\n\nZa odblokowanie poziomu otrzymasz punkty bossów:\n\
                 Biegłość: 10\nEkspertyza: 30\nMistrzostwo: 60",
            ),
        ),
        _ => (
            "B",
            Color::srgb_u8(109, 172, 156),
            caption(
                "Bane\n\nFor unlocking a level, you will receive the following boss points:\n\
                 Prowess: 5\nExpertise: 15\nMastery: 30",
                "Zguba\n\nZa odblokowanie poziomu otrzymasz punkty bossów:\n\
                 Biegłość: 5\nEkspertyza: 15\nMistrzostwo: 30",
            ),
        ),
    }
}

/// A small mark with a letter and a hover text.
fn letter(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (text, ink, hover): (&str, Color, &str),
) -> Entity {
    let id = commands
        .spawn((
            Node {
                width: px(13.),
                height: px(13.),
                border: px(1.).all(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_shrink: 0.,
                ..default()
            },
            BorderColor::all(ink),
            BackgroundColor(Color::srgb_u8(36, 36, 36)),
            HoverText(hover.into()),
            ChildOf(parent),
        ))
        .id();
    label(commands, skins, id, text, ink);
    id
}

pub(super) fn type_icon(commands: &mut Commands, skins: &Skins, parent: Entity, category: u8) {
    let (text, ink, hover) = kind(category);
    let file = match category {
        2 => "images/icon-bosstiary-archfoe.png",
        3 => "images/icon-bosstiary-nemesis.png",
        _ => "images/icon-bosstiary-bane.png",
    };
    let picture = Picture::Local(
        LocalPicture::whole(file, 13, 13),
        Box::new(Picture::Letters(text.into(), ink)),
    );
    let place = commands
        .spawn((
            Node {
                width: px(13.),
                height: px(13.),
                flex_shrink: 0.,
                ..default()
            },
            HoverText(hover.into()),
            ChildOf(parent),
        ))
        .id();
    parts::picture(commands, skins, place, &picture, 13.);
}

/// One, two or three marks, dark until the stage is reached.
fn stars(commands: &mut Commands, skins: &Skins, parent: Entity, stage: usize, lit: bool) {
    let (file, color) = match (lit, stage) {
        (false, _) => ("images/icon-star-dark.png", DARK),
        (true, 0) => ("images/icon-star-bronze.png", STARS[0]),
        (true, 1) => ("images/icon-star-silver.png", STARS[1]),
        (true, _) => ("images/icon-star-gold.png", STARS[2]),
    };
    let star = Picture::Local(
        LocalPicture::whole(file, 9, 10),
        Box::new(Picture::Swatch(color, 7.)),
    );
    let place = node(commands, parent, row(0.));
    for _ in 0..=stage {
        parts::picture(commands, skins, place, &star, 10.);
    }
}

/// `ProgressBorder1` to `3` with the stars below them.
pub(super) fn progress(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    width: f32,
    (kills, goals): (u32, [u32; 3]),
) {
    let place = node(commands, parent, column(3.));
    kill_bars(
        commands,
        skins,
        place,
        Vec2::new(width, 14.),
        (kills, goals),
        Some(&kills.to_string()),
    );
    let line = node(commands, place, row(2.));
    for (stage, goal) in goals.into_iter().enumerate() {
        let cell = node(
            commands,
            line,
            Node {
                width: px(width),
                justify_content: JustifyContent::Center,
                flex_shrink: 0.,
                ..default()
            },
        );
        stars(commands, skins, cell, stage, kills >= goal);
    }
}

/// A button of this width with a caption.
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (text, width): (&str, f32),
    action: Action,
) -> Entity {
    commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            action,
            ChildOf(parent),
        ))
        .with_child(source::button_caption(text, skins.font.clone()))
        .observe(activate)
        .id()
}

pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    texture: Option<Handle<Image>>,
) -> Frame {
    let root = commands
        .spawn((
            Shell,
            crate::bevy_shell::ui::window_layout::WindowLayer("bosstiary"),
            GlobalZIndex(150),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .observe(actions::answered)
        .id();
    let window = commands
        .spawn((
            BackgroundColor(Color::srgb_u8(72, 72, 72)),
            BorderColor {
                top: Color::srgb_u8(120, 120, 120),
                left: Color::srgb_u8(108, 108, 108),
                right: Color::srgb_u8(27, 27, 27),
                bottom: Color::srgb_u8(27, 27, 27),
            },
            Node {
                width: px(otui::BOSS_W),
                height: px(otui::BOSS_H),
                max_width: percent(98.),
                max_height: percent(90.),
                border: px(2.).all(),
                padding: UiRect::bottom(px(8.)),
                ..column(4.)
            },
            ChildOf(root),
        ))
        .id();
    if let Some(image) = texture {
        commands.entity(window).try_insert(ImageNode {
            image,
            rect: Some(Rect::new(4., 19., 100., 111.)),
            image_mode: NodeImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: 1.,
            },
            ..default()
        });
    }
    let title = commands
        .spawn((
            BackgroundColor(Color::srgba_u8(0, 0, 0, 94)),
            Node {
                height: px(21.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            ChildOf(window),
        ))
        .id();
    commands.spawn((
        source::text(
            caption("Cyclopedia", "Cyklopedia"),
            source::font(skins.font.clone(), false),
        ),
        ChildOf(title),
    ));
    let line = commands
        .spawn((
            BackgroundColor(Color::srgb_u8(64, 64, 64)),
            BorderColor::all(Color::srgb_u8(32, 32, 32)),
            Node {
                height: px(otui::CYCLO_STRIP_H),
                border: px(1.).all(),
                margin: UiRect {
                    left: px(14.),
                    right: px(14.),
                    top: px(5.),
                    bottom: px(2.),
                },
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(window),
        ))
        .id();
    let strip = node(
        commands,
        line,
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            align_items: AlignItems::Center,
            ..default()
        },
    );
    commands
        .spawn((
            Close(generation),
            source::button(skins.buttons.clone(), 72.),
            ChildOf(line),
        ))
        .with_child(source::button_caption(
            caption("Close", "Zamknij"),
            skins.font.clone(),
        ))
        .observe(close);
    let body = node(
        commands,
        window,
        Node {
            width: percent(100.),
            min_height: px(0.),
            flex_grow: 1.,
            flex_shrink: 1.,
            ..column(0.)
        },
    );
    let line = node(
        commands,
        window,
        Node {
            width: percent(100.),
            height: px(14.),
            padding: UiRect::horizontal(px(14.)),
            overflow: Overflow::clip(),
            flex_shrink: 0.,
            ..default()
        },
    );
    let notice = label(commands, skins, line, "", GREY);
    let bottom = node(
        commands,
        window,
        Node {
            width: percent(100.),
            height: px(20.),
            flex_shrink: 0.,
            ..default()
        },
    );
    Frame {
        root,
        notice,
        strip,
        body,
        bottom,
    }
}

/// The tabs of the Cyclopedia with this page's one marked.
pub(super) fn strip(
    commands: &mut Commands,
    skins: &Skins,
    frame: Frame,
    generation: u64,
    tab: BossTab,
) {
    use super::super::cyclopedia_navigation::{Subject, icon_bar};
    commands.entity(frame.strip).despawn_children();
    icon_bar(
        commands,
        skins,
        frame.strip,
        generation,
        Subject::Bosstiary,
        Some(tab),
    );
}

/// The parts of a page that stay while the server's answers change its content.
pub(super) fn page(
    commands: &mut Commands,
    skins: &Skins,
    frame: Frame,
    (generation, tab): (u64, BossTab),
    view: &View,
    rows: &(Vec<Row>, Option<usize>),
    difficulty: bool,
) -> Page {
    let body = commands
        .spawn((
            Window,
            bevy::ui_widgets::ScrollArea,
            super::super::install::RememberScroll("bosstiary", tab as u32),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                overflow: Overflow::scroll_y(),
                padding: UiRect::horizontal(px(14.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
            ChildOf(frame.body),
        ))
        .id();
    let bottom = node(
        commands,
        frame.bottom,
        Node {
            width: percent(100.),
            height: px(20.),
            padding: UiRect::horizontal(px(14.)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::End,
            ..default()
        },
    );
    let pager = node(
        commands,
        bottom,
        Node {
            position_type: PositionType::Absolute,
            left: px(0.),
            width: percent(100.),
            height: px(20.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    let main = match tab {
        BossTab::Catalogue => {
            gallery::top(commands, skins, body, view);
            gallery::search(commands, skins, bottom, view);
            node(
                commands,
                body,
                Node {
                    width: percent(100.),
                    ..column(0.)
                },
            )
        }
        BossTab::Slots => node(
            commands,
            body,
            Node {
                width: percent(100.),
                ..column(10.)
            },
        ),
        BossTab::Encounter => {
            encounter::page(commands, skins, body, generation, view, rows, difficulty)
        }
    };
    Page {
        tab,
        body,
        bottom,
        main,
        pager,
    }
}

/// `StarBase`: what the three stages give.
pub(super) fn legend(commands: &mut Commands, skins: &Skins, parent: Entity) {
    let ink = Color::srgb_u8(188, 188, 188);
    for (stage, (text, hover)) in [
        (
            caption("Prowess", "Biegłość"),
            caption(
                "Once you have reached the Prowess level, you can assign the boss\nto a boss slot.",
                "Po osiągnięciu biegłości możesz przypisać bossa\ndo miejsca na bossa.",
            ),
        ),
        (
            caption("Expertise", "Ekspertyza"),
            caption(
                "Once you have reached the Expertise Level, you can display the\n\
                 boss on a Podium of Vigour.",
                "Po osiągnięciu ekspertyzy możesz pokazać bossa\nna Podium of Vigour.",
            ),
        ),
        (
            caption("Mastery", "Mistrzostwo"),
            caption(
                "Once you have reached the Mastery Level, you will receive an\n\
                 additional 25% loot bonus when the boss is assigned to a boss slot.",
                "Po osiągnięciu mistrzostwa otrzymasz dodatkowe 25% premii\n\
                 do łupów, gdy boss zajmuje miejsce na bossa.",
            ),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let line = node(
            commands,
            parent,
            Node {
                width: percent(100.),
                align_items: AlignItems::Center,
                ..row(8.)
            },
        );
        let marks = node(
            commands,
            line,
            Node {
                width: px(50.),
                justify_content: JustifyContent::End,
                flex_shrink: 0.,
                ..default()
            },
        );
        stars(commands, skins, marks, stage, true);
        label(commands, skins, line, text, ink);
        node(
            commands,
            line,
            Node {
                flex_grow: 1.,
                ..default()
            },
        );
        letter(commands, skins, line, ("?", ink, hover));
    }
}
