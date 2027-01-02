//! What the window shows as Tibia's own one: pages, signs, sockets, the store and the prices.
use super::super::WHEEL;
use super::*;
use crate::bevy_shell::local_art::tests::write;
use bevy::ui::InteractionDisabled;

/// So many loose gems; every second one is locked.
fn many(count: u8) -> Result<WheelPanel, Box<dyn std::error::Error>> {
    let mut panel = model();
    panel.confirmed_atelier.as_mut().ok_or("atelier")?.gems = (0..count)
        .map(|id| atelier::GemView {
            locked: id % 2 == 1,
            ..loose_gem(id, vec![9])
        })
        .collect();
    Ok(panel)
}
fn enabled(app: &mut App, kind: Kind) -> Result<bool, Box<dyn std::error::Error>> {
    let button = control(app, kind)?;
    Ok(app.world().get::<InteractionDisabled>(button).is_none())
}
/// The number of cells of the open grid and the chosen one.
fn grid(app: &mut App) -> Result<(usize, Option<usize>), Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let list = world.query::<&List>().single(world)?;
    Ok((list.count(), list.selected()))
}
/// The left and upper edges of the drawn cells of pictures with this size.
fn drawn(app: &mut App, size: Vec2) -> Vec<Vec2> {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .filter(|rect| rect.size() == size)
        .map(|rect| rect.min)
        .collect()
}

#[test]
fn the_gems_turn_in_pages_of_twelve() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(many(30)?)?;
    open_tab(&mut app, GEMS);
    assert!(says(&mut app, "Page 1 / 3 (30 Gems)"));
    assert_eq!(grid(&mut app)?, (12, Some(0)));
    assert!(
        !enabled(&mut app, Kind::Page(0))?,
        "no page before the first"
    );
    activate_kind(&mut app, Kind::Page(1))?;
    app.update();
    assert!(says(&mut app, "Page 2 / 3 (30 Gems)"));
    assert_eq!(grid(&mut app)?, (12, None), "the chosen gem is on page 1");
    activate_kind(&mut app, Kind::Page(2))?;
    app.update();
    assert!(says(&mut app, "Page 3 / 3 (30 Gems)"));
    assert_eq!(grid(&mut app)?, (6, None));
    assert!(!enabled(&mut app, Kind::Page(3))?, "no page after the last");
    // The second cell of the third page is the 26th gem.
    let world = app.world_mut();
    let list = world.query_filtered::<Entity, With<List>>().single(world)?;
    pick(&mut app, list, 1_usize);
    assert_eq!(app.world().resource::<State>().gems.gem, Some([25; 16]));
    app.update();
    assert_eq!(grid(&mut app)?, (6, Some(1)));
    // A filter starts at the page of the chosen gem; only the locked ones are left.
    let world = app.world_mut();
    let locked = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, row)| (text.0 == "Locked only").then_some(row.parent()))
        .ok_or("locked check")?;
    pick(&mut app, locked, true);
    app.update();
    assert!(says(&mut app, "Page 2 / 2 (15 Gems)"));
    assert_eq!(grid(&mut app)?, (3, Some(0)));
    Ok(())
}

#[test]
fn the_store_button_leaves_the_wheel_only_without_a_change() -> TestResult {
    let mut changed = model();
    changed.points[14] = 1;
    let (mut app, _commands, outbox) = fixture(changed)?;
    assert!(!enabled(&mut app, Kind::Store)?, "the points are not saved");
    publish(&outbox, model());
    app.update();
    assert!(enabled(&mut app, Kind::Store)?);
    activate_kind(&mut app, Kind::Store)?;
    assert!(!panel(&app)?.open, "the store takes the place of the wheel");
    Ok(())
}

#[test]
fn the_footer_shows_amounts_without_words() -> TestResult {
    let mut p = model();
    p.confirmed_resources = Some(atelier::resources::ResourceBalances {
        carried_gold: 12_345,
        basic_fragments: 7,
        supreme_fragments: 8,
        ..default()
    });
    let (mut app, _commands, _outbox) = fixture(p)?;
    for amount in ["12,345", "7", "8"] {
        assert!(
            texts(&mut app).iter().any(|text| text == amount),
            "{amount}"
        );
    }
    for word in ["Gold:", "Lesser Fragments", "Greater Fragments"] {
        assert!(!says(&mut app, word), "{word}");
    }
    // The small button opens the presets from every tab.
    open_tab(&mut app, WORKSHOP);
    activate_kind(&mut app, Kind::Presets)?;
    app.update();
    let state = app.world().resource::<State>();
    assert!(state.tab == WHEEL && state.presets);
    assert!(says(&mut app, "Rename"));
    Ok(())
}

#[test]
fn the_lower_box_repeats_the_chosen_slice() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(model())?;
    let named = |app: &mut App, name: &str| texts(app).iter().filter(|text| *text == name).count();
    assert_eq!(named(&mut app, "Perk 15"), 0);
    click(&mut app, 14, PointerButton::Primary)?;
    app.update();
    assert_eq!(named(&mut app, "Perk 15"), 2, "in both boxes");
    // The slice under the pointer is told below, the chosen one stays above.
    point_at(&mut app, 0)?;
    app.update();
    assert_eq!(named(&mut app, "Perk 15"), 1);
    assert_eq!(named(&mut app, "Perk 1"), 1);
    Ok(())
}

#[test]
fn closed_vessels_are_dark_sockets_and_stay_out_of_the_wheel() -> TestResult {
    use oteryn_client_ui::gem_atelier::VesselBoard;
    const SOCKETS: Vec2 = Vec2::new(34., 39.);
    let folder = tempfile::tempdir()?;
    let strip = art::socket(None, false);
    write(folder.path(), strip.art)?;
    let mut p = model();
    p.atelier_v2 = true;
    let mut slots = vec![
        atelier::v2::VesselSlotView {
            quality: 1,
            open: false,
            gem: None,
        };
        8
    ];
    slots[0].open = true;
    p.vessel_board = Some(VesselBoard {
        slots,
        wheel_revision: 2,
        ..Default::default()
    });
    let (mut app, _commands, _outbox) = fixture_with_art(p, None, Some(folder.path()))?;
    assert!(control(&mut app, Kind::Vessel(0)).is_ok());
    assert!(control(&mut app, Kind::Vessel(1)).is_err(), "it is closed");
    open_tab(&mut app, GEMS);
    let drawn = drawn(&mut app, SOCKETS);
    assert_eq!(drawn.len(), 8, "{drawn:?}");
    assert!(drawn[1..].iter().all(|at| *at == drawn[1]));
    assert_ne!(drawn[0], drawn[1], "an open vessel looks different");
    assert!(control(&mut app, Kind::Vessel(7)).is_ok());
    Ok(())
}

#[test]
fn the_workshop_sums_up_the_points_of_its_mods() -> TestResult {
    let mut p = model();
    let reply = p.diagram.reply.as_mut().ok_or("reply")?;
    (reply.available, reply.unlock_points) = (104, 100);
    let (mut app, _commands, _outbox) = fixture(p)?;
    open_tab(&mut app, WORKSHOP);
    assert!(says(&mut app, "Bonus Summary") && says(&mut app, "+4 Promotion Points"));
    assert!(says(&mut app, "Page 1 / 1 (0 Mods)"));
    Ok(())
}

#[test]
fn an_empty_search_field_says_what_it_is_for() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(model())?;
    for tab in [GEMS, WORKSHOP] {
        open_tab(&mut app, tab);
        app.update();
        let seen = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<(&Text, &Visibility)>()
                .iter(world)
                .find_map(|(text, seen)| (text.0 == "Type to search").then_some(*seen))
        };
        assert_eq!(seen(&mut app), Some(Visibility::Inherited));
        let world = app.world_mut();
        world
            .query::<&mut bevy::text::EditableText>()
            .single_mut(world)?
            .editor_mut()
            .set_text("fire");
        app.update();
        app.update();
        assert_eq!(seen(&mut app), Some(Visibility::Hidden));
    }
    Ok(())
}
