//! The window of the arenas: the pits of Svargrond with their rewards, and the Tibiadrome.
use super::{widgets::Body, *};
use oteryn_client_ui::arena::{self, DROME_REWARDS};

/// The lists and the fields of the form have the same numbers.
const RANKS: usize = 0;
const REWARDS: usize = 1;

pub(super) fn body(body: &mut Body) {
    body.width(660.);
    let [pits, drome] = body.columns([1., 1.]);
    body.label(pits, "Svargrond Arena");
    body.log(pits, 0, 170.);
    let row = body.row(pits);
    body.buttons(row, &[2, 3, 4, 1, 0]);
    body.label(pits, "Rewards");
    body.list(pits, RANKS, &[0., 60.], 58.);
    let row = body.row(pits);
    body.buttons(row, &[5, 6, 7, 8, 9, 10]);
    body.label(drome, "Tibiadrome");
    body.log(drome, 1, 170.);
    let row = body.row(drome);
    body.buttons(row, &[12, 13, 14, 15, 11]);
    body.label(drome, "Rewards");
    body.list(drome, REWARDS, &[0.], 94.);
    let row = body.row(drome);
    body.buttons(row, &[16]);
    body.status(body.panel, 2);
    body.footer(&[]);
}

pub(super) fn content(link: &PlayLink) -> Content {
    let mut panel = link.arena_panel();
    let clicked = !panel.queued.is_empty() || (panel.pending.is_some() && !panel.polling);
    let feedback = panel.feedback.take();
    panel.pending = None;
    let text = arena::panel_text(&panel);
    let drome_header = tr!("Tibiadrome\r\n");
    let (pits, drome) = text.split_once(drome_header).unwrap_or((text.as_str(), ""));
    let pits = pits
        .strip_prefix(tr!("Svargrond Arena\r\n"))
        .unwrap_or(pits);
    let status = if clicked {
        tr!("Waiting for the server")
    } else {
        feedback.map(tr).unwrap_or_default()
    };
    let claimed = panel.result.map(|reply| reply.state.claimed_masks);
    let ranks = [tr!("Greenhorn"), tr!("Scrapper"), tr!("Warlord")]
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let taken = claimed
                .and_then(|masks| masks.get(index).copied())
                .map_or_else(String::new, |mask| format!("{}/4", mask.count_ones()));
            row(index, vec![name.to_owned(), taken])
        });
    let rewards = DROME_REWARDS
        .iter()
        .enumerate()
        .map(|(index, name)| row(index, vec![(*name).to_owned()]));
    Content {
        lines: vec![pits.to_owned(), drome.to_owned(), status.to_owned()],
        lists: vec![
            Rows {
                usage: Usage::Value(RANKS),
                rows: ranks.collect(),
                ..default()
            },
            Rows {
                usage: Usage::Value(REWARDS),
                rows: rewards.collect(),
                ..default()
            },
        ],
    }
}

/// The form counts the ranks and the rewards from one.
fn row(index: usize, cells: Vec<String>) -> Row {
    let number = (index + 1).to_string();
    Row {
        id: number.clone(),
        value: number,
        cells,
        ..default()
    }
}
