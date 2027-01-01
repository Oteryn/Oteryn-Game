//! The window of the boss rewards: the bosses whose rewards wait, and the items of the shown one.
use super::{widgets::Body, *};
use crate::bevy_shell::game_ui::shared::says_waiting;
use oteryn_client_ui::{
    boss_encounter::boss_label, boss_rewards::BossRewardsPanel, house::format_ownership_date,
};

/// The lists of the window.
pub(super) const BOSSES: usize = 0;
const REWARDS: usize = 1;
/// The fields of the form: the death of the boss and the number of the reward.
const DEATH: usize = 0;
const REWARD: usize = 1;
/// The button that reads the rewards of the death in the field.
pub(super) const BROWSE: usize = 0;
/// The button of a further page, which the form has only where one waits.
const NEXT: usize = 4;

pub(super) fn body(body: &mut Body) {
    body.width(500.);
    body.label(body.panel, "Bosses");
    body.list(body.panel, BOSSES, &[0., 90., 150.], 94.);
    let row = body.row(body.panel);
    body.labelled(row, DEATH, 220.);
    body.buttons(row, &[BROWSE]);
    body.status(body.panel, 0);
    body.list(body.panel, REWARDS, &[0.], 166.);
    let row = body.row(body.panel);
    body.buttons(row, &[1, 2, 3]);
    // Without a further page the form has no such button, and nothing is drawn.
    body.button(row, NEXT);
    body.status(body.panel, 1);
    body.footer(&[]);
}

fn date(ms: u64) -> String {
    i64::try_from(ms)
        .map(format_ownership_date)
        .unwrap_or_default()
}

/// The rewards on the shown page.
fn rewards(panel: &BossRewardsPanel) -> Rows {
    let rows = panel.browse.iter().flat_map(|page| &page.rows).map(|row| {
        let item = row.definition_reference;
        let text = match panel.item_names.get(&item) {
            Some(name) => lfmt!("#{}: {} x{}", row.ordinal, name, row.quantity),
            None => {
                let text = lfmt!("#{}: item {} x{}", row.ordinal, item, row.quantity);
                lfmt!("{} (name unavailable)", text)
            }
        };
        Row {
            id: row.ordinal.to_string(),
            value: row.ordinal.to_string(),
            cells: vec![text],
            picture: PlayLink::definition_appearance(item).map_or(Picture::Unknown, |appearance| {
                Picture::Item {
                    appearance,
                    count: row.quantity,
                }
            }),
            ..default()
        }
    });
    let rows: Vec<Row> = rows.collect();
    let chosen = panel.selected_ordinal.to_string();
    Rows {
        usage: Usage::Value(REWARD),
        start: rows.iter().position(|row| row.id == chosen),
        rows,
        ..default()
    }
}

fn status(panel: &BossRewardsPanel) -> String {
    let mut lines = Vec::new();
    if let Some(receipt) = &panel.collection_receipt {
        lines.push(lfmt!(
            "Moved {}. {} remaining.",
            receipt.moved,
            receipt.remaining
        ));
    }
    if panel.next_ordinal().is_some() {
        lines.push(tr!("More rewards available\n").trim().to_owned());
    }
    if panel.pending && lines.is_empty() && panel.feedback.is_none() {
        lines.push(tr!("Waiting for the server").to_owned());
    }
    lines.extend(panel.feedback.map(str::to_owned));
    lines.join("\n")
}

/// Whether the list of the waiting bosses is still on its way or was refused.
fn list_status(bosses: &oteryn_client_ui::boss_encounter::BossEncounterPanel) -> &'static str {
    use oteryn_client_runtime::boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN;
    if bosses.rewards_wished {
        return tr!("Waiting for the server");
    }
    if bosses.pending_kind != COMMAND_TYPE_BOSS_REWARD_OPEN {
        return "";
    }
    if bosses.pending {
        tr!("Waiting for the server")
    } else {
        bosses.feedback.unwrap_or_default()
    }
}

pub(super) fn content(link: &PlayLink) -> Content {
    let panel = link.boss_rewards_panel();
    let bosses = link.boss_encounter_panel();
    let waiting = || bosses.rewards.iter().flat_map(|chest| &chest.entries);
    let shown = panel.browse.as_ref().map_or_else(
        || {
            tr!("Enter the server death id, then browse\n")
                .trim()
                .to_owned()
        },
        |page| {
            let boss = waiting()
                .find(|entry| entry.death == page.death)
                .map_or_else(
                    || lfmt!("Death: {}", guild::hex(&page.death)),
                    |entry| boss_label(&bosses, &entry.boss_key).into_owned(),
                );
            let expires = lfmt!("Expires: {}", date(page.expires_at_unix_ms));
            format!("{boss}\n{expires}")
        },
    );
    let rows = waiting().map(|entry| {
        let death = guild::hex(&entry.death);
        Row {
            id: death.clone(),
            value: death,
            cells: vec![
                boss_label(&bosses, &entry.boss_key).into_owned(),
                lfmt!("{} items", entry.item_count),
                date(entry.expires_at_unix_ms),
            ],
            picture: boss_picture(&entry.boss_key),
            ..default()
        }
    });
    Content {
        lines: vec![shown, answer(list_status(&bosses), &status(&panel))],
        lists: vec![
            Rows {
                usage: Usage::Fills(DEATH),
                rows: rows.collect(),
                ..default()
            },
            rewards(&panel),
        ],
    }
}

/// The answer about the list above the one about the rewards; a waiting text stands alone.
fn answer(list: &str, rewards: &str) -> String {
    let list = if rewards.is_empty() || !says_waiting(list) {
        list
    } else {
        ""
    };
    [list, rewards].join("\n").trim().to_owned()
}

#[cfg(test)]
#[test]
fn a_question_about_the_boss_rewards_adds_no_line() {
    let waiting = tr!("Waiting for the server");
    assert_eq!(answer(waiting, ""), waiting);
    assert_eq!(
        answer(waiting, "Moved 1. 2 remaining."),
        "Moved 1. 2 remaining."
    );
    assert_eq!(answer("Refused", "Moved 1."), "Refused\nMoved 1.");
    let mut panel = BossRewardsPanel {
        pending: true,
        ..Default::default()
    };
    assert_eq!(status(&panel), waiting);
    panel.feedback = Some("Refused");
    assert_eq!(status(&panel), "Refused");
}
