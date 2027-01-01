//! The window drawn from the player's own pictures, which these tests make in code.
use super::*;
use crate::bevy_shell::local_art::{LocalArt, tests::write};

/// The window with four known perks; the last level is locked.
fn window(
    folder: Option<&std::path::Path>,
) -> std::result::Result<App, Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_proficiency_initialize();
    open(&link)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    let mut page = catalogue(150);
    page.entries[0].levels[0].perks = vec![
        "life leech (value: 1/100)".into(),
        "elemental critical hit chance (element: fire, value: 1/50)".into(),
        "attack range (value: 1)".into(),
    ];
    page.entries[0].levels[1].perks = vec!["skill bonus (skill: magic level, value: 1)".into()];
    publish(&outbox, &page)?;
    let mut app = shell(link)?;
    if let Some(folder) = folder {
        app.insert_resource(LocalArt::at(folder));
    }
    app.update();
    app.update();
    // Nothing lays the window out here, so the grid of weapons is told its room.
    let world = app.world_mut();
    let areas: Vec<Entity> = world
        .query_filtered::<(Entity, &ChildOf), With<bevy::ui_widgets::ScrollArea>>()
        .iter(world)
        .filter(|(_, above)| world.get::<parts::List>(above.parent()).is_some())
        .map(|(area, _)| area)
        .collect();
    for area in areas {
        world.entity_mut(area).insert(ComputedNode {
            size: Vec2::new(300., 200.),
            inverse_scale_factor: 1.,
            ..default()
        });
    }
    for _ in 0..8 {
        app.update();
    }
    Ok(app)
}
/// The left edge and the width of the drawn cells, and the width they are drawn at.
fn cells(app: &mut App) -> Vec<(f32, f32, Val)> {
    app.world_mut()
        .query::<(&ImageNode, &Node)>()
        .iter(app.world())
        .filter_map(|(image, node)| {
            let rect = image.rect?;
            Some((rect.min.x, rect.width(), node.width))
        })
        .collect()
}
/// Whether a text is drawn: neither it nor what holds it is taken out of the layout.
fn drawn(app: &mut App, line: &str) -> bool {
    app.world_mut()
        .query::<(&Text, &Node)>()
        .iter(app.world())
        .any(|(text, node)| text.0 == line && node.display != Display::None)
}

#[test]
fn the_folder_dresses_the_perks_the_stars_and_the_banner() -> Result {
    let folder = tempfile::tempdir()?;
    for picture in [
        art::EDGES[1],
        art::LOCK,
        art::STARS[1],
        art::banner(1),
        art::TINY_STARS[0],
    ] {
        write(folder.path(), picture.art)?;
    }
    for strip in [art::PERKS, art::ELEMENT_CHANCE] {
        write(folder.path(), strip)?;
    }
    let mut app = window(Some(folder.path()))?;
    let shown = cells(&mut app);
    for cell in [
        // Life leech and the critical hit chance of fire, twice as large as they are.
        (320., 32., px(64.)),
        (32., 32., px(64.)),
        // The attack range.
        (576., 32., px(64.)),
        // The edge of the picked perk, a lock and a star of a level, the banner and a tiny star.
        (0., 38., px(76.)),
        (0., 9., px(9.)),
        (0., 190., px(190.)),
        (0., 5., px(5.)),
    ] {
        assert!(shown.contains(&cell), "{cell:?} of {shown:?}");
    }
    // The lock stands in the lower field alone, not on the perks of the level.
    assert!(!shown.contains(&(0., 9., px(18.))));
    assert!(!drawn(&mut app, "HP") && !drawn(&mut app, "CRT"));
    // A perk whose strip is absent keeps its letters.
    assert!(!drawn(&mut app, "RNG") && drawn(&mut app, "SKL"));
    Ok(())
}

#[test]
fn the_built_in_window_stays_without_the_folder() -> Result {
    let mut app = window(None)?;
    assert_eq!(cells(&mut app), vec![]);
    for letters in ["HP", "CRT", "RNG", "SKL"] {
        assert!(drawn(&mut app, letters), "{letters}");
    }
    Ok(())
}

#[test]
fn a_perk_is_shown_by_the_cell_of_its_strip() {
    let cell = |text: &str| {
        let icon = wording::perk(text).icon?;
        Some((icon.art.width, icon.cell?[0] / 32))
    };
    for (text, wanted) in [
        ("armor penetration (value: 1/50)", Some((704, 21))),
        (
            "elemental pierce (element: death, value: 1/50)",
            Some((224, 5)),
        ),
        (
            "specialized magic level (element: holy, value: 1)",
            Some((224, 5)),
        ),
        (
            "skill scaled healing (skill: shielding, value: 1/50)",
            Some((288, 5)),
        ),
        (
            "bestiary class damage (bestiary class name: Extra Dimensional, value: 1/50)",
            Some((672, 19)),
        ),
        ("damage at range (range: 3, value: 2)", Some((704, 16))),
        ("attack range (value: 1)", Some((704, 18))),
        ("Damage +3%", None),
    ] {
        assert_eq!(cell(text), wanted, "{text}");
    }
}
