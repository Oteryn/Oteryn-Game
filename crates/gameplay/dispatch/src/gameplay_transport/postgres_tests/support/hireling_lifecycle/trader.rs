//! Q8: maximum donor SELL through real command7/8, native PostgreSQL owner and audit.

use super::{Harness,TestResult,debug,id};

use super::cook::{Client,drive,prepare_npc};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{AdmittedSession,UseCommand};

use crate::foundation::ExactActorRef;

use oteryn_protocol_oteryn::npc_service as wire;

pub(super) async fn scenario(h:&Harness,owner:&ComposedFreshAdmission<'_, '_, '_>,admitted:AdmittedSession,
    actor:ExactActorRef,hireling:[u8;16])->TestResult {
    use crate::domain::hireling::catalogue;
    let mut entries=vec![("oteryn:item.tibia.i43963",1)];
    entries.extend(std::iter::repeat_n(("oteryn:item.tibia.i3264",1),15));
    super::super::item_look_fixtures::seed_main_backpack(h,&entries).await?;
    let mut tx=h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_hireling_entitlements(character_id,entitlement_id) VALUES(encode($1,'hex')::uuid,1004)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let npc=prepare_npc(owner,admitted,actor,hireling).await?;
    let (mut server,stream)=tokio::io::duplex(1 <<20);
    let mut client=Client::new(stream,admitted);
    let client_run=async {
    client.talk(npc,"hi").await?;
    client.talk(npc,"goods").await?;
    let position=catalogue::offers(11).position(|offer|catalogue::ROWS[offer.row].item_id==43963
        && offer.side==catalogue::Side::Sell).ok_or("highest executable sell row")?;
    let page=position/wire::MAX_OFFERS;
    let window=client.talk_window(npc,&format!("buy loot {}",page+1)).await?.window.ok_or("bounded trade window")?;
    let detailed = crate::gameplay_transport::npc_shop::quote_window(owner, admitted.game_session_id, &window)
        .ok_or("authoritative hireling quote")?;
    let (_,revision)=window.open.ok_or("open window")?;
    let index=position%wire::MAX_OFFERS;
    let shown=window.offers.get(index).ok_or("highest offer visible")?;
    assert_eq!((shown.side,shown.unit_price),(wire::NpcTradeSide::Sell,5_400_000));
    assert_eq!(detailed.details[index].maximum_quantity, 1);
    assert!(!detailed.details[index].name.is_empty());
    let intent=wire::NpcTradeIntent {npc_actor:npc,catalogue_revision:revision,offer_index:index as u32,
        side:wire::NpcTradeSide::Sell,quantity:1,expected_unit_price:5_400_000};
    let full_command=client.next_command;
    let refused=client.trade(&intent,full_command).await?;
    assert_eq!(refused,wire::NpcIntentDisposition::Rejected);
    assert_eq!(count(h,"SELECT count(*) FROM game_npc_trades").await?,0,"no-room creates no receipt");
    assert_eq!(count(h,"SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i43963' AND lifecycle=1 AND quantity=1").await?,1,"no-room burns nothing");
    assert_eq!(count(h,"SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3043'").await?,0,"no-room mints nothing");
    assert_eq!(count(h,"SELECT count(*) FROM game_item_audit_outbox a JOIN game_npc_trades t USING(transaction_id)").await?,0,"no-room writes no trade audit");

    // Fixture-only removal gives exactly six free entries after the native item BURN.
    let mut tx=h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
    let character=admitted.item_fence.ok_or("current House item fence")?.character_id;
    let filler:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(i.item_instance_id) FROM game_item_instances i \
        JOIN game_item_container_entries e USING(item_instance_id,world_id) \
        JOIN game_item_container_slots b ON b.item_instance_id=e.parent_item_instance_id \
         AND b.character_id=e.character_id AND b.world_id=e.world_id \
        WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 \
         AND i.definition_production_key='oteryn:item.tibia.i3264' \
        ORDER BY e.placement_ordinal DESC LIMIT 1")
        .bind(character.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
    assert_eq!(sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(&filler).execute(&mut *tx).await?.rows_affected(),1);
    assert_eq!(sqlx::query("DELETE FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(&filler).execute(&mut *tx).await?.rows_affected(),1);
    tx.commit().await?;
    // A previously opened expanded page grants no permanent Trader entitlement.
    // There is now enough room and the sold item exists, so this refusal isolates the gate.
    super::cook::entitlement(h,id(41),1004,false).await?;
    let revoked_command=client.next_command;
    let revoked=client.trade(&intent,revoked_command).await?;
    assert_eq!(revoked,wire::NpcIntentDisposition::Rejected);
    assert_eq!(count(h,"SELECT count(*) FROM game_npc_trades").await?,0);
    assert_eq!(count(h,"SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i43963' AND lifecycle=1 AND quantity=1").await?,1);
    super::cook::entitlement(h,id(41),1004,true).await?;
    let command=client.next_command;
    let accepted=client.trade(&intent,command).await?;
    assert_eq!(accepted,wire::NpcIntentDisposition::Ok);
    let amounts:Vec<i64>=sqlx::query_scalar("SELECT i.quantity FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3043' ORDER BY e.placement_ordinal")
        .fetch_all(&h.pool).await?;
    assert_eq!(amounts,vec![100,100,100,100,100,40]);
    assert_eq!(count(h,"SELECT count(*) FROM game_item_container_entries").await?,20);
    assert_eq!(count(h,"SELECT count(*) FROM game_npc_trades WHERE side=2 AND total_gold_units=5400000 AND bank_debit_gold_units=0 AND line_count=7").await?,1);
    let audit:Vec<u8>=sqlx::query_scalar("SELECT a.envelope FROM game_item_audit_outbox a JOIN game_npc_trades t USING(transaction_id)").fetch_one(&h.pool).await?;
    let (_,trade)=crate::durability::npc_trade_audit::decode_npc_trade_envelope(&audit).map_err(debug)?;
    assert_eq!(trade.minted_gold_units,5_400_000);assert_eq!(trade.lines.len(),7);
    assert_eq!(trade.house_key.as_deref(),Some(super::HOUSE));
    let stored_house:String=sqlx::query_scalar("SELECT house_key FROM game_npc_trades").fetch_one(&h.pool).await?;
    assert_eq!(stored_house,super::HOUSE);
    assert!(trade.bank_debit.is_none());
    assert_eq!(client.trade(&intent,command).await?,wire::NpcIntentDisposition::Ok);
    // Exercise the durable owner's replay too; transport DuplicateReplay alone would only prove
    // the connection cache. The stored occurrence is read before current conversation/state.
    assert!(matches!(crate::gameplay_transport::npc_trade_command::npc_trade(owner,actor,UseCommand {
        game_session_id:admitted.game_session_id,command_id:command,item_fence:admitted.item_fence,
    },intent,false).await,crate::gameplay_transport::npc_trade_command::NpcTradeStep::Traded));
    assert_eq!(count(h,"SELECT count(*) FROM game_npc_trades").await?,1);
    assert_eq!(count(h,"SELECT count(*) FROM game_item_audit_outbox a JOIN game_npc_trades t USING(transaction_id)").await?,1);
    assert_eq!(count(h,"SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3043' AND lifecycle=1").await?,540);
    client.close().await?;
    Ok(())
    };
    drive(owner,admitted,&mut server,client_run).await?;
    Ok(())
}

async fn count(h:&Harness,sql:&'static str)->TestResult<i64> {Ok(sqlx::query_scalar(sql).fetch_one(&h.pool).await?)}

pub(super) async fn maximum_sell_all(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
    hireling: [u8; 16],
) -> TestResult {
    use crate::domain::hireling::catalogue;
    use crate::gameplay_transport::connection::{
        FreshAdmissionAuthority as _, test_npc_shop_route,
    };
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    use oteryn_protocol_oteryn::{
        ClientCommandView, CommandStatus, command_receipt::ReceiptKey, npc_shop,
    };

    let (position, highest) = catalogue::offers(11)
        .enumerate()
        .filter(|(_, offer)| offer.side == catalogue::Side::Sell)
        .max_by_key(|(_, offer)| offer.price)
        .ok_or("largest hireling sell offer")?;
    let item = format!(
        "oteryn:item.tibia.i{}",
        catalogue::ROWS[highest.row].item_id
    );
    super::super::item_look_fixtures::seed_main_backpack(h, &[(&item, 1)]).await?;
    super::cook::entitlement(h, id(41), 1004, true).await?;
    let npc = prepare_npc(owner, admitted, actor, hireling).await?;
    let page = format!("buy loot {}", position / wire::MAX_OFFERS + 1);
    let mut window = None;
    for (command_id, text) in [(100, "hi"), (101, "goods"), (102, page.as_str())] {
        let talk = owner
            .npc_talk(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                wire::NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            )
            .await;
        assert_eq!(talk.disposition, wire::NpcIntentDisposition::Ok, "{text}");
        window = talk.window;
    }
    let window = window.ok_or("trade window")?;
    let (_, revision) = window.open.ok_or("open window")?;
    let index = position % wire::MAX_OFFERS;
    assert_eq!(u64::from(window.offers[index].unit_price), highest.price);
    let payload = npc_shop::encode_npc_shop_intent(&npc_shop::NpcShopIntent {
        npc_actor: npc,
        catalogue_revision: revision,
        offer_index: u32::try_from(index)?,
        side: wire::NpcTradeSide::Sell,
        action: npc_shop::NpcShopAction::SellAll,
        expected_unit_price: u32::try_from(highest.price)?,
    })
    .map_err(debug)?;
    let sale_id = admitted.continuity.next_command_id;
    let command = ClientCommandView {
        command_id: sale_id,
        command_type: npc_shop::COMMAND_TYPE_NPC_SHOP,
        payload: &payload,
    };
    let mut commands = SessionCommandStream::open(owner.session_commands(), &admitted)
        .ok_or("shop command stream")?;
    assert!(matches!(
        commands.begin_command(
            command,
            &admitted,
            admitted.continuity.server_sequence,
            false
        ),
        Ok(CommandAction::Execute)
    ));
    let result = test_npc_shop_route(owner, &mut admitted, command).await;
    let stored: (i64, i64) =
        sqlx::query_as("SELECT quantity, total_gold_units FROM game_npc_trades WHERE sell_all")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        stored,
        (1, i64::try_from(highest.price)?),
        "sell-all committed"
    );
    let (status, body) =
        result.ok_or("command 97 ended without a reply after the sell-all committed")?;
    assert_eq!(status, CommandStatus::Accepted);
    let sale = npc_shop::decode_npc_shop_result(&body).map_err(debug)?;
    assert_eq!((sale.sold_units, sale.total_gold_units), (1, highest.price));
    admitted.continuity.server_sequence += 1;
    let frame = oteryn_protocol_oteryn::encode_command_result(
        admitted.continuity.connection_generation,
        admitted.continuity.server_sequence,
        sale_id,
        status,
        &body,
    )
    .map_err(debug)?;
    commands
        .terminalize(sale_id, &frame)
        .ok_or("terminal shop command")?;
    admitted.continuity.next_command_id = commands.next_command_id();
    drop(commands);

    let query = npc_shop::encode_receipt_query(ReceiptKey {
        original_session: oteryn_protocol_oteryn::GameSessionId::decode(
            admitted.game_session_id.as_bytes(),
        )
        .map_err(debug)?,
        original_command_id: std::num::NonZeroU64::new(sale_id).ok_or("sale ordinal")?,
    });
    let replies = super::super::server_modal_bed::receipt_exchange(
        owner,
        admitted,
        npc_shop::COMMAND_TYPE_NPC_SHOP,
        &[&query],
        None,
    )
    .await?;
    let [(status, body)] = replies.as_slice() else {
        return Err("expected one receipt reply".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    assert_eq!(
        npc_shop::ReceiptReply::decode(body),
        Some(npc_shop::ReceiptReply::Sold {
            units: 1,
            gold: highest.price,
        })
    );
    Ok(())
}

pub(super) async fn buy_weight(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    hireling: [u8; 16],
) -> TestResult {
    use super::super::item_look_fixtures::{
        pinned_item_weight, seed_main_backpack, set_test_capacity,
    };
    use crate::domain::hireling::catalogue;

    const ITEM: &str = "oteryn:item.tibia.i3457";
    const GOLD: &str = "oteryn:item.tibia.i3031";
    let position = catalogue::offers(9)
        .position(|offer| {
            catalogue::ROWS[offer.row].item_id == 3457 && offer.side == catalogue::Side::Buy
        })
        .ok_or("shovel offer")?;
    seed_main_backpack(h, &[(GOLD, 100)]).await?;
    super::cook::entitlement(h, id(41), 1004, true).await?;
    let npc = prepare_npc(owner, admitted, actor, hireling).await?;
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let mut client = Client::new(stream, admitted);
    let exercise = async {
        client.talk(npc, "hi").await?;
        client.talk(npc, "goods").await?;
        let page = position / wire::MAX_OFFERS;
        let window = client
            .talk_window(npc, &format!("tools {}", page + 1))
            .await?
            .window
            .ok_or("tools window")?;
        let (_, revision) = window.open.ok_or("open tools window")?;
        let index = position % wire::MAX_OFFERS;
        let offer = window.offers.get(index).ok_or("shovel quote")?;
        assert_eq!(offer.side, wire::NpcTradeSide::Buy);
        let gold_after = 100 - i64::from(offer.unit_price);
        let exact = pinned_item_weight(owner, "oteryn:item.tibia.i2854")?
            + gold_after * pinned_item_weight(owner, GOLD)?
            + pinned_item_weight(owner, ITEM)?;
        let snapshot = async || -> TestResult<(i64, i64, i64)> {
            Ok(sqlx::query_as("SELECT
                (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1),
                (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$2 AND lifecycle=1),
                (SELECT count(*) FROM game_npc_trades)")
                .bind(GOLD).bind(ITEM).fetch_one(&h.pool).await?)
        };
        let intent = wire::NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: u32::try_from(index)?,
            side: wire::NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        };
        for capacity in [0, 1, exact - 1] {
            set_test_capacity(h, capacity).await?;
            let command = client.next_command;
            assert_eq!(
                client.trade(&intent, command).await?,
                wire::NpcIntentDisposition::Rejected
            );
            assert_eq!(snapshot().await?, (100, 0, 0));
        }
        set_test_capacity(h, exact).await?;
        let command = client.next_command;
        // Hold the exact row locked by load_transfer_capacity. Observe the real
        // SQL wait before probing the runtime, then let the same command commit.
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar(
            "SELECT pg_backend_pid() FROM game_character_progression_state
             WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
        )
        .bind(id(41).as_slice())
        .fetch_one(&mut *blocker)
        .await?;
        let release = async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                     WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(pid)
                .fetch_one(&h.pool)
                .await?;
                if waiting {
                    break;
                }
                tokio::task::yield_now().await;
            }
            let available = owner.runtime.try_lock().is_ok();
            blocker.rollback().await?;
            Ok::<_, Box<dyn std::error::Error>>(available)
        };
        let (purchase, available) = tokio::try_join!(client.trade(&intent, command), release)?;
        assert!(available, "waiting for carry capacity must leave the runtime available");
        assert_eq!(purchase, wire::NpcIntentDisposition::Ok);
        assert_eq!(
            client.trade(&intent, command).await?,
            wire::NpcIntentDisposition::Ok
        );
        assert_eq!(snapshot().await?, (gold_after, 1, 1));
        client.close().await
    };
    drive(owner, admitted, &mut server, exercise).await?;
    Ok(())
}
