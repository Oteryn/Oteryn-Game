//! The Encounter page: a boss from the list, the hazard level and the ways into and out of its
//! room. OTClient has no such page.
use super::{
    controls::{found_bosses, picked_boss},
    frame::button,
    *,
};
use crate::bevy_shell::ui::sheet;

/// Draws the list and the buttons, and returns the place of the text.
pub fn page(
    commands: &mut Commands,
    skins: &Skins,
    body: Entity,
    generation: u64,
    view: &View,
    (rows, selected): &(Vec<Row>, Option<usize>),
    difficulty: bool,
) -> Entity {
    let line = node(
        commands,
        body,
        sheet::styled("bosstiary.encounter.columns", row(0.)),
    );
    let left = node(
        commands,
        line,
        sheet::styled("bosstiary.encounter.left", column(0.)),
    );
    let place = node(
        commands,
        left,
        sheet::styled("bosstiary.encounter.list", Node { ..column(0.) }),
    );
    let list = parts::list(
        commands,
        place,
        ListSpec {
            cells: Cells::Rows(20.),
            count: rows.len(),
            selected: *selected,
            remember: None,
        },
    );
    commands
        .entity(list)
        .try_insert(BossList(SLOT_LISTS))
        .observe(fill)
        .observe(picked_boss);
    let field = parts::search(
        commands,
        skins,
        left,
        SearchSpec {
            text: &view.finds[SLOT_LISTS],
            clear: true,
            ..default()
        },
    );
    commands
        .entity(field)
        .try_insert(BossFind(SLOT_LISTS))
        .observe(found_bosses);
    let right = node(
        commands,
        line,
        sheet::styled("bosstiary.encounter.right", column(0.)),
    );
    let buttons = node(
        commands,
        right,
        sheet::styled("bosstiary.encounter.buttons", Node { ..row(0.) }),
    );
    for (text, kind) in [
        (
            caption("Enter boss room", "Wejdź do komnaty"),
            Kind::Request(Intent::Enter),
        ),
        (
            caption("Leave: defeated", "Wyjdź po porażce"),
            Kind::Request(Intent::Defeated),
        ),
        (
            caption("Leave: time out", "Wyjdź po czasie"),
            Kind::Request(Intent::Timeout),
        ),
        (
            caption("Hazard", "Zagrożenie"),
            Kind::Request(Intent::HazardQuery),
        ),
        (
            caption("Lower hazard", "Zmniejsz zagrożenie"),
            Kind::Request(Intent::HazardLower),
        ),
        (
            caption("Raise hazard", "Zwiększ zagrożenie"),
            Kind::Request(Intent::HazardRaise),
        ),
        (
            caption("Boss difficulty", "Trudność bossa"),
            Kind::Difficulty,
        ),
    ] {
        if difficulty || kind != Kind::Difficulty {
            let action = Action { generation, kind };
            button(commands, skins, buttons, (text, 128.), action);
        }
    }
    node(
        commands,
        right,
        sheet::styled("bosstiary.encounter.content", Node { ..column(0.) }),
    )
}

/// One button for every hazard level the server unlocked.
pub(super) fn levels(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    unlocked: u8,
) {
    if unlocked == 0 {
        return;
    }
    label(
        commands,
        skins,
        parent,
        caption("Choose a hazard level:", "Wybierz poziom zagrożenia:"),
        GREY,
    );
    let buttons = node(
        commands,
        parent,
        sheet::styled("bosstiary.encounter.buttons", Node { ..row(0.) }),
    );
    for level in 1..=unlocked {
        let action = Action {
            generation,
            kind: Kind::Hazard(level),
        };
        // Twelve of them fill one line.
        button(commands, skins, buttons, (&level.to_string(), 30.), action);
    }
}

fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    if let Some(row) = state.rows[SLOT_LISTS].0.get(event.index) {
        label(
            &mut commands,
            &skins,
            event.cell,
            shorten(&row.name, 28),
            GREY,
        );
    }
}
