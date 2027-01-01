//! The windows of the hirelings: the management of the owned ones and the banker service.
use super::{widgets::Body, *};
use oteryn_client_ui::{hireling, hireling_management as management, store};

/// The lists of the management window.
pub(super) const HIRELINGS: usize = 0;
const OUTFITS: usize = 1;
/// One palette for each part of the outfit.
const PALETTES: [usize; 4] = [2, 3, 4, 5];
/// The form fields: the row of the hireling, the row of its outfit, four colours and the name.
const HIRELING: usize = 0;
const OUTFIT: usize = 1;
const NAME: usize = 6;
/// The button that makes the chosen hireling the one of every other button.
pub(super) const SELECT: usize = 0;

/// The colours an outfit can have; their number stands in for a palette not loaded yet.
const COLOURS: usize = 133;
const SWATCH: Vec2 = Vec2::new(24., 16.);

pub(super) fn management(body: &mut Body) {
    body.width(580.);
    let [left, middle, right] = body.columns([5., 3., 2.]);
    body.label(left, "Hirelings");
    body.list(left, HIRELINGS, &[110., 0.], 98.);
    body.label(middle, "Outfits");
    body.list(middle, OUTFITS, &[0.], 98.);
    body.line(right, 0);
    body.portrait(right);
    let row = body.row(body.panel);
    body.buttons(row, &[SELECT, 13]);
    let parts = body.columns([1.; 4]);
    for ((part, slot), label) in parts.into_iter().zip(PALETTES).zip([
        "Head colour",
        "Body colour",
        "Legs colour",
        "Feet colour",
    ]) {
        body.label(part, label);
        body.tiles(part, slot, SWATCH, 84.);
    }
    let row = body.row(body.panel);
    body.buttons(row, &[1, 2]);
    body.rule();
    let row = body.row(body.panel);
    body.labelled(row, NAME, 160.);
    body.buttons(row, &[5, 6]);
    let row = body.row(body.panel);
    body.buttons(row, &[7, 8, 9, 10]);
    body.line(body.panel, 3);
    body.log(body.panel, 1, 96.);
    let row = body.row(body.panel);
    body.buttons(row, &[4, 11]);
    body.status(body.panel, 2);
    body.footer(&[12, 3]);
}

/// The number of a form row for the row at this place.
fn number(index: usize) -> String {
    (index + 1).to_string()
}

fn sex(entry: &management::wire::Entry) -> &'static str {
    if entry.sex == 2 {
        tr!("Female")
    } else {
        tr!("Male")
    }
}

/// The services this hireling already has.
fn jobs(entry: &management::wire::Entry) -> String {
    let names = [tr!("Banker"), tr!("Cook"), tr!("Steward"), tr!("Trader")];
    let jobs: Vec<&str> = names
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| entry.skills & (1 << bit) != 0)
        .map(|(_, name)| name)
        .collect();
    let jobs = jobs.join(", ");
    lfmt!(
        "Jobs: {}",
        if jobs.is_empty() { tr!("None") } else { &jobs }
    )
}

/// What the Store asks for the configurations and what became of the last purchase.
fn prices(panel: &store::StorePanel) -> String {
    let offers = panel
        .catalogue
        .iter()
        .filter(|_| panel.catalogue_category == "houses.hirelings")
        .flat_map(|page| &page.offers)
        .map(|offer| format!("{}: {} {}", offer.title, offer.price, offer.currency));
    let result = panel
        .purchase
        .iter()
        .map(|result| store::purchase_notice(result.code).to_owned());
    let lines: Vec<String> = offers.chain(result).chain(panel.feedback.clone()).collect();
    lines.join("\n")
}

/// The colours of the client's palette, the one of the hireling chosen.
fn colours(palette: Option<&[[u8; 3]]>, field: usize, current: Option<u8>) -> Rows {
    let count = palette.map_or(COLOURS, <[_]>::len);
    Rows {
        usage: Usage::Value(field),
        rows: (0..count)
            .map(|index| {
                let colour = palette.and_then(|palette| palette.get(index)).copied();
                Row {
                    id: index.to_string(),
                    value: index.to_string(),
                    cells: match colour {
                        Some(_) => Vec::new(),
                        None => vec![index.to_string()],
                    },
                    colour,
                    ..default()
                }
            })
            .collect(),
        start: current.map(usize::from),
        ..default()
    }
}

pub(super) fn management_content(link: &PlayLink) -> Content {
    let panel = link.hireling_management_panel();
    let at = panel
        .entries
        .iter()
        .position(|entry| Some(entry.hireling) == panel.identity);
    let own = at.and_then(|at| panel.entries.get(at));
    let hirelings = panel.entries.iter().enumerate().map(|(index, entry)| Row {
        id: guild::hex(&entry.hireling),
        value: number(index),
        cells: vec![
            entry.name.clone(),
            entry.position.map_or_else(
                || tr!("In lamp").into(),
                |(x, y, z)| lfmt!("Placed at {x}, {y}, {z}", x = x, y = y, z = z),
            ),
        ],
        ..default()
    });
    let outfits = own.map(management::outfits).unwrap_or_default();
    let worn = own.and_then(|own| outfits.iter().position(|(_, look)| *look == own.look_type));
    let mut lists = vec![
        Rows {
            usage: Usage::Value(HIRELING),
            rows: hirelings.collect(),
            start: at,
            ..default()
        },
        Rows {
            usage: Usage::Value(OUTFIT),
            rows: outfits
                .iter()
                .enumerate()
                .map(|(index, (name, look))| Row {
                    id: look.to_string(),
                    value: number(index),
                    cells: vec![(*name).to_owned()],
                    ..default()
                })
                .collect(),
            start: worn,
            ..default()
        },
    ];
    let catalogue = link.appearance_panel().catalogue;
    let palette = catalogue
        .as_ref()
        .map(|catalogue| catalogue.palette.as_slice())
        .filter(|palette| !palette.is_empty());
    for (part, slot) in PALETTES.into_iter().enumerate() {
        let current = own.and_then(|own| own.colors.get(part)).copied();
        lists.push(colours(palette, slot, current));
    }
    let store = prices(&link.store_panel());
    let feedback = if panel.pending.is_some() {
        tr!("Waiting for the server")
    } else {
        panel.feedback.map(tr).unwrap_or_default()
    };
    Content {
        lines: vec![
            own.map(|own| sex(own).to_owned()).unwrap_or_default(),
            match link.hireling_review() {
                Some(review) => format!("{review}\n{}\n\n{store}", tr!("Press Confirm to buy.")),
                None => store,
            },
            feedback.into(),
            own.map(jobs).unwrap_or_default(),
        ],
        lists,
    }
}

pub(super) fn banker(body: &mut Body) {
    body.width(350.);
    body.line(body.panel, 0);
    // The buttons depend on what the session allows and stand in the form's order.
    let actions: Vec<usize> = (0..body.layout.buttons.len()).collect();
    body.footer(&actions);
}

pub(super) fn banker_content(link: &PlayLink) -> Content {
    let panel = link.hireling_panel();
    let Some(identity) = panel.managed_identity else {
        return Content {
            lines: vec![hireling::panel_text(&panel)],
            ..default()
        };
    };
    let management = link.hireling_management_panel();
    let mut text = management
        .entries
        .iter()
        .find(|entry| entry.hireling == identity)
        .map_or_else(
            || tr!("Select an owned hireling").to_owned(),
            |entry| {
                // The Banker service requires skill 1001 (bit zero).
                let status = match (entry.position.is_some(), entry.skills & 1 != 0) {
                    (true, true) => tr!("Banker hireling: summoned"),
                    (true, false) => tr!("Active"),
                    (false, _) => tr!("In lamp"),
                };
                format!("{}\n{status}", entry.name)
            },
        );
    if let Some(feedback) = management.feedback {
        text = format!("{text}\n{feedback}");
    }
    Content {
        lines: vec![text],
        ..default()
    }
}
