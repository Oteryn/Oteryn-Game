//! The Rotate house furniture window: its pages, the chosen row and a refused rotation.
use super::{fill, id, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played},
    },
};
use oteryn_protocol_oteryn::house_rotation::{
    CAPABILITY_HOUSE_FURNITURE_ROTATION_V1, COMMAND, Catalogue, Entry, Reply, Request, Target,
    UseDisposition,
};

/// Capability 445 requires capability 49.
const CAPABILITIES: [u32; 2] = [49, CAPABILITY_HOUSE_FURNITURE_ROTATION_V1];

const fn target(marker: u8) -> Target {
    Target::Item {
        item: id(marker),
        expected_revision: 4,
    }
}

/// The pages and results of `house_rotation::execute` (`dispatch-house`): the first rotation
/// meets furniture that has changed since the list was read.
fn answer(changed: &mut bool, payload: &[u8]) -> Option<Vec<u8>> {
    let entry = |label: &str, marker| Entry {
        label: label.into(),
        target: target(marker),
    };
    let reply = match Request::decode(payload)? {
        Request::Query(0) => Reply::Catalogue(Catalogue {
            page: 0,
            more: true,
            entries: vec![entry("wooden chair", 1), entry("big table", 2)],
        }),
        Request::Query(1) => Reply::Catalogue(Catalogue {
            page: 1,
            more: false,
            entries: vec![entry("tapestry", 3), entry("rocking horse", 4)],
        }),
        Request::Query(_) => return None,
        Request::Rotate(_) if !*changed => {
            *changed = true;
            Reply::Applied(UseDisposition::StaleState)
        }
        Request::Rotate(_) => Reply::Applied(UseDisposition::Committed),
    };
    reply.encode()
}

fn asked(played: &mut Played, request: &Request) -> TestResult {
    let expected = request.encode().ok_or("no request")?;
    assert_eq!(played.sent(COMMAND)?, expected, "{request:?}");
    Ok(())
}

#[test]
fn the_numbered_furniture_of_the_shown_page_is_rotated() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut changed = false;
            let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| {
                if kind != COMMAND {
                    return Err("no rotation command".into());
                }
                answer(&mut changed, payload)
                    .map(Answer::accept)
                    .ok_or_else(|| "no reply".into())
            })?;
            played.client.wait("the furniture of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.house_rotation_panel().selected)
            })?;
            played.client.press_chord("Ctrl+Alt+Shift+F")?;
            asked(&mut played, &Request::Query(0))?;
            reads(&mut played.client, "2. big table \u{2014} Rotate")?;

            press(&mut played.client, "Rotate")?;
            let choose = "Choose a furniture number from the list";
            reads(&mut played.client, choose)?;
            fill(&mut played.client, 0, "3")?;
            press(&mut played.client, "Rotate")?;
            let refresh = "Refresh and choose furniture from the list";
            reads(&mut played.client, refresh)?;
            assert!(played.unread(COMMAND).is_empty());

            for (button, page, shown) in [
                ("Next", 1, "2. rocking horse \u{2014} Rotate"),
                ("Previous", 0, "2. big table \u{2014} Rotate"),
                ("Next", 1, "2. rocking horse \u{2014} Rotate"),
            ] {
                press(&mut played.client, button)?;
                asked(&mut played, &Request::Query(page))?;
                reads(&mut played.client, shown)?;
            }
            press(&mut played.client, "Next")?;
            reads(&mut played.client, "No more furniture")?;

            fill(&mut played.client, 0, "2")?;
            press(&mut played.client, "Rotate")?;
            asked(&mut played, &Request::Rotate(target(4)))?;
            let changed = "Furniture or house access changed. Refresh the list";
            reads(&mut played.client, changed)?;
            // The list that is out of date rotates nothing more.
            fill(&mut played.client, 0, "2")?;
            press(&mut played.client, "Rotate")?;
            reads(&mut played.client, refresh)?;
            assert!(played.unread(COMMAND).is_empty());

            press(&mut played.client, "Refresh")?;
            asked(&mut played, &Request::Query(0))?;
            reads(&mut played.client, "1. wooden chair \u{2014} Rotate")?;
            fill(&mut played.client, 0, "1")?;
            press(&mut played.client, "Rotate")?;
            asked(&mut played, &Request::Rotate(target(1)))?;
            let rotated = "Furniture rotated. Refresh the list";
            reads(&mut played.client, rotated)?;
            assert!(played.unread(COMMAND).is_empty());
        }
        Ok(())
    })
}
