use super::use_receipts::{Error, admit, admit_peer, exchange};
use oteryn_client_runtime::world_interaction::{Action, Target, world_object};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{CommandStatus, ItemHandle};
use std::time::Duration;

#[test]
fn negotiated_fishing_refusals_reach_world_use_feedback() -> Result<(), Error> {
    use wire::refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_use_refusal_detail,
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    for detailed in [false, true] {
                        let mut caps = vec![
                            4,
                            6,
                            11,
                            15,
                            18,
                            CAPABILITY_REFUSAL_DETAIL_V1,
                            wire::fishing::CAPABILITY_FISHING_V1,
                        ];
                        if detailed {
                            caps.push(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
                        }
                        let (client, mut server) = tokio::io::duplex(4096);
                        let (session, joined) =
                            tokio::join!(admit(client, &caps), admit_peer(&mut server, &caps),);
                        joined?;
                        let mut session = session?;
                        let (link, _, outbox) = crate::play::play_channel();
                        let command = oteryn_client_runtime::world_interaction::Command {
                            target: Target::Item(ItemHandle::MAX),
                            action: Action::UseOn(ItemHandle::MIN),
                            selection: None,
                        };
                        let payload = oteryn_client_runtime::item_use::use_with_payload(
                            ItemHandle::MIN,
                            &command.target,
                        )?;
                        for (index, reason) in [
                            (0, RefusalDetail::FishingNoCatch),
                            (1, RefusalDetail::FishingMissingBait),
                        ] {
                            let disposition = world_object::UseDisposition::NothingToUse;
                            let mut reply =
                                world_object::encode_use_result_with_gate(disposition, None)
                                    .map_err(|e| format!("{e:?}"))?;
                            append_use_refusal_detail(&mut reply, &caps, disposition, Some(reason));
                            let (applied, sent) =
                                tokio::time::timeout(Duration::from_secs(5), async {
                                    tokio::join!(
                                        outbox.world_context_run(&mut session, &command),
                                        exchange(
                                            &mut server,
                                            index,
                                            world_object::COMMAND_TYPE_USE_INTENT,
                                            &payload,
                                            CommandStatus::Accepted,
                                            &reply,
                                        ),
                                    )
                                })
                                .await?;
                            sent?;
                            applied?;
                            let expected = if detailed {
                                reason.reference_message()
                            } else {
                                "Use with: nothing to use here"
                            };
                            assert_eq!(link.world_context_feedback().as_deref(), Some(expected));
                        }
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "fishing refusal thread failed")?
}
