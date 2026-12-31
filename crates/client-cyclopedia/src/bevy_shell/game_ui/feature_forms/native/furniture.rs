//! The furniture of the house by page: what can be wrapped or placed, and what can be turned.
use super::*;
use oteryn_client_runtime::raw_feature::house_wrap::Action;
use oteryn_client_ui::{house_furniture_rotation, house_furniture_wrap};

pub(super) static WRAP: Window = Window {
    width: 400.,
    footer: &[0, 3],
    model: |link, _, _| wrap(&link.house_furniture_panel()),
    build: |body, page| build(body, page, &[0., 90.]),
    adjust: None,
};
pub(super) static ROTATE: Window = Window {
    width: 400.,
    footer: &[0, 3],
    model: |link, _, _| rotate(&link.house_rotation_panel()),
    build: |body, page| build(body, page, &[0.]),
    adjust: None,
};

/// The answer below the list: what the client waits for, or what the session last said.
fn status(pending: bool, selected: bool, feedback: &str) -> String {
    if pending {
        tr!("Waiting for the server").into()
    } else if selected {
        feedback.into()
    } else {
        tr!("Unavailable in this session").into()
    }
}

fn wrap(panel: &house_furniture_wrap::Panel) -> Model {
    let mut status = status(panel.pending, panel.selected, &panel.feedback);
    let Some(catalogue) = &panel.catalogue else {
        return Model {
            status,
            lists: vec![Vec::new()],
            ..default()
        };
    };
    let mut rows = Vec::new();
    for (index, entry) in catalogue.entries.iter().enumerate() {
        let clicked = panel.clicked.is_some() && panel.handles.get(index) == Some(&panel.clicked);
        // The window of a clicked item is about that item alone.
        if panel.clicked.is_some() && !clicked {
            continue;
        }
        let number = (index + 1).to_string();
        let action = match entry.action {
            Action::Wrap => tr!("Wrap"),
            Action::Unwrap => tr!("Place"),
        };
        let item = format!("{:02x?}", entry.item);
        // The session's review names the item by its identifier; the player knows the name.
        if !panel.pending && status.contains(&item) {
            status = format!(
                "{action}: {}. {}",
                entry.name,
                local(
                    "Press Wrap / place again to confirm.",
                    "Naciśnij jeszcze raz Zapakuj / ustaw, aby potwierdzić."
                )
            );
        }
        rows.push(Row {
            key: item,
            chosen: clicked || panel.choice == number,
            values: vec![(0, number)],
            cells: vec![entry.name.clone(), action.into()],
            ..default()
        });
    }
    if catalogue.entries.is_empty() {
        status = format!("{}{status}", tr!("No furniture to wrap or place\r\n"));
    }
    let [x, y, floor] = catalogue.position;
    Model {
        status,
        texts: vec![
            lfmt!(
                "Page {}. Placement: {}, {}, floor {}\r\n",
                catalogue.page + 1,
                x,
                y,
                floor
            )
            .trim_end()
            .into(),
        ],
        lists: vec![rows],
        ..default()
    }
}

fn rotate(panel: &house_furniture_rotation::Panel) -> Model {
    let mut status = status(panel.pending, panel.selected, &panel.feedback);
    let Some(catalogue) = &panel.catalogue else {
        return Model {
            status,
            lists: vec![Vec::new()],
            ..default()
        };
    };
    let rows: Vec<Row> = catalogue
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let number = (index + 1).to_string();
            Row {
                key: format!("{}.{number}", catalogue.page),
                chosen: panel.choice == number,
                values: vec![(0, number)],
                cells: vec![entry.label.clone()],
                ..default()
            }
        })
        .collect();
    if rows.is_empty() {
        status = format!("{}{status}", tr!("No nearby furniture to rotate\r\n"));
    }
    Model {
        status,
        texts: vec![
            lfmt!("Page {}\r\n", catalogue.page + 1)
                .trim_end()
                .to_owned(),
        ],
        lists: vec![rows],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity, columns: &'static [f32]) {
    let rows = Rows {
        list: 0,
        columns,
        icon: 0.,
    };
    body.list(page, 200., Cells::Rows(18.), rows);
    let pages = body.row(page, 5.);
    body.button(pages, Some(1));
    body.button(pages, Some(2));
    body.live(pages, 0);
    body.status(page, 56.);
}
