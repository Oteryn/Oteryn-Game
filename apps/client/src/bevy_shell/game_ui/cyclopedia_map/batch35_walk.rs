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

/// The tiles of the harbour, one more row than a page holds.
fn harbour_page(page: u16) -> TestResult<Vec<u8>> {
    let rows = wire::RUN_PAGE as u16;
    let shown = if page == 0 { 0..rows } else { rows..rows + 1 };
    encode(&wire::Reply::Geometry(wire::GeometryPage {
        area: HARBOUR,
        floor: 7,
        page,
        next: (page == 0).then_some(1),
        total: u32::from(rows) + 1,
        bounds: [100, 0, 100, rows],
        runs: shown
            .map(|y| wire::Run {
                y,
                begin: 100,
                end: 101,
                subarea: QUAYS,
            })
            .collect(),
    }))
}

/// An answer that comes after the session was read in a frame and before the window is drawn.
#[derive(Resource, Default)]
struct Late(Option<(FeatureCommand, Vec<u8>)>);

/// The next page of the tiles takes the one request that may be open; the coloured areas the
/// player asked for in the meantime still come after it.
#[test]
fn the_areas_are_asked_for_after_the_pages_of_the_tiles() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        let outbox = client.outbox.clone();
        client.app.init_resource::<Late>().add_systems(
            PreUpdate,
            (move |mut late: ResMut<Late>| {
                if let Some((command, payload)) = late.0.take() {
                    outbox.bevy_cyclopedia_map_reply(
                        &command,
                        &GatedCommandResult {
                            command_id: 1,
                            server_sequence: 1,
                            status: CommandStatus::Accepted,
                            payload,
                        },
                    );
                }
            })
            .after(crate::bevy_shell::poll_owner),
        );
        pick(&mut client, REGION, "Harbour")?;
        let list = atlas(&mut client, HARBOUR, 127, 0)?;
        answer(
            &client,
            &list,
            areas(HARBOUR, 0, None, &[(QUAYS, "Quays")])?,
        );
        let first = atlas(&mut client, HARBOUR, 7, 0)?;
        press(&mut client, Control::Areas)?;
        client.app.world_mut().resource_mut::<Late>().0 = Some((first, harbour_page(0)?));
        let second = atlas(&mut client, HARBOUR, 7, 1)?;
        answer(&client, &second, harbour_page(1)?);
        operation(&mut client, 5, 0)?;
        Ok(())
    })
}
