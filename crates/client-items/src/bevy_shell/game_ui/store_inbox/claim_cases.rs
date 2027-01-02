use super::*;

#[test]
fn cyclo3_inbox_page_repeat_ignores_an_unrelated_queued_intent() -> TestResult {
    use oteryn_client_ui::cyclopedia_character::Intent;

    let (mut app, mut rx, outbox) = fixture(true)?;
    outbox.bevy_cyclopedia_initialize(true, true, false);
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    let page = |offset| Page {
        offset,
        total: 48,
        rows: (0..24)
            .map(|index| Row {
                definition: format!("oteryn:item/test-{index:02}"),
                quantities: [0, 0, 0, 1],
            })
            .collect(),
    };
    reply(&outbox, page(0))?;
    app.update();
    click(&mut app, Kind::Next)?;
    let PlayCommand::Feature(first) = outbox.poll_cyclopedia_command(&mut rx)? else {
        return Err("expected first Next command".into());
    };
    assert_eq!(first.payload, [130, 24, 0]);
    assert!(outbox.bevy_start_cyclopedia_exchange(&first));
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_character_request(Intent::OwnVocation)
    );
    click(&mut app, Kind::Next)?;
    reply(&outbox, page(24))?;
    assert_eq!(request(&outbox, &mut rx)?, [1, 0, 0, 20]);
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    let extra = outbox.poll_cyclopedia_command(&mut rx);
    assert!(
        extra.is_err(),
        "repeat was sent after the queued vocation: {extra:?}"
    );
    Ok(())
}

#[test]
fn cyclo3_inbox_open_before_store_selection_loads_claims_after_admission() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    assert!(rx.try_recv().is_err());

    outbox.bevy_store_initialize();
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "play tick")?;
    }
    assert!(
        matches!(store_command(&mut rx), Ok((186, payload)) if payload == wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "Claim item 42"));
    Ok(())
}

#[test]
fn cyclo3_store_only_inbox_can_refresh_claims() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(false)?;
    outbox.bevy_store_initialize();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_inbox_set_open(true);
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    let refresh = button(&mut app, Kind::Refresh)?;
    assert!(app.world().get::<InteractionDisabled>(refresh).is_none());
    click(&mut app, Kind::Refresh)?;
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(2), 43));
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "Claim item 43"));
    assert!(outbox.poll_cyclopedia_command(&mut rx).is_err());
    Ok(())
}

#[test]
fn cyclo3_claim_receipt_refreshes_the_separate_inbox_quantity_summary() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    outbox.bevy_store_initialize();
    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.store_inbox_set_open(false);
        link.store_inbox_set_open(true);
    }
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 1,
            rows: vec![Row {
                definition: "oteryn:item/test".into(),
                quantities: [0, 0, 0, 1],
            }],
        },
    )?;
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "oteryn:item/test × 1")
    );

    click(&mut app, Kind::Claim(0))?;
    let (kind, payload) = store_command(&mut rx)?;
    assert_eq!(kind, wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    let claim = wire::decode_inbox_claim_request(&payload).map_err(|error| format!("{error:?}"))?;
    item_reply(
        &outbox,
        wire::encode_claim_receipt(&wire::StoreClaimReceipt {
            operation_id: inbox_key(2),
            fulfilment_unit_id: claim.fulfilment_unit_id,
            result: wire::StoreClaimCode::Committed,
            recovery_generation: 1,
            decided_at_unix_ms: 1,
        })
        .map_err(|error| format!("{error:?}"))?,
    );
    let refresh = request(&outbox, &mut rx);
    assert!(
        matches!(&refresh, Ok(payload) if payload == &[130, 0, 0]),
        "claim receipt did not refresh the quantity summary: {refresh:?}"
    );
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    app.update();
    assert!(
        !texts(&mut app)
            .iter()
            .any(|text| text == "oteryn:item/test × 1")
    );
    assert!(button(&mut app, Kind::Claim(0)).is_err());
    Ok(())
}

#[test]
fn pr3822_claim_receipt_preserves_a_queued_summary_next() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    outbox.bevy_store_initialize();
    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.store_inbox_set_open(false);
        link.store_inbox_set_open(true);
    }
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    let page = |offset| Page {
        offset,
        total: 25,
        rows: (offset..25)
            .take(24)
            .map(|index| Row {
                definition: format!("oteryn:item/test-{index:02}"),
                quantities: [0, 0, 0, 1],
            })
            .collect(),
    };
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    reply(&outbox, page(0))?;
    app.update();

    click(&mut app, Kind::Claim(0))?;
    let (kind, payload) = store_command(&mut rx)?;
    assert_eq!(kind, wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    let claim = wire::decode_inbox_claim_request(&payload).map_err(|e| format!("{e:?}"))?;
    click(&mut app, Kind::Next)?;
    item_reply(
        &outbox,
        wire::encode_claim_receipt(&wire::StoreClaimReceipt {
            operation_id: inbox_key(2),
            fulfilment_unit_id: claim.fulfilment_unit_id,
            result: wire::StoreClaimCode::Committed,
            recovery_generation: 1,
            decided_at_unix_ms: 1,
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    assert_eq!(request(&outbox, &mut rx)?, [130, 24, 0]);
    reply(&outbox, page(24))?;
    let extra = outbox.poll_cyclopedia_command(&mut rx);
    if let Ok(PlayCommand::Feature(command)) = &extra {
        assert_eq!(
            command.payload,
            [130, 24, 0],
            "receipt refresh restored an old page"
        );
        reply(&outbox, page(24))?;
    }
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|line| line.contains("Summary entries 25–25 of 25"))
    );
    Ok(())
}
