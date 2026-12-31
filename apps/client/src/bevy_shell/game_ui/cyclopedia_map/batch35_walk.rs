//! The map while the player walks on, and a map opened again before its last answer.
use super::*;

const DONATE: Control = Control::Explore(Intent::Donate);
const START: Control = Control::Explore(Intent::Start);

#[test]
fn a_donation_is_for_the_area_the_player_sees() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            gold(&mut client, "500")?;
            press(&mut client, Control::Explore(Intent::Query))?;
            let query = operation(&mut client, 0, 0)?;
            press(&mut client, DONATE)?;
            // The player walks on before the server has answered.
            moved(&client, 1, 101, 100, 7);
            client.wait("the taken back donation", |app| {
                reads(app, NOTICE).contains("You moved")
            })?;
            for wanted in [DONATE, START] {
                let button = control(&mut client.app, wanted);
                assert!(is_disabled(&mut client.app, button), "{wanted:?}");
            }
            explore(&client, &query, &result(2, 0, Vec::new()))?;
            // The place the player is in now is read before anything can be paid for it.
            let query = operation(&mut client, 0, 0)?;
            explore(&client, &query, &result(5, 0, Vec::new()))?;
            client.wait("the exploration here", |app| {
                let button = control(app, DONATE);
                reads(app, STATUS).contains("Points of interest: 5/7") && !is_disabled(app, button)
            })?;
            press(&mut client, DONATE)?;
            operation(&mut client, 4, 500)?;
        }
        Ok(())
    })
}

#[test]
fn a_place_without_an_area_shows_no_numbers_of_the_last_one() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        moved(&client, 1, 101, 100, 7);
        let query = operation(&mut client, 0, 0)?;
        respond(&client, &query, CommandStatus::Rejected, Vec::new());
        client.wait("no exploration", |app| reads(app, STATUS).is_empty())
    })
}

#[test]
fn a_map_opened_again_before_an_answer_gets_its_regions() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        pick(&mut client, REGION, "Harbour")?;
        let list = atlas(&mut client, HARBOUR, 127, 0)?;
        client.link()?.cyclopedia_atlas_close();
        client.wait("no map", |app| named(app, VIEW).is_none())?;
        client.link()?.cyclopedia_atlas_open();
        client.wait("the map", |app| named(app, VIEW).is_some())?;
        answer(
            &client,
            &list,
            areas(HARBOUR, 0, None, &[(QUAYS, "Quays")])?,
        );
        let regions = atlas(&mut client, 0, 127, 0)?;
        answer(
            &client,
            &regions,
            areas(0, 0, None, &[(HARBOUR, "Harbour")])?,
        );
        client.wait("the regions", |app| {
            named(app, REGION)
                .and_then(|entity| app.world().get::<Combo>(entity))
                .is_some_and(|combo| combo.options.iter().any(|name| name == "Harbour"))
        })
    })
}
