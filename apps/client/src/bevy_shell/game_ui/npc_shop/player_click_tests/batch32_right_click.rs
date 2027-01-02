//! The right mouse button on a plain button, here the Buy button of the shop.
use super::*;

/// The trades sent within some frames.
fn trades(client: &mut Client) -> Vec<NpcTradeIntent> {
    let mut sent = Vec::new();
    for _ in 0..5 {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            if let PlayCommand::NpcTrade(command) = command {
                sent.push(command.intent);
            }
        }
    }
    sent
}

#[test]
fn a_right_click_on_buy_sends_nothing_and_a_left_click_still_buys() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                shop(
                    outbox,
                    &[
                        ("shovel", 3457, NpcTradeSide::Buy, 10),
                        ("torch", 2920, NpcTradeSide::Buy, 2),
                    ],
                )
            })?;
            client.click("the torch", |app| line(app, 1))?;
            client.player_right_click("trade", |app| {
                control(app, |kind| matches!(kind, Kind::Trade))
            })?;
            let bought = trades(&mut client);
            assert!(bought.is_empty(), "the right button bought: {bought:?}");

            let torch = NpcTradeIntent {
                npc_actor: NPC,
                catalogue_revision: REVISION,
                offer_index: 1,
                side: NpcTradeSide::Buy,
                quantity: 1,
                expected_unit_price: 2,
            };
            assert_eq!(trade(&mut client)?, torch);
            assert!(trades(&mut client).is_empty(), "one click buys once");
        }
        Ok(())
    })
}
