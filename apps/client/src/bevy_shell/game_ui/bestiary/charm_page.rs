//! The Charms page (`charms1410.otui`, charms.lua).
use super::{
    model::{CharmTile, Charms, Chosen, shorten, thousands},
    widgets::{GREY, RED, button, card, column, framed, heading, label, node, paragraph, row},
    *,
};
use bevy::ui_widgets::ScrollArea;
use parts::{Cells, FillCell, ListSpec, SearchSpec};

/// The number of stages of a charm; the last cannot be raised.
const LAST_STAGE: u8 = 3;
/// The edge of a charm's icon by its stage.
const EDGES: [Color; 4] = [
    Color::srgb_u8(20, 20, 20),
    Color::srgb_u8(176, 116, 62),
    Color::srgb_u8(190, 190, 198),
    Color::srgb_u8(226, 184, 62),
];

pub(super) fn page(
    commands: &mut Commands,
    skins: &Skins,
    body: Entity,
    charms: &Charms,
    (view, targets, picked): (&View, usize, Option<usize>),
) -> Entity {
    let top = node(commands, body, row(5.));
    let info = framed(
        commands,
        skins,
        top,
        Node {
            width: px(551.),
            height: px(122.),
            padding: px(4.).all(),
            ..column(3.)
        },
    );
    let chosen = charms.chosen.as_ref();
    let name = chosen.map_or("", |chosen| chosen.name.as_str());
    heading(commands, skins, info, name);
    let line = node(commands, info, row(5.));
    let text = node(
        commands,
        line,
        Node {
            width: px(165.),
            height: px(92.),
            overflow: Overflow::scroll_y(),
            ..column(0.)
        },
    );
    commands
        .entity(text)
        .try_insert((ScrollArea, Pickable::default()));
    let description = chosen.map_or("", |chosen| chosen.description.as_str());
    paragraph(commands, skins, text, description);
    if let Some(chosen) = chosen
        && chosen.stage > 0
        && !chosen.active
    {
        let word = localized("Not active", "Nieaktywny");
        label(commands, skins, text, word, RED);
    }
    icon(
        commands,
        skins,
        line,
        name,
        chosen.map_or(0, |chosen| chosen.stage),
    );
    unlocking(commands, skins, line, charms);
    let field = creatures(commands, skins, line, chosen, (view, targets, picked));
    selection(commands, skins, line, charms);
    reset(commands, skins, top, charms);
    kinds(commands, skins, body, charms.minor);
    tiles(commands, skins, body, charms);
    field
}

/// The client has no charm pictures, so the first letters of the name stand in the frame.
fn icon(commands: &mut Commands, skins: &Skins, parent: Entity, name: &str, stage: u8) {
    let edge = EDGES.get(usize::from(stage)).copied().unwrap_or(EDGES[3]);
    let place = framed(
        commands,
        skins,
        parent,
        Node {
            width: px(46.),
            height: px(46.),
            border: px(2.).all(),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            ..default()
        },
    );
    commands.entity(place).try_insert(BorderColor::all(edge));
    let letters: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(3)
        .collect();
    let ink = if stage == 0 {
        Color::srgb_u8(100, 100, 100)
    } else {
        GREY
    };
    label(commands, skins, place, letters, ink);
}

/// A price in a sunken field.
fn price(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: Option<u64>,
    ink: Color,
    hover: &str,
) {
    let place = framed(
        commands,
        skins,
        parent,
        Node {
            width: percent(100.),
            height: px(20.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            ..default()
        },
    );
    commands
        .entity(place)
        .try_insert((HoverText(hover.into()), Pickable::default()));
    let value = value.map_or_else(|| "?".into(), thousands);
    label(commands, skins, place, value, ink);
}

fn currency(minor: bool) -> &'static str {
    if minor {
        localized("Minor Charm Echoes", "Echa pomniejszych amuletów")
    } else {
        localized("Charm Points", "Punkty amuletów")
    }
}

fn gold() -> &'static str {
    localized("Gold", "Złoto")
}

fn unlocking(commands: &mut Commands, skins: &Skins, line: Entity, charms: &Charms) {
    let place = node(
        commands,
        line,
        Node {
            width: px(92.),
            ..column(3.)
        },
    );
    let chosen = charms.chosen.as_ref();
    let stage = chosen.map_or(0, |chosen| chosen.stage);
    let caption = match stage {
        0 => localized("Unlock", "Odblokuj"),
        1..LAST_STAGE => localized("Upgrade", "Ulepsz"),
        _ => localized("Fully Unlocked", "W pełni odblokowany"),
    };
    let affordable = chosen.is_some_and(|chosen| chosen.affordable);
    let full = stage >= LAST_STAGE;
    button(
        commands,
        skins,
        place,
        (caption, 92.),
        Act::Ask(Question::Unlock),
        charms.busy || full || !affordable,
    );
    let cost = chosen.map(|chosen| if full { 0 } else { u64::from(chosen.price) });
    let ink = if full || affordable { GREY } else { RED };
    price(commands, skins, place, cost, ink, currency(charms.minor));
    let clear = chosen.and_then(|chosen| chosen.clear);
    let assigned = chosen.is_some_and(|chosen| chosen.assigned.is_some());
    button(
        commands,
        skins,
        place,
        (localized("Clear Charm", "Usuń amulet"), 92.),
        Act::Ask(Question::Clear),
        charms.busy || !assigned || clear.is_none(),
    );
    price(commands, skins, place, clear, GREY, gold());
}

fn creatures(
    commands: &mut Commands,
    skins: &Skins,
    line: Entity,
    chosen: Option<&Chosen>,
    (view, targets, picked): (&View, usize, Option<usize>),
) -> Entity {
    let place = node(
        commands,
        line,
        Node {
            width: px(140.),
            height: px(93.),
            ..column(5.)
        },
    );
    let spec = SearchSpec {
        text: &view.filter,
        ..default()
    };
    let field = parts::search(commands, skins, place, spec);
    commands
        .entity(field)
        .try_insert(TargetSearch)
        .observe(typed_target);
    let area = framed(
        commands,
        skins,
        place,
        Node {
            width: percent(100.),
            height: px(68.),
            padding: px(1.).all(),
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.,
            ..default()
        },
    );
    if let Some((name, _)) = chosen.and_then(|chosen| chosen.assigned.as_ref()) {
        // `creatureWidget:setEnabled(false)`: the creature that has the charm already.
        let ink = Color::srgb_u8(112, 112, 112);
        label(commands, skins, area, shorten(name, 19), ink);
    } else {
        let list = parts::list(
            commands,
            area,
            ListSpec {
                cells: Cells::Rows(15.),
                count: targets,
                selected: picked,
                remember: Some(("bestiary_targets", 0)),
            },
        );
        commands
            .entity(list)
            .try_insert(TargetList)
            .observe(fill_target)
            .observe(picked_target);
    }
    field
}

fn fill_target(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    if let Some((_, name)) = state.targets.get(event.index) {
        label(&mut commands, &skins, event.cell, shorten(name, 19), GREY);
    }
}

fn selection(commands: &mut Commands, skins: &Skins, line: Entity, charms: &Charms) {
    let chosen = charms.chosen.as_ref();
    let place = node(
        commands,
        line,
        Node {
            width: px(80.),
            ..column(5.)
        },
    );
    let ready = chosen.is_some_and(|chosen| {
        chosen.stage > 0 && chosen.assigned.is_none() && chosen.picked.is_some()
    });
    button(
        commands,
        skins,
        place,
        (localized("Select Creature", "Wybierz"), 80.),
        Act::Ask(Question::Assign),
        charms.busy || !ready,
    );
    let frame = framed(
        commands,
        skins,
        place,
        Node {
            width: percent(100.),
            height: px(68.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.,
            ..default()
        },
    );
    let Some(chosen) = chosen else {
        return;
    };
    if let Some((_, picture)) = &chosen.assigned {
        parts::picture(commands, skins, frame, picture, 64.);
    } else if let Some(picture) = &chosen.picked {
        parts::picture(commands, skins, frame, picture, 64.);
        // `sprite:setOpacity(0.5)`: only picked, not given the charm yet.
        let cover = Node {
            position_type: PositionType::Absolute,
            width: percent(100.),
            height: percent(100.),
            ..default()
        };
        parts::mark(commands, frame, cover, Color::srgba_u8(50, 50, 50, 128));
    }
}

fn reset(commands: &mut Commands, skins: &Skins, top: Entity, charms: &Charms) {
    let place = framed(
        commands,
        skins,
        top,
        Node {
            width: px(112.),
            height: px(122.),
            padding: px(5.).all(),
            justify_content: JustifyContent::Center,
            ..column(4.)
        },
    );
    button(
        commands,
        skins,
        place,
        (localized("Reset all charms", "Zresetuj amulety"), 100.),
        Act::Ask(Question::ResetAll),
        charms.busy || !charms.reset_possible || charms.reset.is_none(),
    );
    price(commands, skins, place, charms.reset, GREY, gold());
    for (minor, value) in [(false, charms.points), (true, charms.echoes)] {
        let line = node(
            commands,
            place,
            Node {
                justify_content: JustifyContent::SpaceBetween,
                ..row(4.)
            },
        );
        commands
            .entity(line)
            .try_insert((HoverText(currency(minor).into()), Pickable::default()));
        let name = if minor {
            localized("Echoes:", "Echa:")
        } else {
            localized("Points:", "Punkty:")
        };
        label(commands, skins, line, name, GREY);
        label(commands, skins, line, thousands(value.into()), GREY);
    }
    if let (used, Some(limit)) = charms.slots {
        let name = localized("Assigned:", "Przypisane:");
        let value = format!("{name} {used} / {limit}");
        label(commands, skins, place, value, GREY);
    }
}

fn kinds(commands: &mut Commands, skins: &Skins, body: Entity, minor: bool) {
    let line = node(commands, body, row(2.));
    for (kind, caption) in [
        (false, localized("Major Charms", "Większe amulety")),
        (true, localized("Minor Charms", "Pomniejsze amulety")),
    ] {
        let act = Act::Kind { minor: kind };
        let id = button(commands, skins, line, (caption, 322.), act, false);
        if kind == minor {
            // The checked button of the pair looks pressed.
            commands.entity(id).try_insert(bevy::ui::Checked);
        }
    }
}

fn tiles(commands: &mut Commands, skins: &Skins, body: Entity, charms: &Charms) {
    let area = framed(
        commands,
        skins,
        body,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_shrink: 1.,
            min_height: px(0.),
            padding: px(1.).all(),
            ..default()
        },
    );
    let list = node(
        commands,
        area,
        Node {
            flex_grow: 1.,
            flex_wrap: FlexWrap::Wrap,
            align_content: AlignContent::Start,
            min_width: px(0.),
            overflow: Overflow::scroll_y(),
            column_gap: px(2.),
            row_gap: px(2.),
            ..default()
        },
    );
    commands.entity(list).try_insert((
        ScrollArea,
        Pickable::default(),
        super::super::install::RememberScroll("bestiary_charms", u32::from(charms.minor)),
    ));
    parts::scrollbar(commands, area, list);
    let chosen = charms.chosen.as_ref().map(|chosen| chosen.index);
    for (index, tile) in charms.tiles.iter().enumerate() {
        charm(commands, skins, list, tile, chosen == Some(index));
    }
}

fn charm(commands: &mut Commands, skins: &Skins, list: Entity, tile: &CharmTile, selected: bool) {
    let act = Some(Act::Charm(tile.id));
    let card = card(commands, skins, list, Vec2::new(158., 100.), act);
    heading(commands, skins, card, &tile.name);
    let line = node(
        commands,
        card,
        Node {
            width: percent(100.),
            height: px(70.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::new(px(12.), px(5.), px(0.), px(0.)),
            ..default()
        },
    );
    icon(commands, skins, line, &tile.name, tile.stage);
    let place = framed(
        commands,
        skins,
        line,
        Node {
            width: px(66.),
            height: px(66.),
            padding: px(1.).all(),
            flex_shrink: 0.,
            ..default()
        },
    );
    if let Some(picture) = &tile.creature {
        parts::picture(commands, skins, place, picture, 64.);
    }
    if selected {
        commands.spawn((
            ShownCharm,
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: percent(100.),
                height: percent(100.),
                border: px(2.).all(),
                ..default()
            },
            BorderColor::all(Color::WHITE),
            Pickable::IGNORE,
            ChildOf(card),
        ));
    }
}
/// The white edge of the chosen charm.
#[derive(Component)]
pub(super) struct ShownCharm;

/// What a charm action asks before it is sent, with the price the player sees on the page.
pub(super) fn question(state: &State, question: Question) -> Option<(Order, &'static str, String)> {
    let Some(model::Model::Charms(charms)) = &state.model else {
        return None;
    };
    if charms.busy || state.due.is_some() {
        return None;
    }
    let chosen = charms.chosen.as_ref()?;
    let name = &chosen.name;
    let order = Order {
        question,
        charm: chosen.id,
        creature: state.view.creature,
    };
    let (title, message) = match question {
        Question::Unlock => {
            let price = thousands(chosen.price.into());
            let currency = currency(charms.minor);
            (
                localized(
                    "Confirm Unlocking of Charm",
                    "Potwierdź odblokowanie amuletu",
                ),
                match (chosen.stage > 0, pl()) {
                    (false, false) => format!(
                        "Do you want to unlock the Charm {name}? This will cost you {price} {currency}?"
                    ),
                    (true, false) => format!(
                        "Do you want to upgrade the Charm {name}? This will cost you {price} {currency}?"
                    ),
                    (false, true) => {
                        format!("Czy odblokować amulet {name}? Koszt: {price} ({currency}).")
                    }
                    (true, true) => {
                        format!("Czy ulepszyć amulet {name}? Koszt: {price} ({currency}).")
                    }
                },
            )
        }
        Question::Assign => {
            order.creature?;
            (
                localized("Confirm Selected Charm", "Potwierdź wybór amuletu"),
                if pl() {
                    format!("Czy użyć amuletu {name} dla tego stworzenia?")
                } else {
                    format!("Do you want to use the Charm {name} for this creature?")
                },
            )
        }
        Question::Clear => {
            let price = thousands(chosen.clear?);
            (
                localized("Confirm Charm Removal", "Potwierdź usunięcie amuletu"),
                if pl() {
                    format!("Czy usunąć amulet {name} z tego stworzenia? Koszt: {price} złota.")
                } else {
                    format!(
                        "Do you want to remove the Charm {name} from this creature? \
                         This will cost you {price} gold pieces."
                    )
                },
            )
        }
        Question::ResetAll => {
            let price = thousands(charms.reset?);
            (
                localized("Confirm Reset of Charms", "Potwierdź reset amuletów"),
                if pl() {
                    format!("Czy zresetować wszystkie amulety? Koszt: {price} złota.")
                } else {
                    format!("Do you want to reset all Charms? This will cost you {price} gold?")
                },
            )
        }
    };
    Some((order, title, message))
}

fn pl() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
