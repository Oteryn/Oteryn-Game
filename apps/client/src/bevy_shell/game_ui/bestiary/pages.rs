//! The grids of categories and creatures with their page buttons.
use super::{
    model::{Grid, GridCell},
    widgets::{GREY, button, card, column, framed, heading, label, node},
    *,
};

/// `BestiaryCategory` and `BestiaryCreature`.
const CARD: Vec2 = Vec2::new(127., 120.);

pub(super) fn grid(commands: &mut Commands, skins: &Skins, body: Entity, grid: &Grid) {
    let area = framed(
        commands,
        skins,
        body,
        Node {
            width: percent(100.),
            flex_wrap: FlexWrap::Wrap,
            align_content: AlignContent::Start,
            flex_grow: 1.,
            min_height: px(0.),
            padding: UiRect::new(px(7.), px(0.), px(4.), px(0.)),
            column_gap: px(5.),
            row_gap: px(5.),
            ..default()
        },
    );
    commands.entity(area).try_insert(Name::new("bestiary.grid"));
    for cell in &grid.cells {
        match cell {
            GridCell::Category {
                name,
                picture,
                counts,
            } => {
                let act = Act::Category(name.clone());
                let card = card(commands, skins, area, CARD, Some(act));
                commands.entity(card).try_insert(Name::new("bestiary.card"));
                heading(commands, skins, card, name);
                portrait(commands, skins, card, picture);
                let (total, known) = counts.map_or_else(
                    || (String::from("?"), String::from("?")),
                    |(total, known)| (total.to_string(), known.to_string()),
                );
                for (caption, value) in [
                    (localized("Total", "Razem"), total),
                    (localized("Known", "Znane"), known),
                ] {
                    heading_line(commands, skins, card, &format!("{caption}: {value}"));
                }
            }
            GridCell::Creature {
                race,
                name,
                picture,
                stage,
            } => {
                let act = stage.is_some().then_some(Act::Creature(*race));
                let card = card(commands, skins, area, CARD, act);
                heading(commands, skins, card, name);
                portrait(commands, skins, card, picture);
                match stage {
                    // `finalized`: the check mark takes the place of the count.
                    Some(3) => {
                        let line = line(commands, card);
                        commands.spawn((
                            Finished,
                            source::checkbox_indicator(skins.checked.clone()),
                            ChildOf(line),
                        ));
                    }
                    Some(stage) => heading_line(commands, skins, card, &format!("{stage} / 3")),
                    None => heading_line(commands, skins, card, "?"),
                }
            }
        }
    }
}

/// The mark of a creature whose three goals are reached.
#[derive(Component)]
pub(super) struct Finished;

fn line(commands: &mut Commands, card: Entity) -> Entity {
    node(
        commands,
        card,
        Node {
            width: percent(100.),
            height: px(13.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            ..default()
        },
    )
}

fn heading_line(commands: &mut Commands, skins: &Skins, card: Entity, value: &str) {
    let line = line(commands, card);
    label(commands, skins, line, value, GREY);
}

fn portrait(commands: &mut Commands, skins: &Skins, card: Entity, picture: &Picture) {
    let place = framed(
        commands,
        skins,
        card,
        Node {
            align_self: AlignSelf::Center,
            margin: UiRect::vertical(px(4.)).with_top(px(3.)),
            ..column(0.)
        },
    );
    parts::picture(commands, skins, place, picture, 64.);
}

/// Back, the arrows and "n / m".
pub(super) fn pager(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (page, pages): (usize, usize),
    back: bool,
) {
    let act = Act::Back;
    let id = button(commands, skins, parent, ("<<", 20.), act, !back);
    commands
        .entity(id)
        .try_insert(HoverText(localized("Back", "Wstecz").into()));
    node(
        commands,
        parent,
        Node {
            width: px(10.),
            ..default()
        },
    );
    let turn = |forward| Act::Page { forward };
    button(commands, skins, parent, ("<", 20.), turn(false), page == 0);
    let place = node(
        commands,
        parent,
        Node {
            width: px(50.),
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    let value = format!("{} / {pages}", page + 1);
    label(commands, skins, place, value, GREY);
    let last = page + 1 >= pages;
    button(commands, skins, parent, (">", 20.), turn(true), last);
}
