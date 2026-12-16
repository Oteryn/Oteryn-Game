use super::*;
use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserItemCount, encode_analyser_facts};
use oteryn_session::analyser_catalogue::{
    CAPABILITY_ANALYSER_NPC_PRICES_V1, COMMAND_TYPE_ANALYSER_ITEM_QUERY,
    COMMAND_TYPE_ANALYSER_NPC_PRICES, ItemInfo, decode_npc_price_request, decode_request,
    encode_npc_prices, encode_reply,
};

#[test]
fn analyser_supply_usage_requests_npc_sell_quotes_through_play() -> Result<(), Error> {
    scenario(async {
        let caps = &[10, CAPABILITY_ANALYSER_NPC_PRICES_V1];
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let facts = encode_analyser_facts(&[
            AnalyserFact::SupplyUsed(AnalyserItemCount {
                item_type: std::num::NonZeroU32::MIN,
                count: 2.try_into()?,
            }),
            AnalyserFact::SupplyUsed(AnalyserItemCount {
                item_type: 2.try_into()?,
                count: std::num::NonZeroU16::MIN,
            }),
        ])
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 1, 15, 1, 2, 1, &facts)?,
        )
        .await?;

        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while link.analyser_panel().supplies == 0 {
            tokio::task::yield_now().await;
        }
        link.analyser_open();
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_ITEM_QUERY);
        assert_eq!(decode_request(query.payload)?, vec![1, 2]);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                query.command_id,
                wire::CommandStatus::Accepted,
                &encode_reply(&[
                    ItemInfo {
                        item_type: 1,
                        name: "Health potion".into(),
                        coin_worth: 0,
                    },
                    ItemInfo {
                        item_type: 2,
                        name: "Mana potion".into(),
                        coin_worth: 0,
                    },
                ])?,
            )?,
        )
        .await?;
        while !link.analyser_panel().item_info.contains_key(&1) {
            tokio::task::yield_now().await;
        }

        assert!(link.analyser_select(oteryn_client_ui::analyser::Tool::Supplies.key()));
        assert!(link.analyser_item_price("2", "7"));
        link.analyser_resolve_items();
        let frame = tokio::time::timeout(std::time::Duration::from_secs(1), read_frame(&mut peer))
            .await
            .map_err(|_| "play never requested the supply quote")??;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_NPC_PRICES);
        assert_eq!(decode_npc_price_request(query.payload)?, (vec![1, 2], true));
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                3,
                query.command_id,
                wire::CommandStatus::Rejected,
                &[],
            )?,
        )
        .await?;
        while !link.analyser_panel().supply_quote_pending.is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(link.analyser_panel().capabilities.npc_prices);
        link.analyser_resolve_items();
        assert!(link.analyser_panel().supply_quote_pending.is_empty());

        let retry_at = link
            .analyser_panel()
            .supply_quote_retry_at
            .ok_or("supply quote retry deadline")?;
        tokio::time::sleep_until(retry_at.into()).await;
        link.analyser_resolve_items();
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_NPC_PRICES);
        assert_eq!(decode_npc_price_request(query.payload)?, (vec![1, 2], true));
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                4,
                query.command_id,
                wire::CommandStatus::Accepted,
                &encode_npc_prices(&[(1, Some(50)), (2, Some(56))])?,
            )?,
        )
        .await?;
        while link.analyser_panel().supply_cost() == 7 {
            tokio::task::yield_now().await;
        }
        let panel = link.analyser_panel();
        assert_eq!(panel.supply_values(60), vec![107, 0]);
        let session = oteryn_client_ui::analyser::session_text_at(&panel, 60);
        assert!(session.contains("Supply cost/h: 6420"));
        assert!(session.contains("Priced balance: -107 gold"));
        assert!(link.analyser_text().contains("unit 50 | cost 100"));
        assert!(link.analyser_text().contains("unit 7 | cost 7"));
        assert!(
            oteryn_session::CLIENT_SUPPORTED_CAPABILITIES
                .contains(&CAPABILITY_ANALYSER_NPC_PRICES_V1)
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn analyser_supply_quotes_back_off_then_recover_through_play() -> Result<(), Error> {
    scenario(async {
        let caps = &[10, CAPABILITY_ANALYSER_NPC_PRICES_V1];
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let facts = encode_analyser_facts(&[AnalyserFact::SupplyUsed(AnalyserItemCount {
            item_type: std::num::NonZeroU32::MIN,
            count: std::num::NonZeroU16::MIN,
        })])
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 1, 15, 1, 2, 1, &facts)?,
        )
        .await?;

        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while link.analyser_panel().supplies == 0 {
            tokio::task::yield_now().await;
        }
        link.analyser_open();
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_ITEM_QUERY);
        assert_eq!(decode_request(query.payload)?, vec![1]);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2,
                query.command_id,
                wire::CommandStatus::Accepted,
                &encode_reply(&[ItemInfo {
                    item_type: 1,
                    name: "Health potion".into(),
                    coin_worth: 0,
                }])?,
            )?,
        )
        .await?;
        while !link.analyser_panel().item_info.contains_key(&1) {
            tokio::task::yield_now().await;
        }

        for sequence in [3, 4] {
            link.analyser_resolve_items();
            let frame = read_frame(&mut peer).await?;
            let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_NPC_PRICES);
            assert_eq!(decode_npc_price_request(query.payload)?, (vec![1], true));
            // The legacy NPC-price route decodes this like an unflagged identity query.
            assert!(decode_request(query.payload).is_err());
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    query.command_id,
                    wire::CommandStatus::Rejected,
                    &[],
                )?,
            )
            .await?;
            while !link.analyser_panel().supply_quote_pending.is_empty() {
                tokio::task::yield_now().await;
            }
            if sequence == 3
                && let Some(retry_at) = link.analyser_panel().supply_quote_retry_at
            {
                tokio::time::sleep_until(retry_at.into()).await;
            }
        }

        link.analyser_resolve_items();
        assert!(
            link.analyser_panel().supply_quote_pending.is_empty(),
            "repeated empty refusals must stop automatic supply quote requests"
        );
        {
            let mut mailbox = lock(&link.mailbox);
            let retry_at =
                mailbox.analyser.supply_quote_retry_at.as_mut().ok_or(
                    "the quote resolver never schedules recovery after the second refusal",
                )?;
            *retry_at = std::time::Instant::now();
        }
        link.analyser_resolve_items();
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_ANALYSER_NPC_PRICES);
        assert_eq!(decode_npc_price_request(query.payload)?, (vec![1], true));
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                5,
                query.command_id,
                wire::CommandStatus::Accepted,
                &encode_npc_prices(&[(1, Some(50))])?,
            )?,
        )
        .await?;
        while !link.analyser_panel().supply_quote_pending.is_empty() {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.analyser_panel().supply_cost(), 50);
        drop(link);
        task.await?;
        Ok(())
    })
}
