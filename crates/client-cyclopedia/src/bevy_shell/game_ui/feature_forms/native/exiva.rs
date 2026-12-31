//! Who may find the character with Exiva: everyone, or the chosen groups and players.
use super::*;
use oteryn_client_ui::exiva_settings::ExivaPanel;

pub(super) static WINDOW: Window = Window {
    width: 450.,
    footer: &[0],
    model: |link, _, _| model(&link.exiva_panel()),
    build,
    adjust: None,
};
/// The first of the five permission buttons; their order is the order of the server's bits.
const FIRST_MODE: usize = 3;
const EVERYONE: usize = 0;
const PLAYERS: usize = 1;
const GROUPS_ONLY: usize = 5;

fn model(panel: &ExivaPanel) -> Model {
    let status = if !panel.selected {
        tr!("Exiva settings unavailable in this session").into()
    } else if let Some(error) = panel.error.filter(|_| panel.refused.is_empty()) {
        error.into()
    } else if panel.list.is_none() {
        tr!("Loading Exiva permissions…").into()
    } else if panel.pending {
        tr!("Waiting for the server").into()
    } else if !panel.refused.is_empty() {
        refused(panel)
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
                    values: vec![(1, (index + 1).to_string())],
                    cells: vec![name.clone()],
                    ..default()
                })
                .collect(),
        ],
        ..default()
    }
}

/// Which of the names added together the server did not take.
fn refused(panel: &ExivaPanel) -> String {
    format!(
        "{} {}",
        local("The server refused:", "Serwer odrzucił:"),
        panel.refused.join(", ")
    )
}

fn build(body: &mut Body, page: Entity) {
    if body.layout.buttons.len() <= FIRST_MODE {
        body.status(page, 28.);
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
        columns: &[0.],
        icon: 0.,
    };
    let list = body.list(players, 100., Cells::Rows(16.), rows);
    body.commands
        .entity(list)
        .try_insert(Name::new("exiva.players"));
    let edit = body.row(players, 5.);
    let name = body.field(edit, 0, px(150.));
    let mut names = body.commands.entity(name);
    names.entry::<EditableText>().and_modify(|mut text| {
        text.allow_newlines = true;
        text.visible_lines = Some(3.);
    });
    names.entry::<Node>().and_modify(|mut node| {
        node.height = px(56.);
        node.overflow = Overflow::clip();
    });
    body.hover(
        name,
        local(
            "Names of the characters to add, one in each line",
            "Nazwy postaci do dodania, po jednej w wierszu",
        ),
    );
    body.button(edit, Some(1));
    body.button(edit, Some(2));
    body.status(page, 28.);
}
