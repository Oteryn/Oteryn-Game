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
        measures(&mut app, "team_finder.tabs", [721., 36.])?;
        let filter = place(&mut app, "team_finder.filter")?;
        let teams = place(&mut app, "team_finder.teams")?;
        assert!((filter.width() - 721.).abs() <= 1., "{filter:?}");
        assert!((teams.width() - 721.).abs() <= 1., "{teams:?}");
        assert!(
            (teams.min.y - filter.max.y - 10.).abs() <= 1.,
            "{filter:?} {teams:?}"
        );
        assert!(teams.height() > 250., "{teams:?}");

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
