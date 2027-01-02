use super::{
    lane01_marks_tests::{Error, scenario},
    run_session,
};
use crate::play::{play_channel, tests::tests_audit::wire_admission};
use oteryn_protocol_oteryn::{self as wire, house, refusal_detail};
use oteryn_session::{read_frame, write_frame};

const TOWN: &str = "oteryn:content.area.city.thais";
const HOUSE: &str = "oteryn:house.thais.test_row";

#[cfg_attr(not(bevy_shell), test)]
pub fn registered_house_negotiated_refusal_detail_reaches_panel() -> Result<(), Error> {
    scenario(house_refusal(true, true, 3, false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn registered_house_legacy_refusal_and_unselected_detail() -> Result<(), Error> {
    scenario(async {
        house_refusal(false, false, 3, false).await?;
        house_refusal(false, true, 3, false).await
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn house_issued_bid_acl_and_guild_mutations_reach_login_advice() -> Result<(), Error> {
    scenario(async {
        for action in [2, 3, 16, 17, 19] {
            house_refusal(false, false, action, true).await?;
        }
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn issued_house_ownership_change_reaches_login_advice() -> Result<(), Error> {
    use oteryn_client_runtime::house::house_sale as sale;
    const OWNED_HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, sale::CAPABILITY], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.house_panel().model.selected {
            tokio::task::yield_now().await;
        }
        link.house_move_out_open();
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, sale::COMMAND);
        assert_eq!(
            sale::decode_request(query.payload)
                .map_err(|e| format!("{e:?}"))?
                .action,
            0
        );
        let now = 1_800_000_000_000;
        let page = sale::encode_reply(&sale::HouseSaleReply {
            now_unix_ms: now,
            has_more: false,
            rows: vec![sale::HouseSaleRow {
                house: OWNED_HOUSE.into(),
                name: "Harbour Home".into(),
                revision: 7,
                owner: "Elara Vale".into(),
                recipient: String::new(),
                transfer_state: 0,
                due_at_unix_ms: 0,
                price: 0,
                rent: 50,
                allowed: 1 << 3,
                move_out_state: 0,
            }],
        })
        .map_err(|e| format!("{e:?}"))?;
        house_response(&mut peer, 41, query.command_id, &page).await?;
        while link.house_ownership_panel().model.row().is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let review = link.house_ownership_review(
            3,
            [
                "Mira Vale".into(),
                oteryn_client_ui::house::format_ownership_date(now + 172_800_000),
                "200".into(),
            ],
        )?;
        link.house_ownership_confirm(review, true);
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, sale::COMMAND);
        let change = sale::decode_request(command.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            (
                change.action,
                change.house.as_str(),
                change.expected_revision
            ),
            (3, OWNED_HOUSE, 7)
        );
        drop(peer);
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(
            status.contains("Check the house before repeating the action."),
            "ownership advice missing: {status:?}"
        );
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn accepted_house_bid_refreshes_the_live_catalogue_from_the_shell() -> Result<(), Error> {
    scenario(house_refusal(false, false, 2, false))
}

async fn house_refusal(
    negotiated: bool,
    with_detail: bool,
    action: usize,
    lose_reply: bool,
) -> Result<(), Error> {
    let mut caps = vec![6, 49];
    let detail_caps = [
        refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
        refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    ];
    if negotiated {
        caps.extend(detail_caps);
    }
    if matches!(action, 16 | 17 | 19) {
        caps.push(515);
        caps.sort_unstable();
    }
    let (session, mut peer) = wire_admission(1, &caps, None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while !link.house_panel().model.selected {
        tokio::task::yield_now().await;
    }
    link.house_world("01010101-0101-7101-8101-010101010101");
    link.house_edit(1, TOWN.into());
    link.house_request(0);
    let frame = read_frame(&mut peer).await?;
    let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(query.command_type, 57);
    let row = house::HouseSummary {
        details: None,
        house: HOUSE.into(),
        kind: house::HouseKind::PrivateHouse,
        state: 1,
        rent: 1000,
        revision: 4,
        acl_revision: 3,
        owned: action != 2,
        move_out_ms: None,
        price: 0,
        ends_ms: None,
        own_maximum: None,
    };
    let page = house::encode_house_page(std::slice::from_ref(&row), None, true)
        .map_err(|error| format!("{error:?}"))?;
    house_response(&mut peer, 41, query.command_id, &page).await?;
    while link.house_panel().model.page.rows.is_empty() && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    link.house_edit(2, "1".into());
    link.house_edit(4, "02020202-0202-7202-8202-020202020202".into());
    link.house_edit(6, "CONFIRM".into());
    link.house_edit(3, "100".into());
    link.house_edit(5, "100 200 7".into());
    link.house_edit(7, "@Silver Blades".into());
    link.house_request(action);
    let frame = read_frame(&mut peer).await?;
    let mutation = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        mutation.command_type,
        if matches!(action, 16 | 17) { 6252 } else { 56 }
    );
    if lose_reply {
        drop(peer);
        task.await?;
        #[cfg(bevy_shell)]
        {
            let status = crate::play::test_window::offline_training_logout_status(link)?;
            assert!(
                status.contains("Check the house before repeating the action."),
                "House action {action} loss advice missing from {status:?}"
            );
        }
        return Ok(());
    }
    let detail = refusal_detail::RefusalDetail::NotHouseOwner;
    let mut body = if action == 2 {
        house::encode_house_result(house::HouseDisposition::Ok, 5)
    } else if with_detail {
        house::encode_house_result(house::HouseDisposition::Rejected, 0)
    } else {
        house::encode_house_result(house::HouseDisposition::Conflict, 4)
    };
    if with_detail {
        refusal_detail::append_command_refusal_detail(&mut body, &detail_caps, detail);
    }
    house_response(&mut peer, 42, mutation.command_id, &body).await?;
    while link.house_panel().model.pending.is_some() && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    #[cfg(bevy_shell)]
    if action == 2 {
        let link = link.fixture_house_bid_refresh()?;
        let frame = read_frame(&mut peer).await?;
        let refresh = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(refresh.command_type, house::COMMAND_TYPE_HOUSE_QUERY);
        assert_eq!(refresh.payload, query.payload);
        let row = house::HouseSummary {
            price: 50,
            own_maximum: Some(100),
            ..row
        };
        let page =
            house::encode_house_page(&[row], None, true).map_err(|error| format!("{error:?}"))?;
        house_response(&mut peer, 43, refresh.command_id, &page).await?;
        while link.house_panel().model.pending.is_some() && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let panel = link.house_panel();
        let row = panel
            .model
            .page
            .rows
            .first()
            .ok_or("refreshed catalogue row")?;
        assert_eq!((row.price, row.maximum), (50, Some(100)));
        drop(link);
        task.await?;
        return Ok(());
    }
    if negotiated {
        assert_eq!(
            link.house_panel().model.feedback,
            detail.reference_message(),
            "registered House refusal must show the negotiated detail"
        );
        assert!(!task.is_finished());
    } else if with_detail {
        task.await?;
        assert!(
            std::iter::from_fn(|| link.poll())
                .any(|event| matches!(event, crate::play::PlayEvent::Ended(_)))
        );
        return Ok(());
    } else {
        assert_eq!(
            link.house_panel().model.feedback,
            "The server refused the action: catalogue changed; refresh before retrying"
        );
        assert!(!task.is_finished());
    }
    drop(link);
    task.await?;
    Ok(())
}

async fn house_response(
    peer: &mut tokio::io::DuplexStream,
    sequence: u64,
    command_id: u64,
    body: &[u8],
) -> Result<(), Error> {
    let frame =
        wire::encode_command_result(1, sequence, command_id, wire::CommandStatus::Accepted, body)?;
    write_frame(peer, &frame).await?;
    Ok(())
}

#[derive(Clone, Copy)]
enum ImbueOutcome {
    Malformed,
    Success,
    #[cfg(bevy_shell)]
    Lost,
}

#[cfg_attr(not(bevy_shell), test)]
pub fn imbue_accepted_reply_must_match_the_reserved_action() -> Result<(), Error> {
    use oteryn_client_ui::imbue::Intent;
    scenario(async {
        for intent in [Intent::Apply, Intent::Clear, Intent::Refresh] {
            imbue_reply(intent, ImbueOutcome::Malformed).await?;
        }
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn imbue_successful_apply_and_clear_invalidate_the_quote() -> Result<(), Error> {
    use oteryn_client_ui::imbue::Intent;
    scenario(async {
        for intent in [Intent::Apply, Intent::Clear] {
            imbue_reply(intent, ImbueOutcome::Success).await?;
        }
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn imbue_issued_apply_and_clear_losses_reach_login_advice() -> Result<(), Error> {
    use oteryn_client_ui::imbue::Intent;
    scenario(async {
        for intent in [Intent::Apply, Intent::Clear] {
            imbue_reply(intent, ImbueOutcome::Lost).await?;
        }
        Ok(())
    })
}

async fn imbue_reply(
    intent: oteryn_client_ui::imbue::Intent,
    outcome: ImbueOutcome,
) -> Result<(), Error> {
    use oteryn_client_ui::imbue::{Intent, imbuement as imbue};
    use std::{num::NonZeroU64, time::Duration};
    let (session, mut peer) = wire_admission(1, &[4, 6, 68], None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while !link.imbue_panel().selected {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let item = wire::item_view::ItemEntry {
        handle: NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        appearance_id: 1,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let inventory =
        wire::item_view::encode_character_inventory(&wire::item_view::CharacterInventory {
            main_backpack: Some(wire::item_view::ItemEntry {
                handle: NonZeroU64::MAX,
                ..item
            }),
            entries: vec![item],
            equipment: vec![],
        })
        .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 41, 9, 1, 2, 1, &inventory)?,
    )
    .await?;
    while link.imbue_carried_items().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    link.imbue_item(item.handle);
    link.open_imbue();
    let frame = read_frame(&mut peer).await?;
    let mut request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(request.command_type, 85);
    let window = imbue::ImbuementWindow {
        slot_count: 1,
        applied: if intent == Intent::Clear {
            vec![imbue::AppliedImbuement {
                slot: 0,
                family: 1,
                tier: 1,
                remaining_ms: 5000,
            }]
        } else {
            vec![]
        },
        offers: vec![imbue::ImbuementOffer {
            family: 2,
            tier: 1,
            gold: 100,
            requires_premium: false,
        }],
        clear_gold: 10,
    };
    let reply_body = |window| {
        imbue::encode_imbuement_reply(&imbue::ImbuementReply {
            result: imbue::ImbuementResult::Ok,
            window,
        })
        .map_err(|error| format!("{error:?}"))
    };
    let mut seq = 42;
    let next_frame;
    if intent != Intent::Refresh {
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                seq,
                request.command_id,
                wire::CommandStatus::Accepted,
                &reply_body(Some(window.clone()))?,
            )?,
        )
        .await?;
        while link.imbue_panel().window.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if intent == Intent::Clear {
            assert!(link.imbue_dispatch_bound(
                &link.imbue_panel(),
                crate::play::feature_0068_imbue::input::ImbueViewAction::Request(intent)
            ));
        } else {
            link.imbue_request(intent);
        }
        next_frame = read_frame(&mut peer).await?;
        request = wire::decode_wire_envelope(&next_frame)?.client_command(1)?;
        assert_eq!(request.command_type, 85);
        let expected = if intent == Intent::Apply {
            imbue::ImbuementAction::Apply {
                slot: 0,
                imbuement: 0,
            }
        } else {
            imbue::ImbuementAction::Clear { slot: 0 }
        };
        assert_eq!(
            imbue::decode_imbuement_request(request.payload)
                .map_err(|error| format!("{error:?}"))?
                .action,
            expected
        );
        seq += 1;
    }
    #[cfg(bevy_shell)]
    if matches!(outcome, ImbueOutcome::Lost) {
        drop(peer);
        task.await?;
        assert!(link.imbue_panel().window.is_none());
        #[cfg(bevy_shell)]
        {
            let status = crate::play::test_window::offline_training_logout_status(link)?;
            assert!(
                status.contains("Check the item before trying the imbuement again."),
                "{intent:?} loss advice missing from {status:?}"
            );
        }
        return Ok(());
    }
    let body = reply_body(
        (matches!(outcome, ImbueOutcome::Malformed) && intent != Intent::Refresh).then_some(window),
    )?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            seq,
            request.command_id,
            wire::CommandStatus::Accepted,
            &body,
        )?,
    )
    .await?;
    if matches!(outcome, ImbueOutcome::Malformed) {
        let end = tokio::time::timeout(Duration::from_secs(1), task).await;
        assert!(
            end.is_ok(),
            "accepted wrong-action {intent:?} reply must end play"
        );
        end??;
        assert!(link.imbue_panel().window.is_none());
        #[cfg(bevy_shell)]
        {
            let status = crate::play::test_window::offline_training_logout_status(link)?;
            assert_eq!(
                status.contains("Check the item before trying the imbuement again."),
                intent != Intent::Refresh,
                "wrong-action {intent:?} advice in {status:?}"
            );
        }
    } else {
        while link.imbue_panel().pending {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let panel = link.imbue_panel();
        assert!(panel.refresh_required && panel.window.is_none());
        drop(link);
        task.await?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn single_item_move_loss_reaches_login_advice() -> Result<(), Error> {
    use oteryn_client_ui::inventory::movement::DragItem;
    use std::{num::NonZeroU64, time::Duration};
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while link.inventory_panel().inventory.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(link.item_drag_begin(DragItem {
            handle: NonZeroU64::MIN,
            count: 1,
            equipped: false
        }));
        link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::MainBackpack));
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 9);
        drop(peer);
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(
            status.contains("Check both locations before moving the item again."),
            "single move loss advice missing from {status:?}"
        );
        Ok(())
    })
}

#[test]
fn browse_cannot_borrow_a_single_move_reservation_during_immediate_refusal() -> Result<(), Error> {
    use oteryn_client_ui::inventory::movement::DragItem;
    use std::{num::NonZeroU64, time::Duration};
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6, 12, 14, 18, 230], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.browse_field_panel().selected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(link.item_drag_begin(DragItem {
            handle: NonZeroU64::MIN,
            count: 1,
            equipped: false
        }));
        link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::MainBackpack));
        let frame = read_frame(&mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(request.command_type, 9);
        link.browse_field_move(
            NonZeroU64::MAX,
            oteryn_session::ItemMoveDestination::MainBackpack,
        );
        let outcome = wire::item_view::ItemMoveOutcome::NotOwner;
        let payload = wire::item_view::encode_item_move_result(outcome)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                request.command_id,
                wire::CommandStatus::Accepted,
                &payload,
            )?,
        )
        .await?;
        while link.item_movement().pending {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let expected = oteryn_client_runtime::inventory::feedback(Some(
            oteryn_client_runtime::inventory::MoveResponse {
                outcome,
                detail: None,
            },
        ));
        assert_eq!(link.item_movement().feedback, Some(expected));
        assert!(
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut peer))
                .await
                .is_err(),
            "competing browse move must send zero frames after an immediate typed refusal"
        );
        assert!(!link.browse_field_panel().pending);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn container_bulk_loss_retains_confirmed_prefix_and_sends_no_third_move() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) =
            super::lane01_marks_tests::container_wire(&[4, 6, 12, 14]).await?;
        assert!(link.container_activate(0));
        assert!(link.container_move_all_to(1));
        let frame = read_frame(&mut peer).await?;
        let first = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(first.command_type, 9);
        let body =
            wire::item_view::encode_item_move_result(wire::item_view::ItemMoveOutcome::Moved)
                .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                42,
                first.command_id,
                wire::CommandStatus::Accepted,
                &body,
            )?,
        )
        .await?;
        let frame = read_frame(&mut peer).await?;
        let second = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(second.command_type, 9);
        assert_eq!(second.command_id, first.command_id + 1);
        let error = wire::FoundationProtocolError::MalformedFrame;
        write_frame(&mut peer, &wire::encode_protocol_error(error, 1)?).await?;
        task.await?;
        assert!(matches!(read_frame(&mut peer).await,
            Err(oteryn_session::SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof));
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(
            status.contains("Moved 1. 2 remaining."),
            "confirmed bulk prefix missing from {status:?}"
        );
        assert!(status.contains("Check both locations before moving the item again."));
        Ok(())
    })
}
