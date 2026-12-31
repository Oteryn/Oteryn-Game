//! The window of the Animus Mastery: the species the player has completed, with their pictures.
use super::{widgets::Body, *};
use crate::bevy_shell::game_ui::species::species_name;
use oteryn_client_ui::{
    animus_mastery::{AnimusPanel, panel_text},
    prey::creature_label,
};

/// Three of them stand beside each other, so that a page of 50 species needs no scrolling.
const TILE: Vec2 = Vec2::new(170., 20.);

pub(super) fn body(body: &mut Body) {
    body.width(560.);
    body.line(body.panel, 0);
    body.tiles(body.panel, 0, TILE, TILE.y * 17.);
    body.footer(&[1, 2, 0]);
}

pub(super) fn content(link: &PlayLink) -> Content {
    let panel = link.animus_panel();
    if !panel.selected {
        return Content {
            lines: vec![panel_text(&panel)],
            ..default()
        };
    }
    let mut lines = if panel.loaded {
        counts(&panel)
    } else {
        Vec::new()
    };
    if panel.pending.is_some() {
        lines.push(tr!("Loading...\r\n").into());
    }
    lines.extend(panel.error.map(str::to_owned));
    let lines: Vec<&str> = lines.iter().map(|line| line.trim()).collect();
    let rows = panel.keys.iter().filter(|_| panel.loaded).map(|key| Row {
        id: key.clone(),
        cells: vec![species_name(key).map_or_else(|| creature_label(key), str::to_owned)],
        picture: Picture::Creature(key.clone()),
        ..default()
    });
    Content {
        lines: vec![lines.join("\n")],
        lists: vec![Rows {
            rows: rows.collect(),
            ..default()
        }],
    }
}

/// How many species the player has completed, which of them this page shows and their bonus.
fn counts(panel: &AnimusPanel) -> Vec<String> {
    let mut lines = vec![lfmt!("Completed species: {}\r", panel.total)];
    if panel.total == 0 {
        lines.push(
            tr!("No completed species yet. Complete a Soulpit encounter to earn mastery.\r\n")
                .into(),
        );
    } else if panel.keys.is_empty() {
        lines.push(tr!("No species on this page. Refresh the list.\r\n").into());
    } else {
        lines.push(lfmt!(
            "Species {}-{} of {}\r",
            usize::from(panel.offset) + 1,
            usize::from(panel.offset) + panel.keys.len(),
            panel.total
        ));
        lines.push(match panel.xp_bonus_basis_points {
            Some(bonus) => lfmt!(
                "+{}.{:02}% XP for each mastered species\r\n",
                bonus / 100,
                bonus % 100
            ),
            None => tr!("The Animus XP bonus applies to mastered species.\r\n\r\n").into(),
        });
    }
    lines
}
