use super::*;
#[test]
fn player_trade_book_capacity_and_identity_boundaries() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::{
        ITEM_VIEW_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    for supported in [&[4, 6][..], &[6, 60][..]] {
        let legacy = SelectedCapabilities::select(ITEM_VIEW_OFFERED_CAPABILITIES, supported)
            .ok_or("selection")?;
        assert!(!legacy.command_selected(wire::COMMAND_TYPE_PLAYER_TRADE_INTENT));
        assert!(!legacy.domain_selected(wire::STATE_DOMAIN_PLAYER_TRADE));
    }
    let modern = SelectedCapabilities::select(ITEM_VIEW_OFFERED_CAPABILITIES, &[4, 6, 60])
        .ok_or("trade selection")?;
    assert!(modern.command_selected(wire::COMMAND_TYPE_PLAYER_TRADE_INTENT));
    assert!(modern.domain_selected(wire::STATE_DOMAIN_PLAYER_TRADE));
    let mut rate = Rate::default();
    for _ in 0..COMMANDS_PER_SECOND {
        assert!(rate.admit(0));
    }
    assert!(!rate.admit(999));
    assert!(rate.admit(1000));
    assert!(!rate.admit(999));
    assert!(has_capacity(MAX_TRADES - 1, false));
    assert!(!has_capacity(MAX_TRADES, false));
    assert!(has_capacity(MAX_TRADES, true));
    let session =
        GameSessionId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16])?;
    let command = CommandRef::new(session, CommandId::new(u64::MAX)?);
    let tags: [&[u8]; 4] = [b"pair", b"occurrence", b"transaction", b"event"];
    let ids = tags.map(|tag| identity(command, tag));
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(id[6] >> 4, 7);
        assert_eq!(id[8] & 0xc0, 0x80);
        assert_eq!(*id, identity(command, tags[i]));
        for other in ids.iter().skip(i + 1) {
            assert_ne!(id, other);
        }
    }
    eprintln!(
        "TRADE-WIRE-1 book bound: {} inline bytes for {} records (leaf JSON allocations additionally bounded by two durable leaves per record)",
        std::mem::size_of::<Record>() * MAX_TRADES,
        MAX_TRADES
    );
    Ok(())
}

#[test]
fn nonconsuming_bar_use_preserves_editable_trade_and_refuses_reserved_weapon()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::foundation::ConnectionGeneration;
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player;

    let uuid_v7 = |tag| [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
    let (runtime, _, session) = runtime_with_player(0x71);
    let partner = GameSessionId::decode(&uuid_v7(0x72))?;
    let offered = uuid_v7(0x73);
    let free_weapon = uuid_v7(0x74);
    let binding = runtime.binding();
    let fence = CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x75))?,
        game_session_id: session,
        connection_generation: ConnectionGeneration::new(1)?,
        character_lease_generation: 1,
        runtime_scope: binding.runtime_scope(),
        scope_ownership_generation: binding.scope_generation(),
    };
    let book = TradeBook::default();
    book.seed_offered_for_test(binding, session, partner, offered)
        .ok_or("editable trade")?;
    assert!(book.permits_nonconsuming_use(session, fence, free_weapon));
    assert!(!book.permits_nonconsuming_use(session, fence, offered));
    let state = book.0.lock().map_err(|_| "trade lock")?;
    let record = state.record_ref(session).ok_or("trade remains open")?;
    assert_eq!(record.items, [Some(offered), None]);
    assert!(record.request.is_none());
    Ok(())
}

/// A request whose command is cancelled is finished later. Until then no play of either trader is
/// recorded, because it would be planned from the items of before the exchange.
#[tokio::test(start_paused = true)]
async fn a_cancelled_accept_keeps_both_traders_frozen_until_its_result()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::channel_batch::SaveSession;
    use crate::foundation::ConnectionGeneration;
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_player;
    use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
        ChannelJournal, Timing,
    };

    let uuid_v7 = |tag| [1, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
    let (runtime, _, session) = runtime_with_player(0x76);
    let binding = runtime.binding();
    let fence = CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x78))?,
        game_session_id: session,
        connection_generation: ConnectionGeneration::new(1)?,
        character_lease_generation: 1,
        runtime_scope: binding.runtime_scope(),
        scope_ownership_generation: binding.scope_generation(),
    };
    let journal = std::sync::Arc::new(ChannelJournal::new(
        true,
        binding.runtime_scope(),
        binding.scope_generation(),
        None,
        Timing::default(),
    ));
    let trades = TradeBook::default();
    let soon = || tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    let settled = async |parties: &[SaveSession]| SettledTraders {
        trades: &trades,
        journal: &journal,
        session,
        ready: journal.commit_first(parties, soon()).await.ok(),
    };

    // Without a request in the book the freeze ends with the command.
    drop(settled(&[SaveSession::of(&fence)]).await);
    trades.retain_test_request(binding, fence)?;
    let record = {
        let mut book = trades.0.lock().map_err(|_| "trade lock")?;
        book.index.insert(session, session);
        book.record(session).ok_or("retained request")?
    };
    let request = record.request.as_ref().ok_or("request")?;
    let parties = request
        .participants
        .each_ref()
        .map(|trader| SaveSession::of(&trader.accepted));
    let command = settled(&parties).await;
    assert!(command.ready.is_some(), "both traders were free");
    drop(command);
    for trader in parties {
        assert!(
            journal.commit_first(&[trader], soon()).await.is_err(),
            "the request has no result yet"
        );
    }
    trades
        .0
        .lock()
        .map_err(|_| "trade lock")?
        .close(&record, ResultCode::Completed)
        .ok_or("close")?;
    assert!(journal.commit_first(&parties, soon()).await.is_ok());
    Ok(())
}
