//! The pages in the Cyclopedia window, and the parts of a page that stay while its content changes.
use super::*;
use crate::bevy_shell::ui::sheet;
use parts::LocalPicture;

/// The open page. `main` and `pager` are drawn from the page's model.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub tab: BossTab,
    /// The Cyclopedia window around the page.
    pub panel: Entity,
    pub notice: Entity,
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
            sheet::styled(
                "bosstiary.letter",
                Node {
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BorderColor::all(ink),
            sheet::background("bosstiary.letter"),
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
            sheet::styled(
                "bosstiary.type",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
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
    let place = node(commands, parent, sheet::styled("bosstiary.stars", row(0.)));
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
    let place = node(
        commands,
        parent,
        sheet::styled("bosstiary.kills", column(0.)),
    );
    kill_bars(
        commands,
        skins,
        place,
        Vec2::new(width, 14.),
        (kills, goals),
        Some(&kills.to_string()),
    );
    let line = node(
        commands,
        place,
        sheet::styled("bosstiary.kills.stars", row(0.)),
    );
    for (stage, goal) in goals.into_iter().enumerate() {
        let cell = node(
            commands,
            line,
            sheet::styled(
                "bosstiary.progress.stage",
                Node {
                    width: px(width),
                    justify_content: JustifyContent::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        stars(commands, skins, cell, stage, kills >= goal);
    }
}

/// A button of this width with a caption.
pub fn button(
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

/// The root of the window: it stays while the pages in it change.
pub(super) fn spawn(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            Shell,
            crate::bevy_shell::ui::window_layout::WindowLayer("bosstiary"),
            GlobalZIndex(150),
            Pickable::IGNORE,
            sheet::styled(
                "bosstiary.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .observe(actions::answered)
        .id()
}

/// The parts of a page that stay while the server's answers change its content.
pub fn page(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    (generation, tab): (u64, BossTab),
    view: &View,
    rows: &(Vec<Row>, Option<usize>),
    difficulty: bool,
) -> Page {
    use super::super::{cyclopedia_frame, cyclopedia_navigation::Subject};
    let frame = cyclopedia_frame::panel(
        commands,
        skins,
        root,
        generation,
        (Subject::Bosstiary, Some(tab)),
    );
    let content = node(
        commands,
        frame.body,
        sheet::styled(
            "bosstiary.window",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                ..column(0.)
            },
        ),
    );
    let body = commands
        .spawn((
            Window,
            bevy::ui_widgets::ScrollArea,
            super::super::dialog::RememberScroll("bosstiary", tab as u32),
            sheet::styled(
                "bosstiary.content",
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_grow: 1.,
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(content),
        ))
        .id();
    let line = node(
        commands,
        content,
        sheet::styled(
            "bosstiary.notice",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let notice = paragraph(commands, skins, line, "");
    show_notice(commands, notice, String::new());
    let bottom = node(
        commands,
        content,
        sheet::styled(
            "bosstiary.footer",
            Node {
                // Only the list of all bosses has pages and a search.
                display: if tab == BossTab::Catalogue {
                    Display::Flex
                } else {
                    Display::None
                },
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::End,
                ..default()
            },
        ),
    );
    let pager = node(
        commands,
        bottom,
        sheet::styled(
            "bosstiary.pager",
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                width: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    let main = match tab {
        BossTab::Catalogue => {
            gallery::top(commands, skins, body, view);
            gallery::search(commands, skins, bottom, view);
            node(
                commands,
                body,
                sheet::styled(
                    "bosstiary.gallery",
                    Node {
                        width: percent(100.),
                        ..column(0.)
                    },
                ),
            )
        }
        BossTab::Slots => node(
            commands,
            body,
            sheet::styled(
                "bosstiary.slots",
                Node {
                    width: percent(100.),
                    ..column(0.)
                },
            ),
        ),
        BossTab::Encounter => {
            encounter::page(commands, skins, body, generation, view, rows, difficulty)
        }
    };
    Page {
        tab,
        panel: frame.panel,
        notice,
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
            sheet::styled(
                "bosstiary.legend.line",
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    ..row(0.)
                },
            ),
        );
        let marks = node(
            commands,
            line,
            sheet::styled(
                "bosstiary.legend.stars",
                Node {
                    justify_content: JustifyContent::End,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        stars(commands, skins, marks, stage, true);
        label(commands, skins, line, text, ink);
        node(
            commands,
            line,
            sheet::styled(
                "bosstiary.legend.space",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
        );
        letter(commands, skins, line, ("?", ink, hover));
    }
}
