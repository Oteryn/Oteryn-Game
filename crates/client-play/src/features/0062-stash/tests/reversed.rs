//! Stash pages listed from the end.
use super::*;

#[tokio::test]
async fn reversed_mutation_rediscovers_the_grown_end() -> Result<(), Error> {
    let (link, mut incoming, outbox) = play_channel();
    let item = oteryn_session::ItemEntry {
        handle: 1u64.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        appearance_id: 0,
        sub_type: 0,
    };
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.reverse = true;
        m.stash.last_server_page = Some(3);
        m.stash.carried = vec![item];
    }
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        reverse_pages: true,
        carried: Some(item),
        ..Default::default()
    };
    link.stash_request(Intent::Stow(item.handle));
    let response = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(response.reply.transaction, Some([8; 16]));
    assert_eq!(link.stash_panel().last_server_page, Some(4));
    assert_eq!(response.reply.page, 0);
    assert_eq!(response.reply.rows[0].handle, [5; 16]);
    Ok(())
}

#[tokio::test]
async fn reversed_withdrawal_preserves_receipt_on_failed_page_probe() -> Result<(), Error> {
    let (link, mut incoming, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.reverse = true;
        m.stash.last_server_page = Some(3);
        m.stash.rows = vec![stash::StashRow {
            handle: [4; 16],
            definition_key: "item.apple".into(),
            definition_revision: "r1".into(),
            quantity: 12,
            migration_required: false,
            marketable: None,
            stack_maximum: None,
        }];
    }
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        reverse_pages: true,
        fail_probe: true,
        ..Default::default()
    };
    link.stash_request(Intent::Withdraw { row: 0, amount: 12 });
    let response = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(response.reply.outcome, stash::StashOutcome::Committed);
    assert_eq!(response.reply.transaction, Some([9; 16]));
    assert_eq!(link.stash_panel().last_server_page, Some(3));
    assert!(!link.stash_panel().pending);

    peer.fail_probe = false;
    link.stash_request(Intent::Refresh);
    let refresh = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
    assert_eq!(refresh.reply.outcome, stash::StashOutcome::Opened);
    assert_eq!(link.stash_panel().last_server_page, Some(2));
    Ok(())
}

/// The rows on screen still belong to the filter and order before the refused one.
#[tokio::test]
async fn a_refused_filter_or_order_leaves_the_controls_of_the_shown_list() -> Result<(), Error> {
    use oteryn_client_ui::stash::Sort;
    let (link, mut incoming, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.query = "plum".into();
        m.stash.category = "fruit".into();
        m.stash.trader = "Rashid".into();
        m.stash.reverse = true;
        m.stash.last_server_page = Some(3);
    }
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        refuse: true,
        ..Default::default()
    };
    type Change = fn(&crate::play::PlayLink);
    // The peer reads only this filter, so the order changes run without one.
    let changes: [(&str, Change); 3] = [
        ("plum", |link| {
            link.stash_filter("apple".into(), "other".into(), "Sam".into());
        }),
        ("", |link| link.stash_sort()),
        ("", |link| link.stash_reverse()),
    ];
    for (query, change) in changes {
        crate::play::mailbox::lock(&outbox.0).stash.query = query.into();
        change(&link);
        let sent = link.stash_panel();
        assert!(sent.pending);
        let response = dispatch_registered_stash(&mut incoming, &outbox, &mut peer).await?;
        assert_eq!(response.status, CommandStatus::Rejected);
        let panel = link.stash_panel();
        assert_eq!(
            (
                panel.query.as_str(),
                panel.category.as_str(),
                panel.trader.as_str()
            ),
            (query, "fruit", "Rashid")
        );
        assert_eq!(
            (panel.sort, panel.reverse, panel.last_server_page),
            (Sort::Name, true, Some(3))
        );
        assert!(
            panel.preferences_edit > sent.preferences_edit,
            "the preferences keep the refused choice"
        );
        assert!(panel.feedback.is_some_and(|line| line.contains("refused")));
    }
    Ok(())
}

/// A repeated answer to the same command carries the same prices.
#[tokio::test]
async fn replayed_price_answers_are_shown() -> Result<(), Error> {
    let (link, _incoming, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&outbox.0);
        m.stash.selected = true;
        m.stash.open = true;
        m.stash.rows = vec![stash::StashRow {
            marketable: None,
            handle: [7; 16],
            definition_key: "item.apple".into(),
            definition_revision: "r1".into(),
            quantity: 12,
            migration_required: false,
            stack_maximum: None,
        }];
    }
    assert!(link.stash_request_prices(&link.stash_panel(), [7; 16], false));
    let serial = crate::play::mailbox::lock(&outbox.0).stash_price_serial;
    let mut peer = Peer {
        prices: true,
        replayed: true,
        ..Default::default()
    };
    outbox.stash_show_prices(&mut peer, [7; 16], serial).await?;
    let text = link.stash_price_feedback([7; 16]).ok_or("prices")?;
    assert!(text.contains("NPC buyback average: 15 gold"), "{text}");
    assert!(
        text.contains("30-day market average: no completed trades"),
        "{text}"
    );
    Ok(())
}
