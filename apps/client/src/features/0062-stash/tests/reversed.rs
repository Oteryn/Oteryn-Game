//! Stash pages listed from the end.
use super::*;

#[tokio::test]
async fn reversed_mutation_rediscovers_end_on_a_nonzero_page() -> Result<(), Error> {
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
        m.stash.page = 1;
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
    assert_eq!(response.reply.page, 1);
    assert_eq!(response.reply.rows[0].handle, [4; 16]);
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
