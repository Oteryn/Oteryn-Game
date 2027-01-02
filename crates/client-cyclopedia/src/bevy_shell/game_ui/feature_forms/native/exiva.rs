//! Who may find the character with Exiva: everyone, or the chosen groups and players.
use super::super::known::known_guilds;
use super::*;
use oteryn_client_ui::exiva_settings::{ExivaPanel, PlayerList};

pub(super) static WINDOW: Window = Window {
    width: 450.,
    footer: &[0, APPLY],
    model,
    build,
    adjust: None,
};
// The form's buttons that need the list, and its fields.
const APPLY: usize = 3;
const ALLOW_GUILD: usize = 4;
const REMOVE_GUILD: usize = 5;
const MODES: usize = 2;
const GUILD: usize = 3;
const GUILD_LIST: usize = 4;
const EVERYONE: usize = 0;
const GROUPS_ONLY: usize = 5;
const GUILDS_ALLOWED: usize = 6;

fn model(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = &link.exiva_panel();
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
    } else if panel.saved {
        tr!("Changes saved").into()
    } else {
        String::new()
    };
    let Some(list) = &panel.list else {
        return Model {
            status,
            ..default()
        };
    };
    let modes = held.value(view, MODES).parse().unwrap_or(list.modes);
    let mut marks: Vec<bool> = (0..5).map(|bit| modes & (1 << bit) != 0).collect();
    marks.push(!marks[EVERYONE]);
    // Each group is switched by its own row; one of the first two rows is always on.
    let mut choices: Vec<(usize, String)> = (0..5)
        .map(|bit| (MODES, (modes ^ (1 << bit)).to_string()))
        .collect();
    choices[EVERYONE].1 = (modes | 1).to_string();
    choices.push((MODES, (modes & !1).to_string()));
    let allowed = panel.guild_list.as_ref();
    let guild_mode = held
        .value(view, GUILD_LIST)
        .parse()
        .unwrap_or_else(|_| allowed.map_or(0, |list| list.modes));
    marks.push(guild_mode == 1);
    choices.push((GUILD_LIST, (guild_mode ^ 1).to_string()));
    let guilds = guild_rows(link, allowed);
    let note = match allowed {
        Some(list) => format!(
            "{} ({}/200):",
            local("Guilds on the list", "Gildie na liście"),
            list.players.len()
        ),
        None => tr!("The server does not tell which guilds you have allowed").into(),
    };
    let saved = modes == list.modes && allowed.is_none_or(|list| list.modes == guild_mode);
    Model {
        status,
        texts: vec![
            format!(
                "{} ({}/200):",
                local("Characters on the list", "Postacie na liście"),
                list.players.len()
            ),
            note,
            if saved {
                String::new()
            } else {
                tr!("Press Apply to save the marked permissions").into()
            },
        ],
        marks,
        choices,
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
            guilds,
        ],
        ..default()
    }
}

/// The guilds on the list and after them the others that the player knows.
fn guild_rows(link: &PlayLink, allowed: Option<&PlayerList>) -> Vec<Row> {
    let row = |name: String, listed: bool| Row {
        key: name.clone(),
        values: vec![(GUILD, name.clone())],
        cells: vec![
            name,
            if listed {
                local("on the list", "na liście").into()
            } else {
                String::new()
            },
        ],
        ..default()
    };
    let listed = allowed.map_or(&[][..], |list| &list.players);
    let others = known_guilds(link)
        .into_iter()
        .filter(|(guild, _)| !listed.iter().any(|(id, _)| id == guild));
    listed
        .iter()
        .map(|(_, name)| row(name.clone(), true))
        .chain(others.map(|(_, name)| row(name, false)))
        .collect()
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
    if body.layout.buttons.len() <= APPLY {
        body.status(page, 28.);
        return;
    }
    let everyone = tr!("Allow everyone");
    body.check_choice(page, everyone, EVERYONE, EVERYONE, true);
    let only = local(
        "Allow only these groups and characters:",
        "Zezwól tylko tym grupom i postaciom:",
    );
    body.check_choice(page, only, GROUPS_ONLY, GROUPS_ONLY, true);
    let groups = body.column(page, 0., 17.);
    for (mode, label) in [
        (2, tr!("Allow own guild")),
        (3, tr!("Allow own party")),
        (4, tr!("Allow VIP list")),
        (1, tr!("Allow player list")),
    ] {
        body.check_choice(groups, label, mode, mode, false);
    }
    let players = body.column(groups, 0., 17.);
    body.live(players, 0);
    let rows = Rows {
        list: 0,
        columns: &[0.],
        icon: 0.,
    };
    let list = body.list(players, 82., Cells::Rows(16.), rows);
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
    let guilds = local("Allow guild list", "Zezwól gildiom z listy");
    body.check_choice(groups, guilds, GUILDS_ALLOWED, GUILDS_ALLOWED, false);
    body.live(groups, 1);
    let rows = Rows {
        list: 1,
        columns: &[0., 90.],
        icon: 0.,
    };
    body.list(groups, 50., Cells::Rows(16.), rows);
    let edit = body.row(groups, 5.);
    let name = body.field(edit, GUILD, px(150.));
    body.hover(
        name,
        local(
            "Name of a guild; or choose one from the list",
            "Nazwa gildii; możesz też wybrać ją z listy",
        ),
    );
    body.button(edit, Some(ALLOW_GUILD));
    body.button(edit, Some(REMOVE_GUILD));
    body.live(page, 2);
    body.status(page, 28.);
}
