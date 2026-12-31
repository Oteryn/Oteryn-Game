//! The bosses the character has fought and when each can be fought again.
use super::*;
use oteryn_client_ui::boss_encounter::boss_label;

pub(super) static WINDOW: Window = Window {
    width: 400.,
    footer: &[0, 1],
    model,
    build,
    adjust: None,
};
const WAITING: Color = Color::srgb_u8(211, 79, 79);

fn model(link: &PlayLink, _: &FormView, _: &Held) -> Model {
    let panel = link.boss_encounter_panel();
    let mut status = Vec::new();
    let mut rows = Vec::new();
    if !panel.selected {
        status.push(local(
            "Feature unavailable in this session",
            "Niedostępne w tej sesji",
        ));
    } else if let Some(snapshot) = &panel.snapshot {
        let elapsed = panel.cooldown_received_at.map_or(0, |at| {
            u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        let mut records: Vec<_> = snapshot.cooldowns.iter().collect();
        records.sort_by(|(a, first), (b, second)| first.cmp(second).then_with(|| a.cmp(b)));
        rows = records
            .into_iter()
            .map(|(key, deadline)| {
                let left = deadline
                    .saturating_sub(snapshot.now)
                    .saturating_sub(elapsed);
                Row {
                    key: key.clone(),
                    picture: Some(Picture::Creature(
                        key.replace("oteryn:boss.", "oteryn:creature."),
                    )),
                    cells: vec![boss_label(&panel, key).into_owned(), remaining(left)],
                    ink: (left > 0).then_some(WAITING),
                    ..default()
                }
            })
            .collect();
        if rows.is_empty() {
            status.push(local(
                "No cooldown records on this page",
                "Brak wpisów na tej stronie",
            ));
        }
        if snapshot.cooldown_next.is_some() || snapshot.progress_next.is_some() {
            status.push(local(
                "More records available: Next page",
                "Więcej wpisów: Następna strona",
            ));
        }
    } else {
        status.push(local(
            "Refresh to load server cooldowns",
            "Odśwież, aby wczytać czasy",
        ));
    }
    if panel.pending {
        status.push(tr!("Waiting for the server"));
    }
    if let Some(feedback) = panel.feedback {
        status.push(feedback);
    }
    Model {
        status: status.join("\n"),
        lists: vec![rows],
        ..default()
    }
}

/// Days, hours and minutes, and seconds only in the last minute.
fn remaining(milliseconds: u64) -> String {
    let seconds = milliseconds.div_ceil(1000);
    let minutes = seconds.div_ceil(60);
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    if seconds == 0 {
        local("No Cooldown", "Gotowy").into()
    } else if seconds < 60 {
        format!("{seconds}s")
    } else if days > 0 {
        format!("{days}d {hours:02}h {:02}min", minutes % 60)
    } else {
        format!("{hours:02}h {:02}min", minutes % 60)
    }
}

fn build(body: &mut Body, page: Entity) {
    let rows = Rows {
        list: 0,
        columns: &[0., 110.],
        icon: 32.,
    };
    body.list(page, 330., Cells::Rows(36.), rows);
    body.status(page, 42.);
}

#[cfg(test)]
#[test]
fn a_cooldown_reads_as_days_hours_and_minutes() {
    for (milliseconds, text) in [
        (0, "No Cooldown"),
        (1, "1s"),
        (59_000, "59s"),
        (60_000, "00h 01min"),
        (3_600_000, "01h 00min"),
        (90_000_000, "1d 01h 00min"),
    ] {
        assert_eq!(remaining(milliseconds), text);
    }
}
