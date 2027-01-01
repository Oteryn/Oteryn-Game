//! What the server knows of a character and the titles that a character can wear.
use super::super::known::{hex, known_players};
use super::*;
use oteryn_client_runtime::character_info_panel::CharacterTitle;
use oteryn_client_ui::character_info::{Panel, TitleFilter, title_rows};

pub(super) static INFO: Window = Window {
    width: 460.,
    footer: &[],
    model: info,
    build: build_info,
    adjust: None,
};
pub(super) static TITLES: Window = Window {
    width: 460.,
    footer: &[1],
    model: titles,
    build: build_titles,
    adjust: None,
};
/// The form's field for the other player.
const PLAYER: usize = 2;
const COLUMNS: &[f32] = &[0., 90., 90.];
const FILTERS: [TitleFilter; 5] = [
    TitleFilter::All,
    TitleFilter::Earned,
    TitleFilter::Locked,
    TitleFilter::Permanent,
    TitleFilter::Temporary,
];

/// A title with whether it is earned and whether the character wears it.
fn title_row(title: CharacterTitle, earned: bool, worn: bool, value: (usize, String)) -> Row {
    let state = if earned { tr!("Earned") } else { tr!("Locked") };
    let worn_text = if worn {
        local("Selected", "Wybrany")
    } else {
        ""
    };
    Row {
        key: title.id().to_string(),
        values: vec![value],
        cells: vec![title.name().into(), state.into(), worn_text.into()],
        ink: if worn {
            Some(GOLD)
        } else {
            (!earned).then_some(GREY)
        },
        chosen: worn,
        ..default()
    }
}

/// The server's summary as names and values; each title of the character has its own line.
fn facts(summary: &str) -> Vec<Row> {
    let mut cells = Vec::new();
    for line in summary.lines() {
        if let Some(names) = line.strip_prefix("Titles: ") {
            let names = names.split(", ").filter(|name| !name.is_empty());
            cells.extend(names.map(|name| [local("Title", "Tytuł"), name].map(str::to_owned)));
            continue;
        }
        for part in line.split(" | ") {
            let pair = part.split_once(": ").or_else(|| part.rsplit_once(' '));
            let (name, value) = pair.unwrap_or((part, ""));
            cells.push([fact_name(name), value].map(str::to_owned));
        }
    }
    cells
        .into_iter()
        .enumerate()
        .map(|(at, cells)| Row {
            key: at.to_string(),
            cells: cells.into(),
            ..default()
        })
        .collect()
}

fn fact_name(name: &str) -> &str {
    match name {
        "Level" => local("Level", "Poziom"),
        "Experience" => local("Experience", "Doświadczenie"),
        "Achievements" => local("Achievements", "Osiągnięcia"),
        "Appearances" => local("Outfits and mounts", "Stroje i wierzchowce"),
        "Inventory" => local("Carried items", "Noszone przedmioty"),
        "Depot" => local("Items in the depot", "Przedmioty w depozycie"),
        "Stash" => local("Items in the stash", "Przedmioty w skrytce"),
        "Inbox" => local("Items in the inbox", "Przedmioty w poczcie"),
        "Page deaths" => local("Recent deaths", "Ostatnie śmierci"),
        "PvP kills" => local("Recent player kills", "Ostatnio zabici gracze"),
        "Selected" => local("Selected title", "Wybrany tytuł"),
        _ => name,
    }
}

fn answer(panel: &Panel) -> String {
    if panel.pending {
        tr!("Waiting for the server").into()
    } else if !panel.selected && panel.feedback.is_empty() {
        tr!("Unavailable in this session").into()
    } else {
        panel.feedback.clone()
    }
}

fn info(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.character_info_panel();
    let own = panel.own_titles.clone().unwrap_or_default();
    let mut all = CharacterTitle::ALL.to_vec();
    all.sort_by_key(|title| title.name());
    let none = Row {
        key: "0".into(),
        values: vec![(3, "0".into())],
        cells: vec![local("No title", "Bez tytułu").into()],
        ..default()
    };
    let titles = all.into_iter().map(|title| {
        let earned = own.earned.contains(&title);
        let worn = own.selected == Some(title);
        title_row(title, earned, worn, (3, title.id().to_string()))
    });
    let picked = held.value(view, PLAYER).replace('-', "");
    let players: Vec<Row> = known_players(link)
        .into_iter()
        .map(|(player, name)| {
            let player = hex(&player);
            Row {
                chosen: player == picked,
                values: vec![(PLAYER, player.clone())],
                key: player,
                cells: vec![name],
                ..default()
            }
        })
        .collect();
    let note = if players.is_empty() {
        local(
            "Open your guild or your Exiva list to choose a player here",
            "Otwórz swoją gildię albo listę Exiva, aby wybrać tu gracza",
        )
    } else {
        ""
    };
    Model {
        status: answer(&panel),
        texts: vec![note.into()],
        lists: vec![
            facts(&panel.summary),
            std::iter::once(none).chain(titles).collect(),
            players,
        ],
        // A player who left the lists is not asked about any more; the chosen row fills this.
        values: vec![(PLAYER, String::new())],
        ..default()
    }
}

fn build_info(body: &mut Body, page: Entity) {
    let line = body.row(page, 5.);
    body.button(line, Some(0));
    let records = local("Records:", "Wpisy:");
    for (label, field, width) in [
        (local("from", "od"), 0, 60.),
        (local("at most", "najwyżej"), 1, 40.),
    ] {
        if field == 0 {
            body.label(line, records);
        }
        body.label(line, label);
        body.field(line, field, px(width));
    }
    let line = body.row(page, 5.);
    body.label(line, local("Another player:", "Inny gracz:"));
    for action in [1, 2] {
        body.button(line, Some(action));
    }
    let players = Rows {
        list: 2,
        columns: &[0.],
        icon: 0.,
    };
    let players = body.list(page, 62., Cells::Rows(16.), players);
    body.hover(
        players,
        local(
            "Your guild and your Exiva list. The player must allow it in their VIP settings",
            "Twoja gildia i twoja lista Exiva. Gracz musi na to zezwolić w ustawieniach VIP",
        ),
    );
    body.live(page, 0);
    let table = Rows {
        list: 0,
        columns: &[170., 0.],
        icon: 0.,
    };
    body.list(page, 146., Cells::Rows(16.), table);
    body.rule(page);
    let rows = Rows {
        list: 1,
        columns: COLUMNS,
        icon: 0.,
    };
    body.list(page, 114., Cells::Rows(16.), rows);
    let line = body.row(page, 5.);
    for action in [3, 4] {
        body.button(line, Some(action));
    }
    body.status(page, 28.);
}

fn titles(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.character_info_panel();
    let rows: Vec<Row> = (1_usize..)
        .zip(title_rows(&panel))
        // The request names a title by its place in the list the session shows.
        .map(|(at, row)| title_row(row.title, row.earned, row.selected, (2, at.to_string())))
        .collect();
    // The session's text: the title worn now, its answer and one line for each title.
    let lines: Vec<&str> = view.text.lines().collect();
    let answer = lines
        .get(1..lines.len().saturating_sub(rows.len()))
        .unwrap_or_default();
    // The window asks by itself when it opens; until the answer there is nothing to refresh.
    let answer = if panel.pending && panel.own_titles.is_none() {
        tr!("Waiting for the server").into()
    } else {
        answer.join("\n")
    };
    let filter = held.value(view, 1);
    let numbers = (1..=FILTERS.len()).map(|number| number.to_string());
    Model {
        status: answer,
        texts: vec![format!(
            "{}: {}",
            local("Selected title", "Wybrany tytuł"),
            lines.first().unwrap_or(&"")
        )],
        marks: numbers.clone().map(|number| number == filter).collect(),
        choices: numbers.map(|number| (1, number)).collect(),
        lists: vec![rows],
        ..default()
    }
}

fn build_titles(body: &mut Body, page: Entity) {
    body.live(page, 0);
    let line = body.row(page, 5.);
    body.label(line, tr!("Search"));
    body.field(line, 0, px(180.));
    body.button(line, Some(0));
    let line = body.row(page, 12.);
    for (at, filter) in FILTERS.into_iter().enumerate() {
        let name = match filter {
            TitleFilter::All => tr!("All"),
            TitleFilter::Earned => tr!("Earned"),
            TitleFilter::Locked => tr!("Locked"),
            TitleFilter::Permanent => tr!("Permanent"),
            TitleFilter::Temporary => tr!("Temporary"),
        };
        body.check_choice(line, name, at, at, true);
    }
    let rows = Rows {
        list: 0,
        columns: COLUMNS,
        icon: 0.,
    };
    body.list(page, 194., Cells::Rows(16.), rows);
    let line = body.row(page, 5.);
    for action in [3, 4, 2] {
        body.button(line, Some(action));
    }
    body.status(page, 28.);
}

#[cfg(test)]
#[test]
fn the_summary_of_a_character_reads_as_names_and_values() {
    let rows = facts(
        "Level 37 | Experience 120500\r\nPage deaths 2 | PvP kills 0\r\n\
         Titles: Boss Hunter, Midnight Hunter\r\nSelected: None",
    );
    let cells: Vec<String> = rows.iter().map(|row| row.cells.join(" = ")).collect();
    assert_eq!(
        cells,
        [
            "Level = 37",
            "Experience = 120500",
            "Recent deaths = 2",
            "Recent player kills = 0",
            "Title = Boss Hunter",
            "Title = Midnight Hunter",
            "Selected title = None",
        ]
    );
}
