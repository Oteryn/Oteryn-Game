use crate::play::feature_0011_world_interaction::protocol::use_receipts::{
    Error, admit, admit_peer, exchange,
};
use oteryn_protocol_oteryn as wire;
use oteryn_session::CommandStatus;
use std::time::Duration;

#[test]
fn store_catalogue_unavailable_refusal_reaches_the_live_panel() -> Result<(), Error> {
    use wire::{
        refusal_detail::{
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
            append_command_refusal_detail,
        },
        store,
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    for detailed in [false, true] {
                        tokio::time::timeout(Duration::from_secs(5), async {
                            let mut caps = vec![
                                4,
                                6,
                                15,
                                CAPABILITY_REFUSAL_DETAIL_V1,
                                store::CAPABILITY_STORE_V1,
                            ];
                            if detailed {
                                caps.push(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
                            }
                            let (client, mut server) = tokio::io::duplex(4096);
                            let (session, joined) =
                                tokio::join!(admit(client, &caps), admit_peer(&mut server, &caps),);
                            joined?;
                            let (link, commands, outbox) = crate::play::play_channel();
                            let task =
                                tokio::spawn(crate::play::run_session(session?, commands, outbox));
                            while !link.store_panel().selected {
                                tokio::task::yield_now().await;
                            }
                            let kind = store::COMMAND_TYPE_STORE_CATALOGUE_PAGE;
                            let request =
                                store::encode_catalogue_request(&store::StoreCatalogueRequest {
                                    category: "mounts".into(),
                                    page_cursor: String::new(),
                                })
                                .map_err(|e| format!("{e:?}"))?;
                            link.store_request(kind, request.clone());
                            let mut reply = Vec::new();
                            append_command_refusal_detail(
                                &mut reply,
                                &caps,
                                RefusalDetail::Unavailable,
                            );
                            exchange(
                                &mut server,
                                0,
                                kind,
                                &request,
                                CommandStatus::Rejected,
                                &reply,
                            )
                            .await?;
                            while link.store_panel().pending {
                                tokio::task::yield_now().await;
                            }
                            let expected = if detailed {
                                "The Store is temporarily unavailable. Try again shortly."
                            } else {
                                "Could not load the Store catalogue. Try refreshing it."
                            };
                            assert_eq!(link.store_panel().feedback.as_deref(), Some(expected));
                            drop(link);
                            task.await?;
                            Ok::<(), Error>(())
                        })
                        .await??;
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "Store refusal thread failed")?
}
