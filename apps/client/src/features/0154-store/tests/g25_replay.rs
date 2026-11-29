use crate::combat_input::PlayCommand;
use oteryn_protocol_oteryn::{
    Direction, MessageType, coin_market, coin_transfer, decode_command_result, decode_wire_envelope,
};
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::path::Path;
use tokio::sync::mpsc::{UnboundedReceiver, error::TryRecvError};

#[derive(serde::Deserialize)]
struct G25Offer {
    operation: [u8; 16],
    offer: String,
    expires: i64,
}

fn g25_reply(
    captures: &Path,
    name: &str,
) -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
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
}

fn require_g25_request(
    queue: &mut UnboundedReceiver<PlayCommand>,
    capability: u32,
    command_type: u32,
    payload: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let PlayCommand::ServerMechanic(command) = queue.try_recv()? else {
        return Err("unexpected G25 client command".into());
    };
    assert_eq!(
        (command.capability, command.command_type),
        (capability, command_type)
    );
    assert_eq!(command.payload, payload);
    assert!(matches!(queue.try_recv(), Err(TryRecvError::Empty)));
    Ok(())
}

// The pinned Platform exposes one balance. Add the second class only in this client fixture.
fn g25_mixed_balance(
    mut reply: GatedCommandResult,
) -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
    let json = coin_market::decode_reply(&reply.payload).map_err(|_| "invalid coin reply")?;
    let mut value: serde_json::Value = serde_json::from_str(&json)?;
    assert_eq!(value["transferable"], "25");
    assert_eq!(value["non_transferable"], "0");
    value["non_transferable"] = "50".into();
    reply.payload =
        coin_market::encode_reply(&value.to_string()).map_err(|_| "invalid mixed-coin fixture")?;
    Ok(reply)
}

#[test]
fn g25_replays_market_and_gift_into_client_store() -> Result<(), Box<dyn std::error::Error>> {
    let Some(captures) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let captures = std::path::PathBuf::from(captures);

    let (buyer, mut commands, outbox) = crate::play::play_channel();
    outbox.market_initialize(true);
    let wallet_request = coin_market::encode(&coin_market::Request {
        action: 9,
        ..Default::default()
    })
    .map_err(|_| "invalid wallet request")?;
    let wallet_reply = g25_reply(&captures, "g25-wallet.bin")?;
    assert!(buyer.coin_market_control(11, Default::default()));
    require_g25_request(
        &mut commands,
        coin_market::CAPABILITY,
        coin_market::COMMAND,
        &wallet_request,
    )?;
    outbox.coin_market_result(&wallet_reply);
    let wallet = buyer.market_panel();
    assert_eq!(wallet.coins.feedback, "Server confirmed");
    assert!(
        wallet
            .coins
            .view
            .as_deref()
            .is_some_and(|view| view.contains("Balance: 25\r\nReserved: 0\r\n"))
    );

    let offers: [G25Offer; 4] =
        serde_json::from_slice(&std::fs::read(captures.join("g25-offers.json"))?)?;
    let buy_cases = [
        (100, 50, "g25-primary-buy.bin"),
        (20, 20, "g25-floor-buy.bin"),
        (42, 21, "g25-above-floor-buy.bin"),
        (2_400_000, 1_000_000, "g25-cap-buy.bin"),
    ];
    for (offer, (price, fee, reply_file)) in offers.iter().zip(buy_cases) {
        let fields = ["25".into(), price.to_string(), String::new()];
        assert!(!buyer.coin_market_control(3, fields.clone()));
        let review = buyer.market_panel().coins.feedback;
        assert!(review.contains(&format!("fee {fee} gold;")), "{review}");
        assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));

        assert!(buyer.with_coin_market_replay_id(offer.operation, || {
            buyer.coin_market_control(6, fields)
        }));
        let expected = coin_market::encode(&coin_market::Request {
            action: 4,
            amount: 25,
            price,
            operation: offer.operation,
            ..Default::default()
        })
        .map_err(|_| "invalid buy request")?;
        require_g25_request(
            &mut commands,
            coin_market::CAPABILITY,
            coin_market::COMMAND,
            &expected,
        )?;
        outbox.coin_market_result(&g25_reply(&captures, reply_file)?);
        let panel = buyer.market_panel().coins;
        assert_eq!(panel.feedback, "Server confirmed");
        assert!(panel.pending.is_none() && panel.confirmed.is_none());
    }

    let (observer, mut observer_commands, observer_outbox) = crate::play::play_channel();
    observer_outbox.market_initialize(true);
    assert!(observer.coin_market_control(0, Default::default()));
    let listing_request = coin_market::encode(&coin_market::Request::default())
        .map_err(|_| "invalid listing request")?;
    require_g25_request(
        &mut observer_commands,
        coin_market::CAPABILITY,
        coin_market::COMMAND,
        &listing_request,
    )?;
    observer_outbox.coin_market_result(&g25_reply(&captures, "g25-listing.bin")?);
    let market = observer.market_panel();
    assert!(market.coins.book_view && !market.coins.own_quotes && market.coins.pending.is_none());
    let rows = market.coins.quotes["offers"]
        .as_array()
        .ok_or("missing market book")?;
    assert_eq!(rows.len(), offers.len());
    assert_eq!(
        market.coins.quotes.get("next_offer_cursor"),
        Some(&serde_json::Value::Null)
    );
    for (offer, (price, _, _)) in offers.iter().zip(buy_cases) {
        let mut matches = rows.iter().filter(|row| row["offer"] == offer.offer);
        let row = matches
            .next()
            .ok_or("public offer missing in client store")?;
        assert!(matches.next().is_none());
        assert_eq!(row["name"], "Packet Two");
        assert_eq!(row["side"], "buy");
        assert_eq!(row["amount"], 25);
        assert_eq!(row["remaining"], 25);
        assert_eq!(row["price"], price);
        assert_eq!(row["state"], 1);
        assert!(offer.expires > 0);
        assert_eq!(row["expires"], offer.expires);
    }

    assert!(buyer.coin_market_control(11, Default::default()));
    require_g25_request(
        &mut commands,
        coin_market::CAPABILITY,
        coin_market::COMMAND,
        &wallet_request,
    )?;
    outbox.coin_market_result(&g25_mixed_balance(wallet_reply)?);
    assert!(
        buyer
            .market_panel()
            .coins
            .view
            .as_deref()
            .is_some_and(|view| view.contains("Balance: 75\r\nReserved: 0\r\n"))
    );

    outbox.store_initialize(true, false);
    for (amount, reply_file) in [(50, "g25-gift-refused.bin"), (25, "g25-gift.bin")] {
        assert!(buyer.coin_gift_control(0, ["Packet One".into(), amount.to_string()]));
        let expected = coin_transfer::encode(&coin_transfer::Request {
            action: 1,
            amount,
            recipient: "Packet One".into(),
            ..Default::default()
        })
        .map_err(|_| "invalid gift review request")?;
        require_g25_request(
            &mut commands,
            coin_transfer::CAPABILITY,
            coin_transfer::COMMAND,
            &expected,
        )?;
        let reply = g25_reply(&captures, reply_file)?;
        if amount == 50 {
            outbox.coin_gift_result(&reply);
            let store = buyer.store_panel();
            assert_eq!(
                store.feedback.as_deref(),
                Some("Gift: insufficient_transferable. No local coin balance was changed.")
            );
            assert!(store.gift.quote.is_none() && store.gift_reviewed.is_none());
        } else {
            outbox.coin_gift_result(&g25_mixed_balance(reply)?);
            let store = buyer.store_panel();
            let quote = store
                .gift
                .quote
                .ok_or("reviewed gift missing in client store")?;
            assert_eq!((quote.recipient.as_str(), quote.amount), ("Packet One", 25));
            assert_eq!(quote.quote[6] >> 4, 7);
            assert!(
                store
                    .feedback
                    .as_deref()
                    .is_some_and(|feedback| feedback.contains("Balance: 75."))
            );
        }
        let gift = buyer.store_panel().gift;
        assert!(gift.pending.is_none() && gift.confirmed.is_none());
        assert!(gift.receipt.is_empty());
    }
    assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));
    assert!(matches!(
        observer_commands.try_recv(),
        Err(TryRecvError::Empty)
    ));
    Ok(())
}
