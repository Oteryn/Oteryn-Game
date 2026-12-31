//! Which carried item each function key equips.
use super::*;
use crate::bevy_shell::game_ui::item_facts;
use oteryn_client_ui::hotkey_equip::panel_text;

pub(super) static WINDOW: Window = Window {
    width: 450.,
    footer: &[],
    model,
    build,
    adjust: None,
};
// Field numbers of the form.
const KEY: usize = 0;
const ITEM: usize = 1;
const DEFINITION: usize = 2;

fn model(link: &PlayLink, _: &FormView, _: &Held) -> Model {
    let panel = link.hotkey_equip_panel();
    let shown: Vec<u32> = panel
        .bindings
        .iter()
        .flatten()
        .map(|item| item.get())
        .chain(panel.items.iter().copied())
        .collect();
    let names = link.item_names(&shown);
    let named = |definition: u32| item_facts::label(&names, definition);
    let keys = panel.bindings.iter().enumerate().map(|(slot, binding)| {
        let number = (slot + 1).to_string();
        let item = binding.map_or_else(|| tr!("Unassigned").into(), |item| named(item.get()));
        Row {
            cells: vec![format!("F{number}: {item}")],
            values: vec![(KEY, number.clone())],
            key: number,
            ..default()
        }
    });
    let items = panel.items.iter().enumerate().map(|(row, definition)| Row {
        key: definition.to_string(),
        values: vec![
            (ITEM, (row + 1).to_string()),
            (DEFINITION, definition.to_string()),
        ],
        picture: Some(PlayLink::definition_appearance(*definition).map_or(
            Picture::Unknown,
            |appearance| Picture::Item {
                appearance,
                count: 1,
            },
        )),
        cells: vec![named(*definition)],
        ..default()
    });
    // The first two lines name the window and the number of the item used last.
    let text = panel_text(&panel);
    let status: Vec<&str> = text.lines().skip(2).collect();
    Model {
        status: status.join("\n"),
        marks: vec![panel.smart],
        lists: vec![keys.collect(), items.collect()],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity) {
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });
    let keys = body.panel(columns, 190., local("Keys", "Klawisze"));
    let rows = |list, icon| Rows {
        list,
        columns: &[0.],
        icon,
    };
    body.list(keys, 198., Cells::Rows(16.), rows(0, 0.));
    let items = body.panel(columns, 0., local("Carried items", "Noszone przedmioty"));
    body.list(items, 198., Cells::Rows(36.), rows(1, 32.));
    let use_key = body.row(page, 5.);
    for action in [0, 1, 2, 4] {
        body.button(use_key, Some(action));
    }
    body.check(page, 3, 0, false);
    body.status(page, 78.);
}
