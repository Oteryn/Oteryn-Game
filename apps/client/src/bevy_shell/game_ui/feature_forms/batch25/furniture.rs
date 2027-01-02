//! The House furniture window opened by its key: the chosen row is the one that is wrapped, and a
//! row of an outdated list is not sent again.
use super::{fits, id, pick, press, reads, row_reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played},
};
use oteryn_protocol_oteryn::{
    house::CAPABILITY_HOUSE_V1,
    house_wrap::{
        Action, CAPABILITY_HOUSE_FURNITURE_WRAP_V1, COMMAND_WRAP, Catalogue, CatalogueEntry,
        Refusal, Reply, Request, decode_catalogue_query, encode_catalogue_query,
    },
};

const CHAIR: [u8; 16] = id(20);
const OVEN: [u8; 16] = id(21);
const POSITION: [i32; 3] = [32_360, 31_780, 7];

/// The wrap of the oven as the player's list names it.
fn wrap(expected_revision: u64) -> Vec<u8> {
    Request {
        action: Action::Wrap,
        item: OVEN,
        expected_revision,
        acl_revision: 3,
        position: POSITION,
    }
    .encode()
}

/// `attempt` of `connection/routing/house_wrap.rs` in dispatch: a list is accepted, and a
/// refused wrap is rejected with its reason. The oven changed after the first list was read.
fn answer(revision: &mut u64, wrapped: &mut bool, payload: &[u8]) -> Result<Answer, String> {
    if let Some(page) = decode_catalogue_query(payload) {
        // `catalogue` of dispatch-house's `house_wrap/catalogue.rs` names a wrapped item a kit.
        let (action, name) = if *wrapped {
            (Action::Unwrap, "oven kit")
        } else {
            (Action::Wrap, "oven")
        };
        let entry = |item, revision, action, name: &str| CatalogueEntry {
            item,
            revision,
            action,
            name: name.into(),
        };
        let list = Catalogue {
            page,
            more: false,
            acl_revision: 3,
            position: POSITION,
            entries: vec![
                entry(CHAIR, 2, Action::Wrap, "wooden chair"),
                entry(OVEN, *revision, action, name),
            ],
        };
        *revision = (*revision).max(6);
        return list.encode().map(Answer::accept).ok_or("no list".into());
    }
    let request = Request::decode(payload).ok_or("no wrap")?;
    if request.expected_revision != *revision {
        return Ok(Answer::reject(Reply::Refused(Refusal::Stale).encode()));
    }
    *revision += 1;
    *wrapped = true;
    Ok(Answer::accept(Reply::Committed(*revision).encode()))
}

#[test]
fn the_chosen_furniture_is_wrapped_and_a_stale_row_is_not_sent_again() -> TestResult {
    const STALE: &str = "Furniture or house access changed. Refresh the list";
    const REVIEW: &str = "Press Wrap / place again to confirm";
    scenario(|| {
        let list = encode_catalogue_query(0).ok_or("query")?;
        for size in SIZES {
            let (mut revision, mut wrapped) = (5, false);
            let mut played = Played::new(
                size,
                &[CAPABILITY_HOUSE_V1, CAPABILITY_HOUSE_FURNITURE_WRAP_V1],
                &[],
                move |kind, payload| match kind {
                    COMMAND_WRAP => answer(&mut revision, &mut wrapped, payload),
                    _ => Err("no furniture command".into()),
                },
            )?;
            played.client.press_chord("Ctrl+Alt+F")?;
            assert_eq!(played.sent(COMMAND_WRAP)?, list);
            row_reads(&mut played.client, "oven", &["Wrap"])?;

            // The first press only shows what will be wrapped.
            pick(&mut played.client, "oven")?;
            press(&mut played.client, "Wrap / place")?;
            reads(&mut played.client, "Wrap: oven. ")?;
            reads(&mut played.client, REVIEW)?;
            press(&mut played.client, "Wrap / place")?;
            assert_eq!(played.sent(COMMAND_WRAP)?, wrap(5));
            reads(&mut played.client, STALE)?;
            press(&mut played.client, "Wrap / place")?;
            reads(
                &mut played.client,
                "Refresh and choose furniture from the list",
            )?;

            press(&mut played.client, "Refresh")?;
            assert_eq!(played.sent(COMMAND_WRAP)?, list);
            row_reads(&mut played.client, "oven", &["Wrap"])?;
            pick(&mut played.client, "oven")?;
            press(&mut played.client, "Wrap / place")?;
            reads(&mut played.client, REVIEW)?;
            press(&mut played.client, "Wrap / place")?;
            assert_eq!(played.sent(COMMAND_WRAP)?, wrap(6));
            reads(
                &mut played.client,
                "Furniture updated (revision 7). Refresh the list",
            )?;

            press(&mut played.client, "Refresh")?;
            assert_eq!(played.sent(COMMAND_WRAP)?, list);
            row_reads(&mut played.client, "wooden chair", &["Wrap"])?;
            row_reads(&mut played.client, "oven kit", &["Place"])?;
            fits(&mut played.client, 400.)?;
            assert!(played.unread(COMMAND_WRAP).is_empty());
        }
        Ok(())
    })
}
