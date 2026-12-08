use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdmissionConsumer {
    Returner,
    ServerInfo,
    Highscores,
    Support,
}

fn adm_case(row: StashRowCase, consumer: AdmissionConsumer) -> Result<(), WireError> {
    wire_test(async move {
        use crate::play::feature_0011_world_interaction::protocol::use_receipts::identity;
        use oteryn_client_runtime::support_intake;
        use oteryn_session::{daily_reward::returner, server_info};
        let (link, mut commands, outbox) = play_channel();
        let approval = tempfile::tempdir()?;
        let file = approval.path().join("approved-crash.txt");
        let (capability, kind, payload) = match consumer {
            AdmissionConsumer::Returner => {
                outbox.daily_reward_initialize(true, false);
                link.returner_reward_request(false);
                (
                    182,
                    returner::QUERY,
                    returner::Reply {
                        state: 1,
                        id: Some(identity(9)),
                    }
                    .encode()?,
                )
            }
            AdmissionConsumer::ServerInfo => {
                outbox.server_info_initialize(true);
                link.server_info_request(server_info::Query::Quests);
                (
                    500,
                    server_info::COMMAND_TYPE_SERVER_INFO_QUERY,
                    server_info::Reply::Quests(Vec::new())
                        .encode()
                        .ok_or("quest titles")?,
                )
            }
            AdmissionConsumer::Highscores => {
                outbox.highscores_initialize(true, false, false);
                link.highscores_request(oteryn_client_ui::highscores::Action::Refresh);
                (9, 14, Vec::new())
            }
            AdmissionConsumer::Support => {
                std::fs::write(&file, "Reference: approved report")?;
                link.queue_support_at(approval.path());
                (
                    support_intake::CAPABILITY_SUPPORT_INTAKE_V1,
                    support_intake::CRASH,
                    vec![1],
                )
            }
        };
        let marker = commands.try_recv()?;
        assert!(
            matches!(marker, PlayCommand::RegisteredExchange { .. }),
            "adm {row:?}/{consumer:?} must enter the registered FIFO"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return Err("missing registered marker".into());
        };
        let attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("registered admission attempt")?;
        let mut caps = [6, 21, capability];
        caps.sort_unstable();
        let (session, stream) = wire_admission(1, &caps, None).await?;
        let mut session = session?;
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let mut peer = Peer(stream);
        if row == StashRowCase::A0 {
            link.request_logout();
            let reply =
                crate::play::session_loop::registered_exchange(&mut session, &attempt).await;
            assert!(matches!(
                reply,
                Err(SessionError::LogoutInterrupted { sent: false })
            ));
            assert!(attempt.progress.command_id().is_none());
            assert!(outbox.logout_pending());
            return Ok(());
        }
        let (result, id) = tokio::join!(
            crate::play::session_loop::registered_exchange(&mut session, &attempt),
            async {
                let (id, _) = peer.request(kind).await?;
                if row == StashRowCase::A1 {
                    link.request_logout();
                }
                let status = if consumer == AdmissionConsumer::Highscores {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                peer.reply(id, status, &payload).await?;
                Ok::<_, WireError>(id)
            },
        );
        assert_eq!(attempt.progress.command_id(), Some(id?));
        outbox.hold_registered_reply(attempt.id, result)?;
        if matches!(
            row,
            StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
        ) {
            link.request_logout();
        }
        match row {
            StashRowCase::A1 | StashRowCase::A2 => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                let mailbox = lock(&outbox.0);
                match consumer {
                    AdmissionConsumer::Returner => assert!(mailbox.daily_reward.returner.pending),
                    AdmissionConsumer::ServerInfo => {
                        assert!(!mailbox.server_info.pending.is_empty())
                    }
                    AdmissionConsumer::Highscores => assert!(mailbox.highscores.pending),
                    AdmissionConsumer::Support => assert!(file.exists()),
                }
            }
            StashRowCase::F => {
                outbox.logout_refused(None);
                assert!(!outbox.logout_pending());
                let mailbox = lock(&outbox.0);
                match consumer {
                    AdmissionConsumer::Returner => {
                        assert_eq!(mailbox.daily_reward.returner_notified, Some(identity(9)))
                    }
                    AdmissionConsumer::ServerInfo => {
                        assert!(mailbox.server_info.pending.is_empty())
                    }
                    AdmissionConsumer::Highscores => assert!(!mailbox.highscores.pending),
                    AdmissionConsumer::Support => assert!(!file.exists()),
                }
            }
            StashRowCase::E => {
                outbox.accepted_logout_request();
                assert!(outbox.logout_pending());
                assert!(outbox.next_registered_exchange().is_none());
                if consumer == AdmissionConsumer::Support {
                    assert!(!file.exists());
                }
            }
            StashRowCase::H0 | StashRowCase::H1 => {
                {
                    let mut mailbox = lock(&outbox.0);
                    assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
                    match consumer {
                        AdmissionConsumer::Returner => {
                            assert!(!mailbox.daily_reward.returner.pending);
                            assert_eq!(mailbox.daily_reward.returner_notified, None);
                        }
                        AdmissionConsumer::ServerInfo => {
                            assert!(mailbox.server_info.pending.is_empty())
                        }
                        AdmissionConsumer::Highscores => assert!(!mailbox.highscores.pending),
                        AdmissionConsumer::Support => assert!(file.exists()),
                    }
                }
                outbox.flush_support_settlements();
                if consumer == AdmissionConsumer::Support {
                    assert!(!file.exists());
                }
            }
            StashRowCase::A0 => return Err("unsent row already resolved".into()),
        }
        Ok(())
    })
}

macro_rules! adm_rows {
    ($($test:ident: $row:ident, $kind:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            adm_case(StashRowCase::$row, AdmissionConsumer::$kind)
        }
    )*};
}

adm_rows! {
    adm_a0_returner: A0, Returner;
    adm_a0_server_info: A0, ServerInfo;
    adm_a0_highscores: A0, Highscores;
    adm_a0_support: A0, Support;
    adm_a1_returner: A1, Returner;
    adm_a1_server_info: A1, ServerInfo;
    adm_a1_highscores: A1, Highscores;
    adm_a1_support: A1, Support;
    adm_a2_returner: A2, Returner;
    adm_a2_server_info: A2, ServerInfo;
    adm_a2_highscores: A2, Highscores;
    adm_a2_support: A2, Support;
    adm_f_returner: F, Returner;
    adm_f_server_info: F, ServerInfo;
    adm_f_highscores: F, Highscores;
    adm_f_support: F, Support;
    adm_e_returner: E, Returner;
    adm_e_server_info: E, ServerInfo;
    adm_e_highscores: E, Highscores;
    adm_e_support: E, Support;
    adm_h0_returner: H0, Returner;
    adm_h0_server_info: H0, ServerInfo;
    adm_h0_highscores: H0, Highscores;
    adm_h0_support: H0, Support;
    adm_h1_returner: H1, Returner;
    adm_h1_server_info: H1, ServerInfo;
    adm_h1_highscores: H1, Highscores;
    adm_h1_support: H1, Support;
}
