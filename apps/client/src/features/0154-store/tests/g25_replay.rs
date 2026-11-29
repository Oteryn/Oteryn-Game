#[test]
fn g25_replays_market_and_gift_into_client_store() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{
        Direction, MessageType, coin_market, decode_command_result, decode_wire_envelope,
    };
    use oteryn_session::{CommandStatus, GatedCommandResult};

    let Some(captures) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let captures = std::path::PathBuf::from(captures);
    let read_reply = |name: &str| -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(captures.join(name))?;
        let frame = decode_wire_envelope(&bytes)?;
        frame.validate(Direction::ServerToClient, true)?;
        assert_eq!(frame.message_type(), MessageType::CommandResult);
        let response = decode_command_result(frame.payload())?;
        assert_eq!(response.status, CommandStatus::Accepted);
        assert!(response.command_id > 0 && frame.server_sequence() > 0);
        Ok(GatedCommandResult {
            command_id: response.command_id,
            status: response.status,
            server_sequence: frame.server_sequence(),
            payload: response.payload.to_vec(),
        })
    };

    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.market_initialize(true);
    outbox.coin_market_result(&read_reply("g25-wallet.bin")?);
    let wallet = link.market_panel();
    assert_eq!(wallet.coins.feedback, "Server confirmed");
    assert!(
        wallet
            .coins
            .view
            .as_deref()
            .is_some_and(|s| { s.contains("Balance: 25\r\nReserved: 0\r\n") })
    );

    for (price, fee, operation_file, reply_file) in [
        (20, 20, "g25-floor-buy-operation.bin", "g25-floor-buy.bin"),
        (
            2_400_000,
            1_000_000,
            "g25-cap-buy-operation.bin",
            "g25-cap-buy.bin",
        ),
    ] {
        let fields = ["25".into(), price.to_string(), String::new()];
        assert!(!link.coin_market_control(3, fields.clone()));
        let review = link.market_panel().coins.feedback;
        assert!(review.contains(&format!("fee {fee} gold;")), "{review}");
        assert!(commands.try_recv().is_err());

        // Restore the live request's identity so the reducer can reconcile its wire reply.
        let operation: [u8; 16] = std::fs::read(captures.join(operation_file))?
            .try_into()
            .map_err(|_| "invalid captured buy operation id")?;
        let command = {
            let mut mailbox = crate::play::mailbox::lock(&outbox.0);
            oteryn_client_ui::market::coin_control(
                &mut mailbox.market.coins,
                true,
                6,
                fields,
                operation,
            )
            .ok_or("buy confirmation missing")?
        };
        let expected = coin_market::Request {
            action: 4,
            amount: 25,
            price,
            operation,
            ..Default::default()
        };
        assert_eq!(
            (command.capability, command.command_type),
            (coin_market::CAPABILITY, coin_market::COMMAND)
        );
        assert_eq!(
            coin_market::decode(&command.payload).map_err(|_| "invalid buy command")?,
            expected
        );
        outbox.coin_market_result(&read_reply(reply_file)?);
        let panel = link.market_panel().coins;
        assert_eq!(panel.feedback, "Server confirmed");
        assert!(panel.pending.is_none() && panel.confirmed.is_none());
    }

    let offer = std::fs::read_to_string(captures.join("g25-offer-id.txt"))?;
    outbox.coin_market_result(&read_reply("g25-listing.bin")?);
    let market = link.market_panel();
    assert!(market.coins.book_view && !market.coins.own_quotes);
    let mut matching = market.coins.quotes["offers"]
        .as_array()
        .ok_or("missing market book")?
        .iter()
        .filter(|row| row["offer"] == offer);
    let row = matching
        .next()
        .ok_or("public offer missing in client store")?;
    assert!(matching.next().is_none());
    assert_eq!(row["name"], "Packet Two");
    assert_eq!(row["side"], "buy");
    assert_eq!(row["remaining"], 25);
    assert_eq!(row["price"], 100);
    assert_eq!(row["state"], 1);

    outbox.store_initialize(true, false);
    assert!(link.coin_gift_control(0, ["Packet One".into(), "25".into()]));
    commands.try_recv()?;
    outbox.coin_gift_result(&read_reply("g25-gift.bin")?);
    let store = link.store_panel();
    let quote = store
        .gift
        .quote
        .ok_or("reviewed gift missing in client store")?;
    assert_eq!((quote.recipient.as_str(), quote.amount), ("Packet One", 25));
    assert_eq!(quote.quote[6] >> 4, 7);
    assert!(store.gift.pending.is_none() && store.gift.confirmed.is_none());
    assert!(store.gift.receipt.is_empty());
    Ok(())
}
