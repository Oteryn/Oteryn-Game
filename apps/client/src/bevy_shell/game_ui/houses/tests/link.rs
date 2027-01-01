//! What the session does with a request of the tab.
use super::*;
use oteryn_protocol_oteryn::house as wire;

#[test]
fn house_query_rejects_identical_panel_from_new_activity() {
    let (link, mut receiver, _) = crate::play::play_channel();
    link.bevy_house_list_fixture();
    let expected = link.house_panel();
    link.bevy_house_list_fixture();
    let current = link.house_panel();
    assert_ne!(expected.activity_revision, current.activity_revision);
    assert_eq!(expected.model, current.model);
    assert_eq!(expected.fields, current.fields);
    let mut drafts = expected.fields.clone();
    drafts[4] = "origin member".into();
    drafts[6] = "CONFIRM".into();
    assert!(!link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        drafts,
        0
    ));
    assert_eq!(link.house_panel().fields, current.fields);
    assert!(receiver.try_recv().is_err());
}

#[test]
fn house_list_window_sends_existing_list_intent() -> TestResult {
    let (link, mut receiver, outbox) = crate::play::play_channel();
    link.bevy_house_list_fixture();
    let expected = link.house_panel();
    let mut fields = expected.fields.clone();
    fields[4] = "02020202-0202-7202-8202-020202020202\n03030303-0303-7303-8303-030303030303".into();
    fields[6] = "CONFIRM".into();
    link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        fields,
        3,
    );
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("list intent".into());
    };
    assert_eq!((command.capability, command.kind), (49, 56));
    let intent = wire::decode_house_intent(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(intent.house, "oteryn:house.test");
    assert!(
        matches!(intent.action, wire::HouseAction::Acl { subowners: false, revision: 7, members, .. } if members.len() == 2)
    );
    // A response invalidates the old descriptor; it cannot submit a second mutation.
    link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        expected.fields.clone(),
        3,
    );
    assert!(receiver.try_recv().is_err());
    Ok(())
}

#[test]
fn house_browser_bid_sends_existing_auction_intent() -> TestResult {
    let (link, mut receiver, outbox) = crate::play::play_channel();
    link.bevy_house_list_fixture();
    let expected = link.house_panel();
    let mut fields = expected.fields.clone();
    fields[3] = "1250".into();
    link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        fields.clone(),
        2,
    );
    assert!(receiver.try_recv().is_err());
    let expected = link.house_panel();
    fields[6] = "CONFIRM".into();
    link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        fields,
        2,
    );
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("auction intent".into());
    };
    let intent = wire::decode_house_intent(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(intent.house, "oteryn:house.test");
    assert!(matches!(intent.action, wire::HouseAction::Bid(1250)));
    Ok(())
}

#[test]
fn entrance_map_keeps_the_edit_row_bound_while_a_bid_is_pending() -> TestResult {
    use crate::play::play_channel;

    let (link, mut commands, outbox) = play_channel();
    link.bevy_house_map_fixture();
    link.house_edit(3, "1250".into());
    link.house_edit(6, "CONFIRM".into());
    link.house_request(2);
    assert!(
        outbox
            .fixture_feature_command(commands.try_recv()?)
            .is_some()
    );
    let pending = link.house_panel();
    assert!(pending.model.pending.is_some());
    let mut drafts = pending.fields.clone();
    drafts[2] = "2".into();

    link.house_map(pending.activity_revision, &pending.model, drafts);
    let selected = link.house_panel();
    assert_eq!(
        selected.model.index + 1,
        selected.fields[2].parse::<usize>()?
    );
    assert_eq!(selected.model.index, 0);
    Ok(())
}

#[test]
fn polish_catalogue_and_controls_keep_confirmation_token_and_empty_page_hint() {
    use super::captions::{bid_question, caption};
    oteryn_client_ui::localization::with_language(Language::Pl, || {
        assert_eq!(caption("Transfer House"), "Przekaż dom");
        assert_eq!(caption("No houses found."), "Nie znaleziono domów.");
        // Every word above and in the list has its own text.
        for en in rows::STATES.into_iter().chain(rows::SORTS) {
            assert_ne!(caption(en), en);
        }
        let question = bid_question("Demon Tower", 1_000, 100_000);
        for part in ["„Demon Tower”", "1,000", "100,000"] {
            assert!(question.contains(part), "{part} is missing in {question}");
        }
    });
}
