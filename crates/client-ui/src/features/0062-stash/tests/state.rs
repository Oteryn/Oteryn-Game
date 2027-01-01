use super::*;
use oteryn_client_runtime::stash::CommandStatus;

fn reply(outcome: stash::StashOutcome) -> StashResponse {
    StashResponse {
        status: CommandStatus::Accepted,
        reply: stash::StashReply {
            outcome,
            stowed_quantity: 0,
            transaction: None,
            page: 2,
            has_more: true,
            rows: vec![stash::StashRow {
                handle: [1; 16],
                definition_key: "item.apple".into(),
                definition_revision: "r1".into(),
                quantity: 7,
                migration_required: false,
                marketable: None,
                stack_maximum: None,
            }],
        },
    }
}

#[test]
fn browse_and_withdraw_use_server_rows_and_render_refusals() -> Result<(), &'static str> {
    let mut panel = StashPanel {
        selected: true,
        ..StashPanel::default()
    };
    let browse = request(&mut panel, Intent::Refresh).ok_or("browse command")?;
    assert_eq!(
        stash::decode_stash_query(&browse.payload)
            .map_err(|_| "browse payload")?
            .0
            .action,
        stash::StashAction::Browse
    );
    apply_result(&mut panel, &reply(stash::StashOutcome::Opened));
    let withdraw =
        request(&mut panel, Intent::Withdraw { row: 0, amount: 3 }).ok_or("withdraw command")?;
    assert_eq!(
        stash::decode_stash_query(&withdraw.payload)
            .map_err(|_| "withdraw payload")?
            .0
            .action,
        stash::StashAction::Withdraw {
            row: [1; 16],
            amount: 3
        }
    );
    apply_result(&mut panel, &reply(stash::StashOutcome::Insufficient));
    assert!(panel_text(&panel).contains("not have enough"));
    assert!(panel_text(&panel).contains("item.apple"));
    Ok(())
}

#[test]
fn stow_rejects_handles_not_in_the_visible_carried_picker() {
    let mut panel = StashPanel {
        selected: true,
        ..Default::default()
    };
    assert!(request(&mut panel, Intent::Stow(std::num::NonZeroU64::MIN)).is_none());
    assert!(!panel.pending);
}

#[test]
fn stow_preflight_refuses_only_known_unstackable_appearances() {
    let mut panel = StashPanel {
        selected: true,
        ..Default::default()
    };
    assert!(!refuse_unstackable(&mut panel, None));
    assert!(!refuse_unstackable(&mut panel, Some(true)));
    assert_eq!(panel.feedback, None);
    assert!(refuse_unstackable(&mut panel, Some(false)));
    assert_eq!(
        panel.feedback.as_deref(),
        Some("Only stackable items can be stowed in the Supply Stash.")
    );
    assert!(!panel.pending);
}

#[test]
fn visible_carried_selection_stows_the_server_handle_and_blocks_repeated_input()
-> Result<(), &'static str> {
    let item = oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let mut panel = StashPanel {
        selected: true,
        carried: vec![item],
        ..Default::default()
    };
    let handle = panel.carried[0].handle;
    let command = request(&mut panel, Intent::Stow(handle)).ok_or("stow command")?;
    assert_eq!(
        stash::decode_stash_query(&command.payload)
            .map_err(|_| "payload")?
            .0
            .action,
        stash::StashAction::Stow(item.handle)
    );
    assert!(request(&mut panel, Intent::Stow(item.handle)).is_none());
    apply_result(&mut panel, &reply(stash::StashOutcome::Unsupported));
    assert!(panel_text(&panel).contains("cannot be stowed"));
    panel.carried.clear();
    assert!(request(&mut panel, Intent::Stow(item.handle)).is_none());
    panel.actions_selected = true;
    let visible = prepare_request_with_visible(&mut panel, Intent::Stow(item.handle), Some(item))
        .ok_or("visible stack")?;
    assert_eq!(
        stash::decode_stash_query(&visible.payload)
            .map_err(|_| "visible payload")?
            .0
            .action,
        stash::StashAction::Stow(item.handle)
    );
    assert!(
        prepare_request_with_visible(
            &mut panel,
            Intent::Stow(std::num::NonZeroU64::MAX),
            Some(item)
        )
        .is_none()
    );
    assert!(
        prepare_request_with_visible(&mut panel, Intent::StowMatching(item.handle), Some(item))
            .is_none()
    );
    assert!(
        prepare_request_with_visible(
            &mut panel,
            Intent::StowQuantity {
                handle: item.handle,
                amount: 1
            },
            Some(item)
        )
        .is_none()
    );
    assert!(panel.carried.is_empty());
    panel.selected = false;
    panel.carried.push(item);
    assert!(request(&mut panel, Intent::Stow(item.handle)).is_none());
    Ok(())
}

#[test]
fn carried_click_rejects_a_changed_projection_and_invalid_row() {
    let item = oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let mut panel = StashPanel {
        carried: vec![item],
        ..Default::default()
    };
    assert_eq!(
        carried_intent(&panel, &[item], 0),
        Some(Intent::Stow(item.handle))
    );
    assert_eq!(carried_intent(&panel, &[item], 1), None);
    panel.carried.clear();
    assert_eq!(carried_intent(&panel, &[item], 0), None);
}

#[test]
fn filtered_sorted_stash_withdraws_the_displayed_server_handle() -> Result<(), &'static str> {
    let mut panel = StashPanel {
        selected: true,
        query: "APPLE".into(),
        sort: Sort::Stock,
        ..Default::default()
    };
    for (handle, key, quantity) in [
        (1, "item.apple", 2),
        (2, "item.pear", 90),
        (3, "item.apple.green", 7),
    ] {
        panel.rows.push(stash::StashRow {
            handle: [handle; 16],
            definition_key: key.into(),
            definition_revision: "r1".into(),
            quantity,
            migration_required: false,
            marketable: None,
            stack_maximum: None,
        });
    }
    assert_eq!(visible_rows(&panel), vec![2, 0]);
    let intent = visible_withdraw(&panel, 0, 3).ok_or("visible selection")?;
    let command = request(&mut panel, intent).ok_or("withdraw")?;
    assert_eq!(
        stash::decode_stash_query(&command.payload)
            .map_err(|_| "wire")?
            .0
            .action,
        stash::StashAction::Withdraw {
            row: [3; 16],
            amount: 3
        }
    );
    panel.pending = false;
    panel.query = "no match".into();
    assert!(visible_withdraw(&panel, 0, 1).is_none());
    assert!(panel_text(&panel).contains("No matching items"));
    Ok(())
}

#[test]
fn stash_search_and_sort_reach_the_server_before_pagination() -> Result<(), &'static str> {
    let mut panel = StashPanel {
        selected: true,
        ..Default::default()
    };
    let unfiltered = request(&mut panel, Intent::Refresh).ok_or("browse")?;
    panel.pending = false;
    panel.query = "apple".into();
    panel.sort = Sort::Stock;
    let filtered = request(&mut panel, Intent::Refresh).ok_or("filtered browse")?;
    assert_ne!(
        unfiltered.payload, filtered.payload,
        "global filters must travel to the server, not only hide rows on a page"
    );
    Ok(())
}

#[test]
fn invalid_stash_filter_is_reported_without_sending_a_command() {
    let mut panel = StashPanel {
        selected: true,
        query: "x".repeat(129),
        ..Default::default()
    };
    assert!(request(&mut panel, Intent::Filter).is_none());
    assert!(!panel.pending);
    assert!(
        panel
            .feedback
            .as_deref()
            .is_some_and(|message| message.contains("128 UTF-8 bytes"))
    );
}

/// The pages of the server are one list for the player, also after something was taken from it.
#[test]
fn pages_make_one_list_that_a_withdrawal_changes_in_place() -> Result<(), &'static str> {
    let answer = |page: u8, names: &[&str], outcome| {
        let mut answer = reply(outcome);
        answer.reply.page = page.into();
        answer.reply.has_more = page < 2;
        answer.reply.rows = (page * 2..)
            .zip(names)
            .map(|(id, name)| stash::StashRow {
                marketable: None,
                handle: [id; 16],
                definition_key: (*name).into(),
                definition_revision: "r1".into(),
                quantity: 7,
                migration_required: false,
                stack_maximum: None,
            })
            .collect();
        answer
    };
    let names = |panel: &StashPanel| -> Vec<String> {
        panel
            .rows
            .iter()
            .map(|row| row.definition_key.clone())
            .collect()
    };
    let page = |command: StashCommand| {
        stash::decode_stash_query(&command.payload).map(|(intent, _)| intent.page)
    };
    let (opened, committed) = (stash::StashOutcome::Opened, stash::StashOutcome::Committed);
    let mut panel = StashPanel {
        selected: true,
        ..Default::default()
    };
    request(&mut panel, Intent::Refresh).ok_or("open")?;
    apply_result(&mut panel, &answer(0, &["a", "b"], opened));
    for (number, rows) in [(1, ["c", "d"]), (2, ["e", "f"])] {
        panel.feedback = Some("kept".into());
        let more = request_more(&mut panel).ok_or("more")?;
        assert_eq!(page(more), Ok(u32::from(number)));
        apply_result(&mut panel, &answer(number, &rows, opened));
        assert_eq!(panel.feedback.as_deref(), Some("kept"));
    }
    assert_eq!(names(&panel), ["a", "b", "c", "d", "e", "f"]);
    assert!(request_more(&mut panel).is_none(), "the list has an end");

    // Part of a stack: the list stays. The whole stack: the later rows move up.
    let taken = Intent::Withdraw { row: 2, amount: 1 };
    let command = request(&mut panel, taken).ok_or("withdraw")?;
    assert_eq!(page(command), Ok(1));
    apply_result(&mut panel, &answer(1, &["c", "d"], committed));
    assert_eq!(names(&panel), ["a", "b", "c", "d", "e", "f"]);
    request(&mut panel, taken).ok_or("withdraw")?;
    apply_result(&mut panel, &answer(1, &["d", "e"], committed));
    assert_eq!(names(&panel), ["a", "b", "d", "e"]);
    assert!(panel.has_more && !panel.stale);

    // By quantity the changed stack may stand on an earlier page now.
    panel.sort = Sort::Stock;
    request(&mut panel, taken).ok_or("withdraw")?;
    apply_result(&mut panel, &answer(1, &["e", "f"], committed));
    assert!(panel.stale);
    let again = request_more(&mut panel).ok_or("read anew")?;
    assert_eq!(page(again), Ok(0));
    apply_result(&mut panel, &answer(0, &["d", "a"], opened));
    assert_eq!(names(&panel), ["d", "a"]);
    assert!(!panel.stale);

    // A refused page is not asked for without end.
    request_more(&mut panel).ok_or("more")?;
    let mut refused = answer(1, &[], opened);
    refused.status = CommandStatus::Rejected;
    apply_result(&mut panel, &refused);
    assert_eq!(names(&panel), ["d", "a"]);
    assert!(request_more(&mut panel).is_none());
    Ok(())
}

/// The next page as the window asks for it: the message on screen stays.
fn request_more(panel: &mut StashPanel) -> Option<StashCommand> {
    let command = prepare_request(panel, Intent::Next)?;
    panel.pending = true;
    Some(command)
}
