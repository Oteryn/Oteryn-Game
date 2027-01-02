//! The house move-out and house transfer windows: the player's houses and the date as choices.
use super::{guild::status, widgets::Body, *};
use oteryn_client_ui::house::{format_ownership_date, parse_ownership_date};

const WIDTH: f32 = 480.;
/// A day in milliseconds.
const DAY: i64 = 86_400_000;

/// The form field of the due time.
pub(super) const DUE: usize = 1;
/// The selectors of the year, the month and the day.
pub(super) const DATE: [usize; 3] = [1, 2, 3];

fn houses(body: &mut Body) {
    body.width(WIDTH);
    body.label(body.panel, "Your houses and the houses of the last list");
    body.list(body.panel, 0, &[200., 0.], 114.);
    let row = body.row(body.panel);
    body.labelled(row, 0, 300.);
}

pub(super) fn move_out(body: &mut Body) {
    houses(body);
    let row = body.row(body.panel);
    body.label(row, "Date");
    for (slot, width) in DATE.into_iter().zip([70., 51., 51.]) {
        body.choice(row, slot, width);
    }
    body.buttons(row, &[1]);
    body.line(body.panel, 0);
    body.status(body.panel, 1);
    body.footer(&[0, 2]);
}

pub(super) fn transfer(body: &mut Body) {
    houses(body);
    body.line(body.panel, 0);
    body.status(body.panel, 1);
    body.footer(&[0, 1]);
}

/// The player's own houses first, then the rows the Houses window loaded last.
fn known(link: &PlayLink, owned_only: bool) -> Rows {
    let ownership = link.house_ownership_panel();
    let owned = ownership
        .model
        .data()
        .into_iter()
        .flat_map(|data| &data.rows)
        .map(|row| (row.house.clone(), row.name.clone()));
    let panel = link.house_panel().model;
    let listed = panel
        .page
        .rows
        .iter()
        .filter(|row| row.owned || !owned_only)
        .map(|row| (row.house.clone(), row.name.clone()));
    let mut rows: Vec<Row> = Vec::new();
    for (house, name) in owned.chain(listed) {
        if !rows.iter().any(|row| row.id == house) {
            rows.push(Row {
                id: house.clone(),
                value: house.clone(),
                cells: vec![name, house],
                ..default()
            });
        }
    }
    Rows {
        usage: Usage::Fills(0),
        rows,
        ..default()
    }
}

fn clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

/// The numbers `first..=last` as the options of a selector, `start` chosen.
fn numbers(first: usize, last: usize, start: usize) -> Rows {
    Rows {
        usage: Usage::Part,
        rows: (first..=last)
            .map(|number| {
                let text = format!("{number:02}");
                Row {
                    id: text.clone(),
                    value: text.clone(),
                    cells: vec![text],
                    ..default()
                }
            })
            .collect(),
        start: Some(start.saturating_sub(first)),
        ..default()
    }
}

/// The selectors stand on tomorrow: the server wants a full day of notice.
fn date(now: i64) -> [Rows; 3] {
    let part = |ms: i64, range: std::ops::Range<usize>| {
        format_ownership_date(ms)
            .get(range)
            .and_then(|part| part.parse::<usize>().ok())
            .unwrap_or(1)
    };
    let (this_year, tomorrow) = (part(now, 0..4), now + DAY);
    [
        numbers(this_year, this_year + 1, part(tomorrow, 0..4)),
        numbers(1, 12, part(tomorrow, 5..7)),
        numbers(1, 31, part(tomorrow, 8..10)),
    ]
}

/// The end of the chosen day as the form sends it; nothing for a day the month does not have.
pub(super) fn due([year, month, day]: [String; 3]) -> String {
    parse_ownership_date(&format!("{year}-{month}-{day} 23:59:59 UTC"))
        .map(|due| due.to_string())
        .unwrap_or_default()
}

pub(super) fn move_out_content(link: &PlayLink) -> Content {
    let panel = link.house_move_out_panel();
    let mut lists = vec![known(link, true)];
    lists.extend(date(clock()));
    Content {
        lines: vec![
            panel.summary.clone(),
            status(panel.selected, panel.pending, &panel.feedback),
        ],
        lists,
    }
}

pub(super) fn transfer_content(link: &PlayLink) -> Content {
    let panel = link.house_transfer_panel();
    Content {
        lines: vec![
            panel.summary.clone(),
            status(panel.selected, panel.pending, &panel.feedback),
        ],
        lists: vec![known(link, false)],
    }
}
