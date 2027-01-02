//! The received mail behind the Inbox button of the depot window, over a real session.
use super::batch12_contents::{BACKPACK, join, shown, single, window};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, batch17_script::fault},
};
use oteryn_client_runtime::container_tree::ContainerViews;
use oteryn_session::{
    CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT, DepotAction, DepotIntent, DepotOutcome,
    DepotReply, DepotRequest,
    container_tree::{
        CAPABILITY_INBOX_CONTAINER_V1, COMMAND_TYPE_INBOX_CONTAINER_OPEN, ContainerViewOutcome,
    },
    encode_depot_request,
    test_support::wire::{
        CommandStatus,
        container_tree::{self, DELTA_TYPE_CONTAINER_VIEWS_V1, STATE_DOMAIN_CONTAINER_VIEWS},
        depot::encode_depot_reply,
    },
};

/// Opens the depot window with its keys at a locker of Thais with an empty first box.
fn at_the_locker(live: &mut Live) -> TestResult {
    live.client.wait("the depot of the session", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.depot_panel();
            panel.selected && panel.inbox_selected
        })
    })?;
    live.client.press_chord("Ctrl+Shift+L")?;
    let (id, asked) = live.request(COMMAND_TYPE_DEPOT_INTENT)?;
    let browse = DepotRequest::local(
        DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: DepotAction::Browse,
        },
        None,
    );
    assert_eq!(asked, encode_depot_request(browse).map_err(fault)?);
    let reply = DepotReply {
        outcome: DepotOutcome::Opened,
        town: Some(8),
        box_number: 1,
        page: 0,
        total: 0,
        entries: Vec::new(),
    };
    let reply = encode_depot_reply(&reply).map_err(fault)?;
    live.reply(id, CommandStatus::Accepted, &reply)?;
    live.client.option_reads("Depot box loaded")
}

/// The next command must be the one for the received mail; it names nothing.
fn inbox(live: &mut Live) -> TestResult<u64> {
    live.client
        .option_press("Inbox", |app| button_captioned(app, "Inbox"))?;
    let (id, asked) = live.request(COMMAND_TYPE_INBOX_CONTAINER_OPEN)?;
    assert!(asked.is_empty(), "{asked:?}");
    Ok(id)
}

/// `routing/inbox_container.rs` of the dispatch refuses with an empty payload, answers with an
/// outcome, and sends the opened view as the change of domain 14.
#[test]
fn the_inbox_button_opens_the_received_mail_and_a_refusal_keeps_the_depot_open() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let backpack = window(4, BACKPACK, single(&[11])?)?;
            let mut live = join(
                size,
                // The received mail stands on the depot, the stash, mail and inscriptions.
                &[
                    CAPABILITY_DEPOT_V1,
                    62,
                    115,
                    511,
                    CAPABILITY_INBOX_CONTAINER_V1,
                ],
                vec![backpack.clone()],
            )?;
            at_the_locker(&mut live)?;

            let id = inbox(&mut live)?;
            live.reply(id, CommandStatus::Rejected, &[])?;
            live.client
                .option_reads("The server refused the container request")?;
            let id = inbox(&mut live)?;
            let full =
                container_tree::encode_container_view_result(ContainerViewOutcome::TooManyViews);
            live.reply(id, CommandStatus::Accepted, &full)?;
            live.client.option_reads("Too many containers are open")?;
            assert!(shown(&mut live.client.app, 5).is_empty());

            let id = inbox(&mut live)?;
            let mail = window(5, 300, single(&[31, 32])?)?;
            let mail_handle = mail.container_handle;
            let views = container_tree::encode_container_views(&ContainerViews {
                views: vec![backpack, mail],
            })
            .map_err(fault)?;
            live.server.push(
                STATE_DOMAIN_CONTAINER_VIEWS,
                1,
                DELTA_TYPE_CONTAINER_VIEWS_V1,
                &views,
            )?;
            let opened = container_tree::encode_container_view_result(ContainerViewOutcome::Opened);
            live.reply(id, CommandStatus::Accepted, &opened)?;
            live.client.wait("the received mail alone", |app| {
                shown(app, 5) == [31, 32]
                    && shown(app, 4) == [11]
                    && Live::play(app).is_some_and(|play| {
                        !play.link.depot_panel().open
                            && play.link.container_panel().insertion_locked(mail_handle)
                    })
            })?;
            let world = live.client.app.world_mut();
            let mut count = 0;
            for (slot, border) in world
                .query::<(&super::super::Slot, &bevy::prelude::BorderColor)>()
                .iter(world)
            {
                if matches!(
                    slot.location,
                    super::super::Location::Container { view: 5, .. }
                ) {
                    count += 1;
                    assert!(slot.destination.is_none());
                    assert_eq!(
                        *border,
                        bevy::prelude::BorderColor::all(super::super::view::LOCKED_BORDER)
                    );
                }
            }
            assert!(count >= 2);
        }
        Ok(())
    })
}
