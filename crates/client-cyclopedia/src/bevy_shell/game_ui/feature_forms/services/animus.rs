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
    let rows = panel.keys.iter().filter(|_| panel.loaded).map(|key| Row {
        id: key.clone(),
        cells: vec![species_name(key).map_or_else(|| creature_label(key), str::to_owned)],
        picture: Picture::Creature(key.clone()),
        ..default()
    });
    Content {
        lines: vec![summary(&panel)],
        lists: vec![Rows {
            rows: rows.collect(),
            ..default()
        }],
    }
}

/// The counts of the shown page; the next page on its way adds no line to them.
fn summary(panel: &AnimusPanel) -> String {
    let mut lines = if panel.loaded {
        counts(panel)
    } else {
        Vec::new()
    };
    if panel.pending.is_some() && !panel.loaded {
        lines.push(tr!("Loading...\r\n").into());
    }
    lines.extend(panel.error.map(str::to_owned));
    let lines: Vec<&str> = lines.iter().map(|line| line.trim()).collect();
    lines.join("\n")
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

#[cfg(test)]
#[test]
fn the_next_page_on_its_way_adds_no_line_to_the_animus_window() {
    use oteryn_client_ui::animus_mastery::{Intent, request};
    let mut panel = AnimusPanel {
        selected: true,
        total: 1,
        keys: vec!["oteryn:creature.rat".into()],
        loaded: true,
        ..Default::default()
    };
    let before = summary(&panel);
    assert!(request(&mut panel, Intent::Refresh).is_some());
    assert_eq!(summary(&panel), before);
    panel.loaded = false;
    assert!(!summary(&panel).is_empty(), "the first page is awaited");
}
