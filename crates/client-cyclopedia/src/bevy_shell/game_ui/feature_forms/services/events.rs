//! The window of the world's events: the raids, the event of today and the boosted creatures.
use super::super::native::local;
use super::{widgets::Body, *};
use oteryn_client_ui::{daily_boost, world_event};

const WIDTH: f32 = 450.;

pub(super) fn raids(body: &mut Body) {
    body.width(WIDTH);
    body.log(body.panel, 0, 120.);
    body.status(body.panel, 1);
    // The switch of the announcements exists only where the session has them.
    if body.layout.buttons.len() > 1 {
        let row = body.row(body.panel);
        body.button(row, 1);
    }
    body.footer(&[0]);
}

pub(super) fn raids_content(link: &PlayLink) -> Content {
    let panel = link.raid_schedule_panel();
    let status = if panel.pending {
        tr!("Waiting for the server").to_owned()
    } else if !panel.selected && panel.feedback.is_empty() {
        tr!("Unavailable in this session").to_owned()
    } else {
        panel.feedback
    };
    Content {
        lines: vec![panel.summary, status],
        ..default()
    }
}

pub fn world(body: &mut Body) {
    body.width(WIDTH);
    body.log(body.panel, 0, 120.);
    body.line(body.panel, 1);
    body.footer(&[0]);
}

pub(super) fn world_content(link: &PlayLink) -> Content {
    Content {
        lines: vec![world_text(&link.world_event_panel())],
        ..default()
    }
}

fn world_text(panel: &world_event::WorldEventPanel) -> String {
    // The last state stays while the server is asked again.
    let shown = panel.selected && panel.feedback.is_none();
    match panel.state.as_ref().filter(|_| shown) {
        Some(state) if state.active => announcement(&state.announcement),
        Some(_) => tr!("No active world event").to_owned(),
        None => world_event::panel_text(panel),
    }
}

/// The one announcement of the server in the player's language; others stay as they came.
fn announcement(text: &str) -> String {
    const GATHERING: &str = "World gathering is active until the next server save.";
    if text == GATHERING {
        local(
            GATHERING,
            "Zgromadzenie w świecie trwa do najbliższego zapisu serwera.",
        )
        .into()
    } else {
        text.into()
    }
}

pub(super) fn boost(body: &mut Body) {
    body.width(WIDTH);
    body.cards(body.panel, 0, 2.);
    body.line(body.panel, 0);
    body.line(body.panel, 1);
    body.footer(&[0]);
}

pub(super) fn boost_content(link: &PlayLink) -> Content {
    let mut panel = link.daily_boost_panel();
    // The pictures of the day stay while the server is asked again.
    panel.pending &= panel.boost.is_none();
    let cards = daily_boost::spotlight_cards(&panel);
    let status = if cards.is_empty() {
        daily_boost::panel_text(&panel)
    } else {
        String::new()
    };
    let rows = cards.into_iter().map(|card| Row {
        id: card.kind.into(),
        cells: vec![format!("{}: {}", card.kind, card.name)],
        picture: boss_picture(&card.key),
        ..default()
    });
    Content {
        lines: vec![status, link.xp_boost_text()],
        lists: vec![Rows {
            rows: rows.collect(),
            ..default()
        }],
    }
}

#[cfg(test)]
#[test]
fn the_last_world_event_stays_while_the_server_is_asked_again() {
    let mut panel = world_event::WorldEventPanel {
        selected: true,
        state: Some(oteryn_client_runtime::world_event::WorldEventState {
            reset_epoch: 1,
            active: true,
            announcement: "Rats everywhere".into(),
        }),
        ..Default::default()
    };
    assert_eq!(world_text(&panel), "Rats everywhere");
    panel.pending = true;
    assert_eq!(world_text(&panel), "Rats everywhere");
    panel.pending = false;
    panel.feedback = Some("Refused");
    assert_eq!(world_text(&panel), world_event::panel_text(&panel));
}
