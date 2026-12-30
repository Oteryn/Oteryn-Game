//! Who may find the character with Exiva: everyone, or the chosen groups and players.
use super::*;
use oteryn_client_ui::exiva_settings::ExivaPanel;

pub(super) const WIDTH: f32 = 450.;
pub(super) const FOOTER: &[usize] = &[0];
/// The first of the five permission buttons; their order is the order of the server's bits.
const FIRST_MODE: usize = 3;
const EVERYONE: usize = 0;
const PLAYERS: usize = 1;
const GROUPS_ONLY: usize = 5;

pub(super) fn model(panel: &ExivaPanel) -> Model {
    let status = if !panel.selected {
        tr!("Exiva settings unavailable in this session").into()
    } else if let Some(error) = panel.error {
        error.into()
    } else if panel.list.is_none() {
        tr!("Loading Exiva permissions…").into()
    } else if panel.pending {
        tr!("Waiting for the server").into()
    } else {
        String::new()
    };
    let Some(list) = &panel.list else {
        return Model {
            status,
            ..default()
        };
    };
    let mut marks: Vec<bool> = (0..5).map(|bit| list.modes & (1 << bit) != 0).collect();
    marks.push(!marks[EVERYONE]);
    Model {
        status,
        texts: vec![format!(
            "{} ({}/100):",
            local("Characters on the list", "Postacie na liście"),
            list.players.len()
        )],
        marks,
        lists: vec![
            list.players
                .iter()
                .enumerate()
                .map(|(index, (_, name))| Row {
                    key: name.clone(),
                    value: (index + 1).to_string(),
                    cells: vec![name.clone()],
                    ..default()
                })
                .collect(),
        ],
        ..default()
    }
}

pub(super) fn build(body: &mut Body, page: Entity) {
    if body.layout.buttons.len() <= FIRST_MODE {
        return;
    }
    body.check(page, FIRST_MODE, EVERYONE, true);
    body.echo(
        page,
        local(
            "Allow only these groups and characters:",
            "Zezwól tylko tym grupom i postaciom:",
        ),
        FIRST_MODE,
        GROUPS_ONLY,
    );
    let groups = body.column(page, 0., 17.);
    for mode in [2, 3, 4, PLAYERS] {
        body.check(groups, FIRST_MODE + mode, mode, false);
    }
    let players = body.column(groups, 0., 17.);
    body.live(players, 0);
    let rows = Rows {
        list: 0,
        field: 1,
        columns: &[0.],
        icon: 0.,
    };
    let list = body.list(players, 100., Cells::Rows(16.), rows);
    body.commands
        .entity(list)
        .try_insert(Name::new("exiva.players"));
    let edit = body.row(players, 5.);
    let name = body.field(edit, 0, px(150.));
    body.hover(
        name,
        local("Name of the character to add", "Nazwa postaci do dodania"),
    );
    body.button(edit, Some(1));
    body.button(edit, Some(2));
}
