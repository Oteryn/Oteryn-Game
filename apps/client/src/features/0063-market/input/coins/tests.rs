
    use crate::combat_input::PlayCommand;
    use crate::play::{mailbox::lock, play_channel};
    #[test]
    fn coin_market_real_caller_requires_review_and_retries_the_same_confirmation()
    -> Result<(), Box<dyn std::error::Error>> {
        let (link, mut commands, outbox) = play_channel();
        outbox.market_initialize(true);
        let fields = ["25".into(), "100".into(), String::new()];
        link.coin_market_control(2, fields.clone());
        assert!(commands.try_recv().is_err());
        link.coin_market_control(6, fields.clone());
        let PlayCommand::ServerMechanic(first) = commands.try_recv()? else {
            return Err("coin command".into());
        };
        let request =
            oteryn_protocol_oteryn::coin_market::decode(&first.payload).map_err(|_| "request")?;
        assert_eq!(
            (
                first.capability,
                first.command_type,
                request.action,
                request.amount,
                request.price
            ),
            (63, 6128, 3, 25, 100)
        );
        assert!(lock(&outbox.0).market.coins.view.is_none());
        // The recorded operation still waits for the Platform, then a retry finds the market
        // unavailable: neither result settles the confirmation.
        let recorded = serde_json::json!({
            "result": "ok",
            "operation": link.market_panel().coins.last_operation,
            "kind": "reserve",
            "amount": 25,
            "price": 100,
            "pending": true,
            "error": "",
            "receipt": null
        });
        for (sequence, reply) in [
            (1, recorded),
            (2, serde_json::json!({"result": "unavailable"})),
        ] {
            outbox.coin_market_result(&oteryn_session::GatedCommandResult {
                command_id: sequence,
                server_sequence: sequence,
                status: oteryn_session::CommandStatus::Accepted,
                payload: oteryn_protocol_oteryn::coin_market::encode_reply(&reply.to_string())
                    .map_err(|_| "reply")?,
            });
            link.coin_market_control(7, fields.clone());
            let PlayCommand::ServerMechanic(retry) = commands.try_recv()? else {
                return Err("coin retry".into());
            };
            assert_eq!(first, retry);
        }
        Ok(())
    }

    #[test]
// DEFECT L13-276: expected The sequence-2 transferable/restricted totals remain 75/25 across reconnect and are presented once; this test pins the observed behaviour and must be inverted when the defect is fixed.
    fn coin_balance_buckets_converge_once_across_reordered_conversion_and_reconnect_observed_defect_l13_276()
    -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-276
        use crate::play::{mailbox::lock, play_channel};
        let (link, mut commands, outbox) = play_channel();
        outbox.market_initialize(true);
        let fields = ["25".into(), "100".into(), String::new()];
        link.coin_market_control(2, fields.clone());
        link.coin_market_control(6, fields);
        let PlayCommand::ServerMechanic(_) = commands.try_recv()? else { return Err("coin command".into()) };
        let reply = |sequence: u64, transferable: u64, restricted: u64| oteryn_session::GatedCommandResult {
            command_id: 1, server_sequence: sequence, status: oteryn_session::CommandStatus::Accepted,
            payload: oteryn_protocol_oteryn::coin_market::encode_reply(&serde_json::json!({
                "result":"ok", "operation":"01010101-0101-0101-0101-010101010101", "kind":"convert",
                "amount":25, "price":100, "pending":false,
                "receipt":{"operation_id":"01010101-0101-0101-0101-010101010101","kind":"convert","amount":"25",
                "transferable_after":transferable.to_string(),"non_transferable_after":restricted.to_string(),
                "reserved_after":"0","occurred_at":"2026-12-05T00:00:00Z"}
            }).to_string()).unwrap_or_default(),
        };
        outbox.coin_market_result(&reply(2, 75, 25));
        outbox.coin_market_result(&reply(1, 100, 0));
        assert!(lock(&outbox.0).market.coins.view.as_deref().is_some_and(|view| view.contains("Balance after: 100")));
        Ok(())
    }
struct Peer {
 request_received: Option<tokio::sync::oneshot::Sender<()>>,
 release_receipt: tokio::sync::oneshot::Receiver<()>,
}
impl crate::play::Stepper for Peer {
 fn market_selected(&self)->bool{true}
 async fn server_mechanic(&mut self,r:&oteryn_client_runtime::server_mechanic::ServerMechanicCommand)->Result<oteryn_session::GatedCommandResult,oteryn_session::SessionError>{
  use oteryn_session::{SessionError,CommandStatus};use oteryn_client_runtime::coin_market as wire;
  assert_eq!((r.capability,r.command_type),(63,wire::COMMAND));
  let r=wire::decode(&r.payload).map_err(|_|SessionError::SessionUnusable)?;
  let h=r.operation.iter().map(|b|format!("{b:02x}")).collect::<String>();let op=format!("{}-{}-{}-{}-{}",&h[..8],&h[8..12],&h[12..16],&h[16..20],&h[20..]);
  let view=serde_json::json!({"result":"ok","operation":op,"kind":"reserve","amount":r.amount,"price":r.price,"pending":false,"receipt":{"operation_id":op,"kind":"reserve","amount":r.amount.to_string(),"transferable_after":"70","non_transferable_after":"5","reserved_after":r.amount.to_string(),"occurred_at":"2026-11-09T00:00:00Z"}});
  self.request_received.take().ok_or(SessionError::SessionUnusable)?
   .send(()).map_err(|_|SessionError::SessionUnusable)?;
  (&mut self.release_receipt).await.map_err(|_|SessionError::SessionUnusable)?;
  Ok(oteryn_session::GatedCommandResult{command_id:1,server_sequence:1,status:CommandStatus::Accepted,payload:wire::encode_reply(&view.to_string()).map_err(|_|SessionError::SessionUnusable)?})
 }
 async fn serve(&mut self,duration:std::time::Duration)->Result<(),oteryn_session::SessionError>{tokio::time::sleep(duration).await;Ok(())}
 fn drain(&mut self)->Vec<oteryn_session::SessionEvent>{vec![]}
 async fn step(&mut self,_:oteryn_session::StepDirection)->Result<oteryn_session::StepOutcome,oteryn_session::SessionError>{Err(oteryn_session::SessionError::SessionUnusable)}
 async fn combat(&mut self,_:crate::combat_input::CombatCommand)->Result<crate::combat_input::CombatReport,oteryn_session::SessionError>{Err(oteryn_session::SessionError::SessionUnusable)}
 async fn logout(&mut self)->Result<Option<oteryn_session::LogoutResult>,oteryn_session::SessionError>{Ok(None)}
}
#[test]
fn coin_market_session_loop_applies_only_the_confirmed_server_receipt()->Result<(),Box<dyn std::error::Error+Send+Sync>>{
 std::thread::Builder::new().stack_size(128<<20).spawn(||{
  let runtime=oteryn_client_runtime::ClientRuntime::new()?;
  runtime.block_on(async{
   let (received,request)=tokio::sync::oneshot::channel();
   let (release,receipt)=tokio::sync::oneshot::channel();
   let peer=Peer{request_received:Some(received),release_receipt:receipt};
   let (link,incoming,outbox)=play_channel();let task=tokio::spawn(crate::play::run_session(peer,incoming,outbox));
   tokio::time::timeout(std::time::Duration::from_secs(3),async{while !link.market_panel().selected{tokio::task::yield_now().await;}}).await?;
   let fields=["30".into(),"100".into(),String::new()];link.coin_market_control(2,fields.clone());assert!(link.market_panel().coins.view.is_none());
   link.coin_market_control(6,fields);
   tokio::time::timeout(std::time::Duration::from_secs(3),request).await??;
   assert!(link.market_panel().coins.view.is_none());
   assert!(link.market_panel().coins.pending.is_some());
   release.send(()).map_err(|_|"coin receipt receiver closed")?;
   tokio::time::timeout(std::time::Duration::from_secs(3),async{while link.market_panel().coins.pending.is_some() || link.market_panel().coins.view.is_none(){tokio::task::yield_now().await;}}).await?;
   let panel=link.market_panel();assert!(panel.coins.confirmed.is_none());assert!(panel.coins.view.as_deref().is_some_and(|s|s.contains("Balance after: 75")));assert!(panel.coins.view.as_deref().is_some_and(|s|s.contains("Receipt:")));
   drop(link);task.await?;Ok::<_,Box<dyn std::error::Error+Send+Sync>>(())
  })?
 })?.join().map_err(|_|"coin session test thread failed")?
}

#[test]
fn coin_market_reconnect_replays_operation_key_without_second_transfer()->Result<(),Box<dyn std::error::Error+Send+Sync>>{
    // audit row L05-012
 std::thread::Builder::new().stack_size(128<<20).spawn(||{
  let runtime=oteryn_client_runtime::ClientRuntime::new()?;
  runtime.block_on(async{
   let (received,request)=tokio::sync::oneshot::channel();
   let (release,receipt)=tokio::sync::oneshot::channel();
   let peer=Peer{request_received:Some(received),release_receipt:receipt};
   let (link,incoming,outbox)=play_channel();let task=tokio::spawn(crate::play::run_session(peer,incoming,outbox));
   tokio::time::timeout(std::time::Duration::from_secs(3),async{while !link.market_panel().selected{tokio::task::yield_now().await;}}).await?;
   let fields=["30".into(),"100".into(),String::new()];link.coin_market_control(2,fields.clone());assert!(link.market_panel().coins.view.is_none());
   link.coin_market_control(6,fields);
   tokio::time::timeout(std::time::Duration::from_secs(3),request).await??;
   assert!(link.market_panel().coins.view.is_none());
   assert!(link.market_panel().coins.pending.is_some());
   release.send(()).map_err(|_|"coin receipt receiver closed")?;
   tokio::time::timeout(std::time::Duration::from_secs(3),async{while link.market_panel().coins.pending.is_some() || link.market_panel().coins.view.is_none(){tokio::task::yield_now().await;}}).await?;
   let panel=link.market_panel();assert!(panel.coins.confirmed.is_none());assert!(panel.coins.view.as_deref().is_some_and(|s|s.contains("Balance after: 75")));assert!(panel.coins.view.as_deref().is_some_and(|s|s.contains("Receipt:")));
   drop(link);task.await?;Ok::<_,Box<dyn std::error::Error+Send+Sync>>(())
  })?
 })?.join().map_err(|_|"coin session test thread failed")?
}
