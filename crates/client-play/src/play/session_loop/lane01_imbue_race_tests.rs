use super::{
    lane01_activity_tests::write_activity_handoff,
    lane01_marks_tests::{Error, scenario, tick},
    run_session,
};
use crate::play::{
    PlayLink, PlayView, feature_0068_imbue::input::ImbueViewAction, play_channel,
    tests::tests_audit::wire_admission,
};
use oteryn_client_ui::imbue::Intent;
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{CommandStatus, ItemHandle, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use tokio::{io::DuplexStream, task::JoinHandle};

const ADVICE: &str = "Check the item before trying the imbuement again.";

struct Shrine {
    link: PlayLink,
    peer: DuplexStream,
    task: JoinHandle<()>,
}

impl Shrine {
    async fn start(caps: &[u32], equipped: bool) -> Result<Self, Error> {
        Self::start_with_items(caps, equipped, false).await
    }

    async fn start_with_items(caps: &[u32], equipped: bool, second: bool) -> Result<Self, Error> {
        let (session, mut peer) = wire_admission(1, caps, None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        let item = wire::item_view::ItemEntry {
            handle: ItemHandle::MIN,
            item_definition_ref: NonZeroU32::MIN,
            appearance_id: 0,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        let mut entries = vec![item];
        if second {
            entries.push(wire::item_view::ItemEntry {
                handle: ItemHandle::MIN.saturating_add(1),
                ..item
            });
        }
        let inventory = wire::item_view::encode_character_inventory_with_equip_drop(
            &wire::item_view::CharacterInventory {
                main_backpack: Some(wire::item_view::ItemEntry {
                    handle: ItemHandle::MAX,
                    ..item
                }),
                entries,
                equipment: if equipped {
                    vec![wire::item_view::EquippedItem {
                        slot: wire::item_view::EquipmentSlot::Head,
                        item: wire::item_view::ItemEntry {
                            handle: ItemHandle::MIN.saturating_add(1),
                            ..item
                        },
                    }]
                } else {
                    vec![]
                },
            },
            equipped,
        )
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 41, 9, 1, 2, 1, &inventory)?,
        )
        .await?;
        while link.imbue_carried_items().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(Self { link, peer, task })
    }

    async fn quote(&mut self) -> Result<(), Error> {
        use wire::imbuement::*;
        self.link.imbue_item(ItemHandle::MIN);
        self.link.open_imbue();
        let id = command(&mut self.peer, 1, 85).await?;
        let body = encode_imbuement_reply(&ImbuementReply {
            result: ImbuementResult::Ok,
            window: Some(ImbuementWindow {
                slot_count: 1,
                applied: vec![],
                offers: vec![ImbuementOffer {
                    family: 2,
                    tier: 1,
                    gold: 100,
                    requires_premium: false,
                }],
                clear_gold: 10,
            }),
        })
        .map_err(|error| format!("{error:?}"))?;
        result(&mut self.peer, 1, 42, id, CommandStatus::Accepted, &body).await?;
        while self.link.imbue_panel().window.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }

    fn bound(&self, action: ImbueViewAction) -> bool {
        self.link
            .imbue_dispatch_bound(&self.link.imbue_panel(), action)
    }

    async fn lose(self, paid: bool) -> Result<(), Error> {
        drop(self.peer);
        self.task.await?;
        let status = crate::play::test_window::offline_training_logout_status(self.link)?;
        assert_eq!(
            status.matches(ADVICE).count(),
            usize::from(paid),
            "wrong paid advice: {status:?}"
        );
        Ok(())
    }
}

async fn command(peer: &mut DuplexStream, generation: u64, kind: u32) -> Result<u64, Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
    assert_eq!(command.command_type, kind);
    Ok(command.command_id)
}

async fn result(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    command: u64,
    status: CommandStatus,
    body: &[u8],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(generation, sequence, command, status, body)?,
    )
    .await?;
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn bound_shrine_apply_loss_retains_paid_advice() -> Result<(), Error> {
    scenario(async {
        let mut shrine = Shrine::start(&[4, 6, 68], false).await?;
        shrine.quote().await?;
        shrine.link = shrine.link.fixture_activate_bound_imbue_apply()?;
        command(&mut shrine.peer, 1, 85).await?;
        shrine.lose(true).await
    })
}

async fn logout_with_held_imbue(
    result_code: wire::imbuement::ImbuementResult,
) -> Result<(Shrine, u64), Error> {
    let mut shrine = Shrine::start(&[4, 6, 21, 68], false).await?;
    shrine.quote().await?;
    assert!(shrine.bound(ImbueViewAction::Request(Intent::Apply)));
    let apply = command(&mut shrine.peer, 1, 85).await?;
    shrine.link.request_logout();
    let body = wire::imbuement::encode_imbuement_reply(&wire::imbuement::ImbuementReply {
        result: result_code,
        window: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    result(
        &mut shrine.peer,
        1,
        43,
        apply,
        CommandStatus::Accepted,
        &body,
    )
    .await?;
    let logout = command(&mut shrine.peer, 1, 23).await?;
    assert!(shrine.link.imbue_panel().pending);
    Ok((shrine, logout))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn held_paid_imbue_result_is_visible_after_logout_refusal() -> Result<(), Error> {
    scenario(async {
        let (mut shrine, logout) =
            logout_with_held_imbue(wire::imbuement::ImbuementResult::InsufficientFunds).await?;
        let busy = wire::logout::encode_logout_result(wire::logout::LogoutResult::Busy)
            .map_err(|error| format!("{error:?}"))?;
        result(
            &mut shrine.peer,
            1,
            44,
            logout,
            CommandStatus::Rejected,
            &busy,
        )
        .await?;
        while shrine.link.logout_pending() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let panel = shrine.link.imbue_panel();
        // The refused logout keeps the confirmed quote, as this refusal does without a logout.
        assert!(!panel.pending && panel.window.is_some());
        assert_eq!(panel.feedback, Some("Insufficient funds"));
        shrine.lose(false).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn held_imbue_success_reaches_play_end_after_logout_transport_loss() -> Result<(), Error> {
    scenario(async {
        let (Shrine { link, peer, task }, _) =
            logout_with_held_imbue(wire::imbuement::ImbuementResult::Ok).await?;
        drop(peer);
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(status.contains("The connection closed before logout was confirmed."));
        assert!(!status.contains(ADVICE));
        assert!(
            status.contains("Imbuement confirmed"),
            "play end lost the imbuement result: {status:?}"
        );
        Ok(())
    })
}

async fn protection_race(protection_first: bool) -> Result<(), Error> {
    use wire::imbuement::{ImbuementReply, ImbuementResult, encode_imbuement_reply};
    use wire::imbuement_details::{
        COMMAND_TYPE_IMBUEMENT_PROTECTION, IMBUEMENT_PROTECTION_REFUSAL,
    };
    let mut shrine = Shrine::start(&[4, 6, 68, 447, 582], false).await?;
    shrine.quote().await?;
    let apply = ImbueViewAction::Request(Intent::Apply);
    let protect = ImbueViewAction::RequestProtection;
    let (first, kind, status, body) = if protection_first {
        (
            protect,
            COMMAND_TYPE_IMBUEMENT_PROTECTION,
            CommandStatus::Rejected,
            IMBUEMENT_PROTECTION_REFUSAL.as_bytes().to_vec(),
        )
    } else {
        (
            apply,
            85,
            CommandStatus::Accepted,
            encode_imbuement_reply(&ImbuementReply {
                result: ImbuementResult::Ok,
                window: None,
            })
            .map_err(|error| format!("{error:?}"))?,
        )
    };
    assert!(shrine.bound(first));
    let id = command(&mut shrine.peer, 1, kind).await?;
    if protection_first {
        assert!(shrine.bound(apply));
    } else {
        assert!(!shrine.bound(protect));
    }
    result(&mut shrine.peer, 1, 43, id, status, &body).await?;
    assert!(
        tokio::time::timeout(Duration::from_millis(250), read_frame(&mut shrine.peer))
            .await
            .is_err(),
        "second shrine sender emitted a wire command"
    );
    assert!(!shrine.link.imbue_panel().pending);
    if protection_first {
        assert!(shrine.link.imbue_panel().protection_pending.is_none());
    } else {
        assert!(shrine.link.imbue_panel().window.is_none());
    }
    shrine.lose(false).await
}

#[cfg_attr(not(bevy_shell), test)]
pub fn issued_protection_excludes_type_85() -> Result<(), Error> {
    scenario(protection_race(true))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn issued_type_85_excludes_protection() -> Result<(), Error> {
    scenario(protection_race(false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn details_loss_has_no_paid_shrine_notice() -> Result<(), Error> {
    scenario(async {
        let mut shrine = Shrine::start(&[4, 6, 68, 447], false).await?;
        shrine.quote().await?;
        shrine.link.imbue_details_request();
        command(
            &mut shrine.peer,
            1,
            wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_DETAILS,
        )
        .await?;
        shrine.lose(false).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn protection_loss_has_no_paid_shrine_notice() -> Result<(), Error> {
    scenario(async {
        let mut shrine = Shrine::start(&[4, 6, 68, 447, 582], false).await?;
        shrine.quote().await?;
        assert!(shrine.bound(ImbueViewAction::RequestProtection));
        command(
            &mut shrine.peer,
            1,
            wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_PROTECTION,
        )
        .await?;
        shrine.lose(false).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn tracker_loss_has_no_paid_shrine_notice() -> Result<(), Error> {
    scenario(async {
        let mut shrine = Shrine::start(&[4, 6, 12, 68, 132], true).await?;
        shrine.link.open_imbue_tracker();
        command(
            &mut shrine.peer,
            1,
            wire::inspection::COMMAND_TYPE_INSPECTION,
        )
        .await?;
        shrine.lose(false).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn shrine_advice_survives_refused_logout_and_reopened_panel_without_quote() -> Result<(), Error>
{
    use wire::logout::{LogoutResult, encode_logout_result};
    scenario(async {
        let caps = [4, 6, 21, 68, 117];
        let mut shrine = Shrine::start(&caps, false).await?;
        shrine.quote().await?;
        assert!(shrine.bound(ImbueViewAction::Request(Intent::Apply)));
        command(&mut shrine.peer, 1, 85).await?;
        write_activity_handoff(&mut shrine.peer, &caps, false, Some(1), 43).await?;
        let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
        while shrine.link.imbue_panel().pending {
            tick(&mut view, &shrine.link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tick(&mut view, &shrine.link)?;
        shrine.link.request_logout();
        let logout = command(&mut shrine.peer, 2, 23).await?;
        assert_eq!(logout, 1, "the source Apply must never replay");
        let busy =
            encode_logout_result(LogoutResult::Busy).map_err(|error| format!("{error:?}"))?;
        result(
            &mut shrine.peer,
            2,
            2,
            logout,
            CommandStatus::Rejected,
            &busy,
        )
        .await?;
        while shrine.link.logout_pending() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        shrine.link.open_imbue();
        assert!(shrine.bound(ImbueViewAction::Close));
        shrine.link.open_imbue();
        let panel = shrine.link.imbue_panel();
        assert!(panel.window.is_none() && !panel.can_apply());
        let probe = wire::encode_liveness_probe(2, 1)?;
        write_frame(&mut shrine.peer, &probe).await?;
        let frame = read_frame(&mut shrine.peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(2)?
                .probe_id,
            1
        );
        shrine.lose(true).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn closing_a_stale_shrine_binding_retires_apply_before_any_bytes() -> Result<(), Error> {
    scenario(async {
        let mut shrine = Shrine::start(&[4, 6, 68, 447], false).await?;
        shrine.quote().await?;
        shrine.link.imbue_details_request();
        let details = command(
            &mut shrine.peer,
            1,
            wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_DETAILS,
        )
        .await?;
        assert!(shrine.bound(ImbueViewAction::Request(Intent::Apply)));
        assert!(shrine.bound(ImbueViewAction::Close));
        result(
            &mut shrine.peer,
            1,
            43,
            details,
            CommandStatus::Rejected,
            &[],
        )
        .await?;
        assert!(
            tokio::time::timeout(Duration::from_millis(250), read_frame(&mut shrine.peer))
                .await
                .is_err(),
            "stale Apply emitted a wire command"
        );
        assert!(!shrine.link.imbue_panel().pending);
        shrine.lose(false).await
    })
}

#[test]
fn qualification_imbue_send_accepts_query_apply_and_clear_reply_shapes() -> Result<(), Error> {
    use oteryn_client_runtime::imbue::{ImbueCommand, send};
    use wire::imbuement::{
        ImbuementAction, ImbuementReply, ImbuementRequest, ImbuementResult, ImbuementWindow,
        decode_imbuement_request, encode_imbuement_reply,
    };
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6, 68], None).await?;
        let mut session = session?;
        for (offset, action) in [
            ImbuementAction::Query,
            ImbuementAction::Apply {
                slot: 0,
                imbuement: 0,
            },
            ImbuementAction::Clear { slot: 0 },
        ]
        .into_iter()
        .enumerate()
        {
            let request = ImbuementRequest {
                item: ItemHandle::MIN,
                action,
            };
            let command = ImbueCommand(request);
            let expected = ImbuementReply {
                result: ImbuementResult::Ok,
                window: (action == ImbuementAction::Query).then_some(ImbuementWindow {
                    slot_count: 1,
                    applied: vec![],
                    offers: vec![],
                    clear_gold: 10,
                }),
            };
            let server = async {
                let frame = read_frame(&mut peer).await?;
                let received = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(received.command_type, 85);
                assert_eq!(
                    decode_imbuement_request(received.payload)
                        .map_err(|error| format!("{error:?}"))?,
                    request
                );
                let body =
                    encode_imbuement_reply(&expected).map_err(|error| format!("{error:?}"))?;
                result(
                    &mut peer,
                    1,
                    41 + u64::try_from(offset)?,
                    received.command_id,
                    CommandStatus::Accepted,
                    &body,
                )
                .await
            };
            let (response, wire) = tokio::join!(send(&mut session, &command), server);
            wire?;
            assert_eq!(response?.reply, Some(expected));
        }
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_held_imbue_survives_item_removal_and_logout_refusal() -> Result<(), Error> {
    rem01c_imbue_without_binding(true)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_issued_imbue_survives_closing_and_reopening_shrine() -> Result<(), Error> {
    rem01c_imbue_without_binding(false)
}

fn rem01c_imbue_without_binding(logout_pending: bool) -> Result<(), Error> {
    use wire::imbuement::{ImbuementReply, ImbuementResult, encode_imbuement_reply};
    use wire::logout::{LogoutResult, encode_logout_result};
    scenario(async move {
        let mut shrine = Shrine::start(&[4, 6, 21, 68], false).await?;
        shrine.quote().await?;
        assert!(shrine.bound(ImbueViewAction::Request(Intent::Apply)));
        let apply = command(&mut shrine.peer, 1, 85).await?;
        let mut sequence = 43;
        if logout_pending {
            shrine.link.request_logout();
            let empty = wire::item_view::encode_character_inventory(&Default::default())
                .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut shrine.peer,
                &wire::encode_state_delta(1, sequence, 9, 2, 3, 1, &empty)?,
            )
            .await?;
            sequence += 1;
        } else {
            assert!(shrine.bound(ImbueViewAction::Close));
            shrine.link.open_imbue();
        }
        let body = encode_imbuement_reply(&ImbuementReply {
            result: ImbuementResult::Ok,
            window: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        result(
            &mut shrine.peer,
            1,
            sequence,
            apply,
            CommandStatus::Accepted,
            &body,
        )
        .await?;
        if logout_pending {
            let logout = command(&mut shrine.peer, 1, 23).await?;
            let busy =
                encode_logout_result(LogoutResult::Busy).map_err(|error| format!("{error:?}"))?;
            result(
                &mut shrine.peer,
                1,
                sequence + 1,
                logout,
                CommandStatus::Rejected,
                &busy,
            )
            .await?;
        }
        write_frame(&mut shrine.peer, &wire::encode_liveness_probe(1, 1)?).await?;
        let frame = read_frame(&mut shrine.peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            1
        );
        let panel = shrine.link.imbue_panel();
        // The reopened shrine reads the item again behind the answer.
        assert!(panel.pending || panel.feedback == Some("Imbuement confirmed."));
        assert!(
            shrine
                .link
                .terminal_outcomes()
                .contains("Imbuement confirmed.")
        );
        assert!(panel.window.is_none());
        shrine.lose(false).await
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn s6fu1_detached_imbue_ack_does_not_write_feedback_for_another_item() -> Result<(), Error> {
    use wire::imbuement::{ImbuementReply, ImbuementResult, encode_imbuement_reply};
    scenario(async {
        let mut shrine = Shrine::start_with_items(&[4, 6, 21, 68], false, true).await?;
        shrine.quote().await?;
        assert!(shrine.bound(ImbueViewAction::Request(Intent::Apply)));
        let apply = command(&mut shrine.peer, 1, 85).await?;
        assert!(shrine.bound(ImbueViewAction::Close));
        let other = ItemHandle::MIN.saturating_add(1);
        shrine.link.open_imbue();
        assert!(shrine.bound(ImbueViewAction::Item(other)));
        assert_eq!(shrine.link.imbue_panel().item, Some(other));
        let body = encode_imbuement_reply(&ImbuementReply {
            result: ImbuementResult::Ok,
            window: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        result(
            &mut shrine.peer,
            1,
            43,
            apply,
            CommandStatus::Accepted,
            &body,
        )
        .await?;
        write_frame(&mut shrine.peer, &wire::encode_liveness_probe(1, 1)?).await?;
        let frame = read_frame(&mut shrine.peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            1
        );
        let panel = shrine.link.imbue_panel();
        assert_eq!(panel.item, Some(other));
        assert_ne!(panel.feedback, Some("Imbuement confirmed."));
        assert!(
            shrine
                .link
                .terminal_outcomes()
                .contains("Imbuement confirmed.")
        );
        shrine.lose(false).await
    })
}
