use super::*;
use crate::foundation::{ChannelId, ScopeOwnershipGeneration};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn id(value: u16) -> [u8; 16] {
    let mut bytes = [1; 16];
    bytes[0..2].copy_from_slice(&value.to_be_bytes());
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn session(value: u16) -> TestResult<GameSessionId> {
    GameSessionId::decode(&id(value)).map_err(|error| format!("{error:?}").into())
}

fn step(ordinal: u32) -> TestResult<RaidStepIdentity> {
    Ok(RaidStepIdentity {
        firing_id: id(500),
        channel: ChannelId::decode(&id(501)).map_err(|error| format!("{error:?}"))?,
        generation: ScopeOwnershipGeneration::new(1).map_err(|error| format!("{error:?}"))?,
        ordinal,
    })
}

fn warning() -> ServerMessage {
    ServerMessage::Warning("Rats are invading!".into())
}

fn connected(tag: u16, generation: u64) -> TestResult<AdmittedSession> {
    use crate::foundation::{AuthenticatedTransportRefV1, ExactActorRef, WorldId};
    use crate::gameplay_transport::capabilities::{
        PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use crate::gameplay_transport::connection::{
        ControllerBinding, FirstEntryOutcome, SessionContinuity,
    };
    let world_id = WorldId::decode(&id(600))?;
    let channel_id = ChannelId::decode(&id(601))?;
    let mut continuity = SessionContinuity::FRESH;
    continuity.connection_generation = generation;
    continuity.selected_capabilities = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        &[21, CAPABILITY_ZONES_NOLOGOUT_V1],
    )
    .ok_or("capability selection")?;
    Ok(AdmittedSession {
        game_session_id: session(tag)?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: AuthenticatedTransportRefV1::decode(&id(602))
                .map_err(|error| format!("{error:?}"))?,
            account_id: id(603),
        }),
        continuity,
        item_fence: None,
    })
}

fn publish(hub: &ServerMessageHub, ordinal: u32) -> TestResult {
    hub.publish(step(ordinal)?, warning())
        .map_err(|()| "publication refused".into())
}

#[test]
fn raid_notice_snapshots_current_recipients_and_replay_never_reaches_late_joiners() -> TestResult {
    let hub = ServerMessageHub::default();
    let (a, b, late) = (session(1)?, session(2)?, session(3)?);
    assert!(hub.join(a, 1));
    assert!(hub.join(b, 1));
    publish(&hub, 0)?;
    assert_eq!(hub.take(a, 1), Some(warning()));
    assert_eq!(hub.take(b, 1), Some(warning()));
    assert!(hub.join(late, 1));
    publish(&hub, 0)?;
    assert_eq!(hub.take(a, 1), None);
    assert_eq!(hub.take(b, 1), None);
    assert_eq!(hub.take(late, 1), None);
    assert!(
        hub.publish(step(0)?, ServerMessage::Advance("changed kind".into()))
            .is_err()
    );
    publish(&hub, 1)?;
    assert_eq!(hub.take(late, 1), Some(warning()));
    Ok(())
}

#[test]
fn raid_notice_activity_owner_shares_origin_channel_and_other_channels_stay_isolated() -> TestResult
{
    let channel = crate::gameplay_transport::channel_states::ChannelSessionStates::default();
    let instance = channel.for_activity();
    let other = crate::gameplay_transport::channel_states::ChannelSessionStates::default();
    let (outside, inside, elsewhere) = (session(1)?, session(2)?, session(3)?);
    assert!(channel.server_messages.join(outside, 1));
    assert!(instance.server_messages.join(inside, 1));
    assert!(other.server_messages.join(elsewhere, 1));
    publish(&channel.server_messages, 0)?;
    assert_eq!(channel.server_messages.take(outside, 1), Some(warning()));
    assert_eq!(instance.server_messages.take(inside, 1), Some(warning()));
    assert_eq!(other.server_messages.take(elsewhere, 1), None);
    instance.server_messages.leave(inside, 1);
    drop(instance);
    publish(&channel.server_messages, 1)?;
    assert_eq!(channel.server_messages.take(outside, 1), Some(warning()));
    Ok(())
}

#[test]
fn raid_notice_connection_replacement_drops_backlog_without_old_leave_erasing_successor()
-> TestResult {
    let hub = ServerMessageHub::default();
    let a = session(1)?;
    assert!(hub.join(a, 1));
    publish(&hub, 0)?;
    assert!(hub.join(a, 2));
    hub.leave(a, 1);
    assert_eq!(hub.take(a, 2), None);
    publish(&hub, 0)?;
    assert_eq!(hub.take(a, 2), None);
    publish(&hub, 1)?;
    assert_eq!(hub.take(a, 1), None);
    assert_eq!(hub.take(a, 2), Some(warning()));
    hub.leave(a, 2);
    publish(&hub, 2)?;
    assert!(hub.join(a, 3));
    assert_eq!(hub.take(a, 3), None);
    Ok(())
}

#[test]
fn raid_notice_delayed_older_join_preserves_current_connection_and_backlog() -> TestResult {
    let hub = ServerMessageHub::default();
    let a = session(1)?;
    assert!(hub.join(a, 3));
    publish(&hub, 0)?;
    assert!(!hub.join(a, 2));
    hub.leave(a, 2);
    assert_eq!(hub.take(a, 2), None);
    assert_eq!(hub.take(a, 3), Some(warning()));
    assert!(hub.join(a, 3));
    publish(&hub, 1)?;
    assert_eq!(hub.take(a, 3), Some(warning()));
    Ok(())
}

#[test]
fn raid_notice_connected_handoff_preserves_pending_delivery_for_the_physical_connection()
-> TestResult {
    let hub = ServerMessageHub::default();
    let (source, next) = (connected(1, 3)?, connected(2, 1)?);
    assert!(hub.join(source.game_session_id, 3));
    publish(&hub, 0)?;
    hub.transfer_connection(source, next)
        .map_err(|()| "handoff refused")?;
    hub.leave(source.game_session_id, 2);
    assert!(hub.join(next.game_session_id, 1));
    assert_eq!(hub.take(source.game_session_id, 3), None);
    assert_eq!(hub.take(next.game_session_id, 1), Some(warning()));
    hub.transfer_connection(source, next)
        .map_err(|()| "handoff replay refused")?;
    publish(&hub, 0)?;
    assert_eq!(hub.take(next.game_session_id, 1), None);
    publish(&hub, 1)?;
    assert_eq!(hub.take(next.game_session_id, 1), Some(warning()));
    hub.leave(source.game_session_id, 3);
    assert!(
        hub.state
            .lock()
            .map_err(|_| "hub lock")?
            .recipients
            .is_empty()
    );
    Ok(())
}

#[test]
fn raid_notice_handoff_never_replays_to_disconnected_or_changed_controller() -> TestResult {
    use crate::foundation::AuthenticatedTransportRefV1;
    let hub = ServerMessageHub::default();
    let (source, next) = (connected(1, 3)?, connected(2, 1)?);
    assert!(hub.join(source.game_session_id, 3));
    publish(&hub, 0)?;
    let mut stale = source;
    stale.continuity.connection_generation = 2;
    assert!(hub.transfer_connection(stale, next).is_err());
    let mut changed = next;
    changed.controller.as_mut().ok_or("controller")?.transport =
        AuthenticatedTransportRefV1::decode(&id(604)).map_err(|error| format!("{error:?}"))?;
    hub.transfer_connection(source, changed)
        .map_err(|()| "changed controller refusal")?;
    assert_eq!(hub.take(next.game_session_id, 1), None);
    assert_eq!(hub.take(source.game_session_id, 3), Some(warning()));
    hub.leave(source.game_session_id, 3);
    hub.transfer_connection(source, next)
        .map_err(|()| "absent source refusal")?;
    publish(&hub, 1)?;
    assert!(hub.join(next.game_session_id, 1));
    assert_eq!(hub.take(next.game_session_id, 1), None);
    Ok(())
}

#[test]
fn raid_notice_capacity_is_atomic_and_disconnect_releases_recipient_queue() -> TestResult {
    let hub = ServerMessageHub::default();
    let (slow, fresh) = (session(1)?, session(2)?);
    assert!(hub.join(slow, 1));
    for ordinal in 0..MAX_ANNOUNCEMENTS {
        publish(&hub, u32::try_from(ordinal)?)?;
    }
    assert!(hub.join(fresh, 1));
    let next = u32::try_from(MAX_ANNOUNCEMENTS)?;
    assert!(hub.publish(step(next)?, warning()).is_err());
    assert_eq!(hub.take(fresh, 1), None);
    hub.leave(slow, 1);
    publish(&hub, next)?;
    assert_eq!(hub.take(fresh, 1), Some(warning()));
    assert_eq!(hub.take(fresh, 1), None);
    Ok(())
}

#[test]
fn raid_notice_recipient_bound_matches_listener_and_reuses_departed_entries() -> TestResult {
    let hub = ServerMessageHub::default();
    for index in 0..ChannelPlayerLimit::DEFAULT.get() {
        assert!(hub.join(session(u16::try_from(index)?)?, 1));
    }
    assert!(!hub.join(session(256)?, 1));
    assert!(hub.join(session(0)?, 2));
    hub.leave(session(0)?, 1);
    assert!(!hub.join(session(256)?, 1));
    hub.forget(session(0)?);
    assert!(hub.join(session(256)?, 1));
    assert!(!hub.join(session(257)?, 0));
    Ok(())
}

#[test]
fn x7a_limit_sizes_the_notice_recipients() -> TestResult {
    for players in [1, 300, ChannelPlayerLimit::MAX] {
        let limit = ChannelPlayerLimit::new(players).ok_or("limit")?;
        let hub = ServerMessageHub::default();
        hub.limit_players(limit);
        for index in 0..players {
            assert!(hub.join(session(u16::try_from(index)?)?, 1), "{index}");
        }
        assert!(!hub.join(session(u16::try_from(players)?)?, 1));
    }
    Ok(())
}

#[test]
fn raid_notice_receipt_limit_preserves_replay_and_refuses_new_identity() -> TestResult {
    let hub = ServerMessageHub::default();
    for ordinal in 0..MAX_RECEIPTS {
        publish(&hub, u32::try_from(ordinal)?)?;
    }
    publish(&hub, 0)?;
    assert!(
        hub.publish(step(u32::try_from(MAX_RECEIPTS)?)?, warning())
            .is_err()
    );
    assert!(hub.join(session(1)?, 1));
    publish(&hub, 0)?;
    assert_eq!(hub.take(session(1)?, 1), None);
    Ok(())
}

#[test]
fn raid_notice_acknowledgement_reclaims_receipt_capacity_and_retains_queued_message() -> TestResult
{
    let hub = ServerMessageHub::default();
    for ordinal in 0..MAX_RECEIPTS {
        publish(&hub, u32::try_from(ordinal)?)?;
    }
    let next = u32::try_from(MAX_RECEIPTS)?;
    assert!(hub.publish(step(next)?, warning()).is_err());
    hub.acknowledge(step(0)?)
        .map_err(|()| "acknowledgement refused")?;
    let a = session(1)?;
    assert!(hub.join(a, 1));
    publish(&hub, next)?;
    hub.acknowledge(step(next)?)
        .map_err(|()| "acknowledgement refused")?;
    hub.acknowledge(step(next)?)
        .map_err(|()| "replayed acknowledgement refused")?;
    assert_eq!(hub.take(a, 1), Some(warning()));
    assert_eq!(hub.take(a, 1), None);
    publish(&hub, next + 1)?;
    assert_eq!(hub.take(a, 1), Some(warning()));
    Ok(())
}

#[test]
fn raid_notice_terminal_ack_reclaims_uncertain_receipts_across_generations_without_dropping_queue()
-> TestResult {
    let hub = ServerMessageHub::default();
    for ordinal in 0..MAX_RECEIPTS - 2 {
        publish(&hub, u32::try_from(ordinal)?)?;
    }
    let a = session(1)?;
    assert!(hub.join(a, 1));
    publish(&hub, u32::try_from(MAX_RECEIPTS - 2)?)?;
    publish(&hub, u32::try_from(MAX_RECEIPTS - 1)?)?;
    let mut successor = step(0)?;
    successor.firing_id = id(502);
    assert!(hub.publish(successor, warning()).is_err());
    let mut lost = step(u32::try_from(MAX_RECEIPTS)?)?;
    lost.generation = ScopeOwnershipGeneration::new(2).map_err(|error| format!("{error:?}"))?;
    hub.acknowledge_end(lost)
        .map_err(|()| "terminal acknowledgement refused")?;
    assert_eq!(hub.take(a, 1), Some(warning()));
    assert_eq!(hub.take(a, 1), Some(warning()));
    assert_eq!(hub.take(a, 1), None);
    hub.publish(successor, warning())
        .map_err(|()| "successor publication refused")?;
    assert_eq!(hub.take(a, 1), Some(warning()));
    hub.acknowledge_end(lost)
        .map_err(|()| "terminal replay refused")?;
    hub.publish(successor, warning())
        .map_err(|()| "successor replay refused")?;
    assert_eq!(hub.take(a, 1), None);
    Ok(())
}

#[test]
fn raid_notice_wakes_outbound_without_a_timer_and_survives_cancelled_poll() -> TestResult {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let hub = ServerMessageHub::default();
    let a = session(1)?;
    assert!(hub.join(a, 1));
    let mut context = Context::from_waker(Waker::noop());
    {
        let mut waiting = std::pin::pin!(hub.wait(a, 1));
        assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Pending));
    }
    publish(&hub, 0)?;
    let mut waiting = std::pin::pin!(hub.wait(a, 1));
    assert!(matches!(
        waiting.as_mut().poll(&mut context),
        Poll::Ready(())
    ));
    assert_eq!(hub.take(a, 1), Some(warning()));
    let mut waiting = std::pin::pin!(hub.wait(a, 1));
    assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Pending));
    publish(&hub, 1)?;
    assert!(matches!(
        waiting.as_mut().poll(&mut context),
        Poll::Ready(())
    ));
    Ok(())
}

include!("raid_notices_connection_tests.rs");

#[test]
fn party_loot_backlog_cannot_block_staff_raid_or_personal_notices() -> TestResult {
    let hub = ServerMessageHub::default();
    let (busy, peer) = (session(1)?, session(2)?);
    assert!(hub.join_selected(busy, 1, &party_loot_selection()?));
    assert!(hub.join(peer, 1));

    let loot = PartyLootNotice {
        dropped_tracker_fragments: 0,
        text: "Loot of Rat: 1 × gold coin".into(),
        tracker: None,
    };
    for _ in 0..=MAX_ANNOUNCEMENTS {
        hub.send_party_loot(
            (busy, Some(1)),
            &[(busy, 1, false)],
            "",
            std::slice::from_ref(&loot),
        );
    }
    hub.staff_publish("broadcast", None, "Staff broadcast")
        .map_err(|()| "staff broadcast refused due to loot backlog")?;
    hub.staff_publish("notify", Some(busy), "Staff notify")
        .map_err(|()| "staff notify refused due to loot backlog")?;
    publish(&hub, 0)?;
    let personal = ServerMessage::Advance("Personal notice".into());
    assert!(hub.send_current(busy, personal.clone()));
    assert!(hub.send_team_finder(busy, 1, "Team Finder feedback"));
    let soulpit = ServerMessage::Advance("Soulpit complete".into());
    hub.send_soulpit_completion(busy, 1, id(30), &soulpit)
        .map_err(|()| "soulpit completion refused due to loot backlog")?;

    assert_eq!(
        hub.take(busy, 1),
        Some(ServerMessage::Warning("Staff broadcast".into()))
    );
    assert_eq!(
        hub.take(busy, 1),
        Some(ServerMessage::StatusText("Staff notify".into()))
    );
    assert_eq!(hub.take(busy, 1), Some(warning()));
    assert_eq!(hub.take(busy, 1), Some(personal));
    let team_finder = hub
        .take_notification(busy, 1)
        .ok_or("Team Finder feedback")?;
    assert_eq!(team_finder.category, ServerMessageCategory::TeamFinder);
    assert_eq!(hub.take(busy, 1), Some(soulpit));
    assert_eq!(
        hub.take(peer, 1),
        Some(ServerMessage::Warning("Staff broadcast".into()))
    );
    assert_eq!(hub.take(peer, 1), Some(warning()));
    assert_eq!(hub.take(busy, 1), Some(ServerMessage::PartyLoot(loot)));
    Ok(())
}

#[test]
fn party_loot_backlog_reports_evicted_tracker_fragments() -> TestResult {
    use oteryn_protocol_oteryn::{analyser::AnalyserItemCount, zones_nologout::PartyLootTracker};
    use std::num::{NonZeroU16, NonZeroU32};

    let hub = ServerMessageHub::default();
    let (source, peer) = (session(1)?, session(2)?);
    assert!(hub.join_selected(source, 1, &party_loot_selection()?));
    assert!(hub.join_selected(peer, 1, &party_loot_selection()?));
    let mut loot = PartyLootNotice {
        text: "Loot of Rat: 1 × gold coin".into(),
        tracker: Some(PartyLootTracker {
            race: None,
            items: vec![AnalyserItemCount {
                item_type: NonZeroU32::MIN,
                count: NonZeroU16::MIN,
            }],
        }),
        dropped_tracker_fragments: 0,
    };
    for index in 0..3 * MAX_ANNOUNCEMENTS {
        if index == 2 * MAX_ANNOUNCEMENTS {
            loot.tracker = None;
        }
        hub.send_party_loot(
            (source, Some(1)),
            &[(source, 1, true), (peer, 1, true)],
            "",
            std::slice::from_ref(&loot),
        );
    }

    let analyser = super::super::analyser::AnalyserStreams::default();
    let peer_connection = connected(2, 1)?;
    let actor = peer_connection.runtime_actor.ok_or("peer actor")?;
    assert_eq!(analyser.snapshot(actor, peer, 1, None), Some(false));
    for _ in 0..MAX_ANNOUNCEMENTS {
        assert_eq!(
            hub.take(source, 1),
            Some(ServerMessage::PartyLoot(loot.clone()))
        );
        let Some(ServerNotification {
            message: ServerMessage::PartyLoot(notice),
            ..
        }) = hub.take_for_connection(peer_connection)
        else {
            return Err("missing surviving party loot notice".into());
        };
        assert_eq!(notice.tracker, None);
        assert_eq!(notice.dropped_tracker_fragments, 2);
    }
    assert!(hub.take(peer, 1).is_none());
    assert!(
        analyser.next(actor, peer, 1).is_none(),
        "party loot eviction must not enqueue a personal analyser loss"
    );
    Ok(())
}

#[tokio::test]
async fn party_loot_overflow_preserves_capability_798_wire_bytes() -> TestResult {
    use crate::gameplay_transport::capabilities::{
        PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_protocol_oteryn::{
        analyser::{AnalyserFact, AnalyserItemCount, encode_analyser_fact},
        zones_nologout::{
            CAPABILITY_PARTY_LOOT_NOTICE_V1, DELTA_TYPE_PARTY_LOOT_NOTICE_V1, PartyLootTracker,
        },
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let source = session(1)?;
    let mut connection = connected(2, 1)?;
    let peer = connection.game_session_id;
    connection.continuity.selected_capabilities = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        &[
            CAPABILITY_ZONES_NOLOGOUT_V1,
            CAPABILITY_PARTY_LOOT_NOTICE_V1,
        ],
    )
    .ok_or("party loot capability selection")?;
    for keep_tracker in [false, true] {
        let hub = ServerMessageHub::default();
        assert!(hub.join_selected(source, 1, &connection.continuity.selected_capabilities));
        assert!(hub.join_selected(peer, 1, &connection.continuity.selected_capabilities));
        let item = AnalyserItemCount {
            item_type: NonZeroU32::MIN,
            count: NonZeroU16::MIN,
        };
        let text = "Loot of Rat: 1 coin";
        let mut loot = PartyLootNotice {
            text: text.into(),
            tracker: Some(PartyLootTracker {
                race: None,
                items: vec![item],
            }),
            dropped_tracker_fragments: 0,
        };
        for _ in 0..MAX_ANNOUNCEMENTS {
            hub.send_party_loot(
                (source, Some(1)),
                &[(peer, 1, true)],
                "",
                std::slice::from_ref(&loot),
            );
        }
        if !keep_tracker {
            loot.tracker = None;
        }
        hub.send_party_loot((source, Some(1)), &[(peer, 1, true)], "", &[loot]);
        for _ in 1..MAX_ANNOUNCEMENTS {
            assert!(hub.take(peer, 1).is_some());
        }
        let notice = hub
            .take_for_connection(connection)
            .ok_or("surviving party loot notice")?;
        let (mut reader, mut writer) = tokio::io::duplex(8192);
        let mut admitted = connection;
        let mut sequence = 0;
        super::super::connection::test_emit_server_notice(
            &mut writer,
            &mut admitted,
            &mut sequence,
            &notice,
        )
        .await
        .ok_or("party loot wire emission")?;
        drop(writer);
        let frame = super::super::tcp_tls::read_frame(&mut reader).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
        assert_eq!(delta.delta_type, DELTA_TYPE_PARTY_LOOT_NOTICE_V1);
        assert_eq!(delta.dropped_party_loot_tracker_fragments, 1);
        // Capability 798 clients accept text (field 1) and optional loot (field 2).
        let mut expected = vec![0x0a, u8::try_from(text.len())?];
        expected.extend_from_slice(text.as_bytes());
        if keep_tracker {
            let tracker = encode_analyser_fact(&AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![item],
                gold: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            expected.extend_from_slice(&[0x12, u8::try_from(tracker.len())?]);
            expected.extend_from_slice(&tracker);
        }
        assert_eq!(
            delta.payload, expected,
            "capability 798 with tracker={keep_tracker}"
        );
        assert_eq!(sequence, 1);
    }
    Ok(())
}

#[test]
fn loot_reports_keep_their_fragments_and_reserved_raid_capacity() -> TestResult {
    let hub = ServerMessageHub::default();
    let (owner, outsider) = (session(1)?, session(2)?);
    assert!(hub.join(owner, 1));
    assert!(hub.join(outsider, 1));
    let report = [
        "Loot of a demon: 11 gold coins,".into(),
        "an ice rapier.".into(),
    ];
    for _ in 0..MAX_LOOT_REPORTS {
        assert!(hub.send_loot_report(owner, &report));
    }
    assert!(!hub.send_loot_report(owner, &report));
    publish(&hub, 0)?;
    assert_eq!(hub.take(owner, 1), Some(warning()));
    assert_eq!(hub.take(outsider, 1), Some(warning()));
    assert_eq!(hub.take(outsider, 1), None);
    for _ in 0..MAX_LOOT_REPORTS {
        for line in &report {
            assert_eq!(
                hub.take(owner, 1),
                Some(ServerMessage::StatusText(line.clone()))
            );
        }
    }
    assert_eq!(hub.take(owner, 1), None);
    Ok(())
}

#[tokio::test]
async fn party_loot_negotiation_preserves_legacy_bytes_and_nonsharing_chat() -> TestResult {
    use crate::gameplay_transport::capabilities::{
        PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use oteryn_protocol_oteryn::{analyser::AnalyserItemCount, zones_nologout::PartyLootTracker};
    use std::num::{NonZeroU16, NonZeroU32};

    let hub = ServerMessageHub::default();
    let source = session(1)?;
    let mut legacy = connected(2, 1)?;
    legacy.continuity.selected_capabilities = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        &[CAPABILITY_ZONES_NOLOGOUT_V1],
    )
    .ok_or("legacy capability selection")?;
    let modern = session(3)?;
    let selected = party_loot_selection()?;
    assert!(hub.join_selected(source, 1, &selected));
    assert!(hub.join_selected(
        legacy.game_session_id,
        1,
        &legacy.continuity.selected_capabilities
    ));
    assert!(hub.join_selected(modern, 1, &selected));

    let text = "Loot of Rat: 1 gold coin";
    let legacy_text = format!("{text}.");
    hub.send_party_loot(
        (source, Some(1)),
        &[(legacy.game_session_id, 1, true), (modern, 1, false)],
        &legacy_text,
        &[PartyLootNotice {
            text: text.into(),
            tracker: Some(PartyLootTracker {
                race: None,
                items: vec![AnalyserItemCount {
                    item_type: NonZeroU32::MIN,
                    count: NonZeroU16::MIN,
                }],
            }),
            dropped_tracker_fragments: 0,
        }],
    );
    let later = ServerMessage::StatusText("Later status".into());
    assert!(hub.send_current(legacy.game_session_id, later.clone()));
    let notice = hub.take_for_connection(legacy).ok_or("legacy party loot")?;
    let (mut reader, mut writer) = tokio::io::duplex(8192);
    let mut sequence = 0;
    super::super::connection::test_emit_server_notice(
        &mut writer,
        &mut legacy,
        &mut sequence,
        &notice,
    )
    .await
    .ok_or("legacy wire emission")?;
    let bytes = super::super::tcp_tls::read_frame(&mut reader).await?;
    let mut payload = vec![0x12, u8::try_from(legacy_text.len())?];
    payload.extend_from_slice(legacy_text.as_bytes());
    let expected = oteryn_protocol_oteryn::encode_state_delta(1, 1, 57, 0, 1, 1, &payload)?;
    assert_eq!(bytes, expected);
    assert_eq!(sequence, 1);
    assert_eq!(hub.take(legacy.game_session_id, 1), Some(later));
    assert_eq!(hub.take(legacy.game_session_id, 1), None);
    assert_eq!(
        hub.take(modern, 1),
        Some(ServerMessage::PartyLoot(PartyLootNotice {
            text: text.into(),
            tracker: None,
            dropped_tracker_fragments: 0,
        }))
    );
    assert_eq!(hub.take(modern, 1), None);
    Ok(())
}

fn enqueue_channel_broadcast(
    runtime: &tokio::sync::Mutex<crate::foundation::ChannelRuntimeV1>,
    messages: &ChannelMessages,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    publication_id: [u8; 16],
    text: &str,
) -> Result<(), ChannelBroadcastRefusal> {
    let notice = ChannelNotice {
        scope,
        generation,
        publication_id,
        target: None,
        text,
    };
    let recipients = messages.recipients(&notice)?;
    messages.publish(runtime, &notice, recipients)
}

#[test]
fn channel_broadcast_rejects_stale_authority_and_replays_to_the_original_snapshot() -> TestResult {
    use crate::foundation::{
        ChannelContentPin, ChannelRuntimeV1, NodeId, RuntimeScopeRefV1, WorldId,
    };
    let world = WorldId::decode(&id(600))?;
    let channel = ChannelId::decode(&id(601))?;
    let scope = RuntimeScopeRefV1::channel(world, channel);
    let generation = ScopeOwnershipGeneration::new(1)?;
    let runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(605))?,
        1,
        generation.get(),
        1,
        "runtime-scope-assignment:1",
        2,
        ChannelContentPin::test(world),
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut runtime = tokio::sync::Mutex::new(runtime);
    let messages = ChannelMessages::default();
    let hub = messages.hub();
    let current = session(11)?;
    let late = session(12)?;
    let publication = id(606);
    let text = "Market opens at dawn.";
    assert!(hub.join(current, 2));

    let foreign_world = RuntimeScopeRefV1::channel(WorldId::decode(&id(608))?, channel);
    let foreign_channel = RuntimeScopeRefV1::channel(world, ChannelId::decode(&id(607))?);
    for wrong_scope in [foreign_world, foreign_channel] {
        assert_eq!(
            enqueue_channel_broadcast(
                &runtime,
                &messages,
                wrong_scope,
                generation,
                publication,
                text
            ),
            Err(ChannelBroadcastRefusal::StaleScope)
        );
    }
    assert_eq!(
        enqueue_channel_broadcast(
            &runtime,
            &messages,
            scope,
            ScopeOwnershipGeneration::new(2)?,
            publication,
            text,
        ),
        Err(ChannelBroadcastRefusal::StaleScope)
    );
    assert_eq!(
        enqueue_channel_broadcast(&runtime, &messages, scope, generation, publication, ""),
        Err(ChannelBroadcastRefusal::PublicationRefused)
    );
    assert_eq!(hub.take(current, 2), None);

    assert_eq!(
        enqueue_channel_broadcast(&runtime, &messages, scope, generation, publication, text),
        Ok(())
    );
    assert_eq!(hub.take_notification(current, 1), None);
    assert_eq!(
        hub.take_notification(current, 2),
        Some(ServerNotification {
            message: ServerMessage::Warning(text.into()),
            category: ServerMessageCategory::Global,
        })
    );
    assert!(hub.join(late, 1));
    assert_eq!(
        enqueue_channel_broadcast(&runtime, &messages, scope, generation, publication, text),
        Ok(())
    );
    assert_eq!(
        enqueue_channel_broadcast(
            &runtime,
            &messages,
            scope,
            generation,
            publication,
            "Changed."
        ),
        Err(ChannelBroadcastRefusal::PublicationRefused)
    );
    assert_eq!(hub.take(current, 2), None);
    assert_eq!(hub.take(late, 1), None);

    runtime.get_mut().retire_owner_cycle();
    assert_eq!(
        enqueue_channel_broadcast(&runtime, &messages, scope, generation, id(609), text),
        Err(ChannelBroadcastRefusal::StaleScope)
    );
    assert_eq!(hub.take(current, 2), None);
    assert_eq!(hub.take(late, 1), None);
    Ok(())
}

#[test]
fn channel_message_reaches_only_the_accepted_connection() -> TestResult {
    use crate::foundation::{
        ChannelContentPin, ChannelRuntimeV1, NodeId, RuntimeScopeRefV1, WorldId,
    };
    let world = WorldId::decode(&id(600))?;
    let channel = ChannelId::decode(&id(601))?;
    let runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(605))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        ChannelContentPin::test(world),
    )
    .map_err(|error| format!("{error:?}"))?;
    let runtime = tokio::sync::Mutex::new(runtime);
    let messages = ChannelMessages::default();
    let hub = messages.hub();
    let (target, other) = (session(11)?, session(12)?);
    assert!(hub.join(target, 2) && hub.join(other, 1));
    let notice = ChannelNotice {
        scope: RuntimeScopeRefV1::channel(world, channel),
        generation: ScopeOwnershipGeneration::new(1)?,
        publication_id: id(606),
        target: Some((target, 2)),
        text: "Please contact support.",
    };
    let refused = Err(ChannelBroadcastRefusal::PublicationRefused);
    assert_eq!(messages.recipients(&notice), Ok(1));

    // The accepted connection is replaced between the plan and the publication.
    assert!(hub.join(target, 3));
    assert_eq!(messages.publish(&runtime, &notice, 1), refused);
    assert_eq!(messages.recipients(&notice), Ok(0));
    assert_eq!(hub.take(target, 3), None);

    let current = ChannelNotice {
        target: Some((target, 3)),
        ..notice
    };
    {
        let _held = runtime.try_lock()?;
        assert_eq!(
            messages.publish(&runtime, &current, 1),
            Err(ChannelBroadcastRefusal::Busy)
        );
    }
    assert_eq!(messages.publish(&runtime, &current, 1), Ok(()));
    assert_eq!(messages.publish(&runtime, &current, 1), Ok(()));
    assert_eq!(
        hub.take(target, 3),
        Some(ServerMessage::StatusText(notice.text.into()))
    );
    assert_eq!(hub.take(target, 3), None);
    assert_eq!(hub.take(other, 1), None);

    // A broadcast whose recipient set changed publishes to nobody.
    let everyone = ChannelNotice {
        target: None,
        publication_id: id(607),
        ..notice
    };
    assert_eq!(messages.recipients(&everyone), Ok(2));
    assert!(hub.join(session(13)?, 1));
    assert_eq!(messages.publish(&runtime, &everyone, 2), refused);
    assert_eq!(hub.take(target, 3), None);
    assert_eq!(messages.publish(&runtime, &everyone, 3), Ok(()));
    // A retained publication keeps the count it reached.
    hub.leave(other, 1);
    assert_eq!(messages.recipients(&everyone), Ok(3));
    messages.forget(id(607));
    assert_eq!(messages.recipients(&everyone), Ok(2));
    Ok(())
}

fn party_loot_selection() -> TestResult<SelectedCapabilities> {
    let mut supported = [
        CAPABILITY_ZONES_NOLOGOUT_V1,
        CAPABILITY_BOSS_DEFEATED_V1,
        CAPABILITY_SERVER_MESSAGE_CATEGORY_V1,
        oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PARTY_LOOT_NOTICE_V1,
    ];
    supported.sort_unstable();
    SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
        &supported,
    )
    .ok_or_else(|| "party loot capabilities".into())
}
