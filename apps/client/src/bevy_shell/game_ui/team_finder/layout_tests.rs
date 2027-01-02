//! The sizes of Tibia's own team finder window.
use super::*;
use crate::bevy_shell::game_ui::market::tests::window_sizes::{
    SCREENS, measures, place, texts_fit,
};

fn frame(app: &mut App, page: &str) -> Result {
    measures(app, "team_finder.window", [753., 543.])?;
    measures(app, page, [721., 461.])?;
    measures(app, "team_finder.footer", [721., 20.])?;
    let window = place(app, "team_finder.window")?;
    let page = place(app, page)?;
    let footer = place(app, "team_finder.footer")?;
    for (what, found, wanted) in [
        ("the left edge", page.min.x - window.min.x, 16.),
        ("the top edge", page.min.y - window.min.y, 29.),
        ("around the groove", footer.min.y - page.max.y, 17.),
        ("the bottom edge", window.max.y - footer.max.y, 16.),
    ] {
        assert!((found - wanted).abs() <= 1., "{what}: {found}");
    }
    texts_fit(app, "team_finder.window")?;
    Ok(())
}

#[test]
fn both_pages_have_the_size_and_the_parts_of_the_original() -> Result {
    for screen in SCREENS {
        let (mut app, mut rx, outbox) = fixture_on(true, Some(UVec2::from_array(screen)))?;
        frame(&mut app, "team_finder.join")?;
        measures(&mut app, "team_finder.join.tabs", [721., 36.])?;
        let filter = place(&mut app, "team_finder.filter")?;
        let teams = place(&mut app, "team_finder.teams")?;
        let info = place(&mut app, "team_finder.info")?;
        let tab = place(&mut app, "team_finder.join.tab")?;
        assert!((info.min.y - teams.max.y - 10.).abs() <= 1., "{info:?}");
        assert!(info.height() >= 49., "{info:?}");
        assert!(tab.width() >= 149. && tab.width() < 200., "{tab:?}");
        assert!((filter.width() - 721.).abs() <= 1., "{filter:?}");
        assert!((teams.width() - 721.).abs() <= 1., "{teams:?}");
        assert!(
            (teams.min.y - filter.max.y - 10.).abs() <= 1.,
            "{filter:?} {teams:?}"
        );
        assert!(teams.height() > 208., "{teams:?}");

        outbox.bevy_team_leader_selected(true);
        app.update();
        click(&mut app, Kind::Applicants(false))?;
        command(&mut rx)?;
        reply(
            &outbox,
            encode_result(&applicants_page(Some(advertised(10))))
                .map_err(|error| format!("{error:?}"))?,
        );
        app.update();
        app.update();
        frame(&mut app, "team_finder.manage")?;
        let listing = place(&mut app, "team_finder.listing")?;
        let members = place(&mut app, "team_finder.members")?;
        for half in [listing, members] {
            assert!((half.width() - 358.).abs() <= 1., "{half:?}");
        }
        assert!(
            (members.min.x - listing.max.x - 5.).abs() <= 1.,
            "{listing:?} {members:?}"
        );
    }
    Ok(())
}

fn boxes(app: &mut App) -> Vec<(String, bool)> {
    let checked = app.world().resource::<Skins>().checked.clone();
    let world = app.world_mut();
    let mut boxes: Vec<_> = world
        .query::<(&Name, &Control, &Children)>()
        .iter(world)
        .filter(|(_, control, _)| matches!(control.kind, Kind::Filter(_)))
        .filter_map(|(name, _, children)| {
            let mark = children
                .iter()
                .find_map(|child| world.get::<ImageNode>(child))?;
            Some((
                name.trim_start_matches("Team Finder: ").to_owned(),
                mark.image == checked,
            ))
        })
        // The search button asks with the same filter.
        .filter(|(name, _)| name != "Search")
        .collect();
    boxes.sort();
    boxes
}

#[test]
fn a_team_is_a_row_of_columns_and_the_filters_are_check_boxes() -> Result {
    let (mut app, mut rx, outbox) = fixture_on(true, Some(UVec2::new(1920, 1080)))?;
    click(&mut app, Kind::Browse(false))?;
    command(&mut rx)?;
    reply(
        &outbox,
        encode_result(&page(MemberStatus::None)).map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    app.update();
    texts_fit(&mut app, "team_finder.window")?;
    let teams = place(&mut app, "team_finder.teams")?;
    let mut lefts = Vec::new();
    for value in ["Boss #1", "10–100", "1/4", "First", "No application"] {
        let world = app.world_mut();
        let left = world
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .filter(|(text, ..)| text.0 == value)
            .map(|(_, node, place)| {
                (place.translation.x - node.size().x / 2.) * node.inverse_scale_factor()
                    - teams.min.x
            })
            .next()
            .ok_or(value)?;
        lefts.push(left);
    }
    // The frame, the space before a text and, from the second column on, the line between two.
    for (left, wanted) in lefts.iter().zip([3., 216., 296., 401., 546.]) {
        assert!((left - wanted).abs() <= 1., "{lefts:?}");
    }

    let tick = |name: &str, on| (name.to_owned(), on);
    assert_eq!(
        boxes(&mut app),
        [
            tick("Boss", true),
            tick("Hunt", true),
            tick("Open slots only", false),
            tick("Quest", true),
        ]
    );
    let filter = TeamFilter {
        hidden_targets: 1,
        ..default()
    };
    click(&mut app, Kind::Filter(filter))?;
    app.update();
    assert_eq!(boxes(&mut app)[0], tick("Boss", false));
    assert!(shown(
        &mut app,
        "No teams match on this page. Adjust filters or browse the next page."
    ));
    assert!(rx.try_recv().is_err(), "a filter asked the server");
    Ok(())
}

#[test]
fn the_answer_line_has_its_place_before_the_first_question() -> Result {
    let (mut app, mut rx, outbox) = fixture_on(true, Some(UVec2::new(1920, 1080)))?;
    let parts = |app: &mut App| -> Result<Vec<Rect>> {
        let mut parts = vec![
            place(app, "team_finder.teams")?,
            place(app, "team_finder.info")?,
        ];
        let world = app.world_mut();
        // The hint stands over the line of the answer.
        let hint = world
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .find(|(text, ..)| text.0.starts_with("Search this page"))
            .map(|(_, node, place)| Rect::from_center_size(place.translation, node.size()))
            .ok_or("hint")?;
        parts.push(hint);
        Ok(parts)
    };
    app.update();
    let before = parts(&mut app)?;
    click(&mut app, Kind::Browse(false))?;
    command(&mut rx)?;
    app.update();
    app.update();
    assert_eq!(parts(&mut app)?, before, "the question moved the page");
    reply(
        &outbox,
        encode_result(&page(MemberStatus::None)).map_err(|error| format!("{error:?}"))?,
    );
    app.update();
    app.update();
    assert_eq!(parts(&mut app)?, before, "the answer moved the page");
    let world = app.world_mut();
    assert!(
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == "Page received")
    );
    Ok(())
}
