use oteryn_client_runtime::raw_feature::{
    CommandStatus, GatedCommandResult, house_rotation as wire,
};
use oteryn_client_ui::house_furniture_rotation::{Intent, Panel};
#[test]
fn native_rotation_decodes_named_catalogue_and_discards_stale_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let query = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Refresh,
    )?;
    assert_eq!((query.capability, query.kind), (445, 730));
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        query.payload.clone()
    ));
    let catalogue = wire::Catalogue {
        page: 0,
        more: false,
        entries: vec![wire::Entry {
            label: "Wooden cupboard".into(),
            target: wire::Target::Item {
                item: [1; 16],
                expected_revision: 8,
            },
        }],
    };
    let result = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: wire::Reply::Catalogue(catalogue.clone())
            .encode()
            .ok_or("encode")?,
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &query, &result,
    );
    assert!(
        oteryn_client_ui::house_furniture_rotation::panel_text(&panel)
            .contains("Wooden cupboard — Rotate")
    );
    panel.choice = "1".into();
    let rotate = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Rotate,
    )?;
    assert_eq!(wire::Request::decode(&rotate.payload), catalogue.rotate(0));
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        rotate.payload.clone()
    ));
    let result = GatedCommandResult {
        payload: wire::Reply::Applied(wire::UseDisposition::Committed)
            .encode()
            .ok_or("encode")?,
        ..result
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &rotate, &result,
    );
    assert!(panel.catalogue.is_none());
    assert!(
        crate::play::feature_0445_house_furniture_rotation::protocol::command(
            &panel,
            Intent::Rotate
        )
        .is_err()
    );
    let query = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Refresh,
    )?;
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        query.payload.clone()
    ));
    let malformed = GatedCommandResult {
        payload: vec![0, 0],
        ..result
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &query, &malformed,
    );
    assert!(!panel.pending);
    assert!(panel.catalogue.is_none());
    assert!(panel.feedback.contains("Invalid furniture response"));
    Ok(())
}

#[test]
fn native_rotation_displays_refusals_for_rotation_and_catalogue()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0445_house_furniture_rotation::protocol::{apply, command};
    use wire::UseDisposition;

    for (disposition, feedback) in [
        (UseDisposition::Rejected, "The server refused the action"),
        (UseDisposition::StaleState, "Furniture or house access changed. Refresh the list"),
        (UseDisposition::NothingToUse, "That item is no longer available; choose again"),
        (UseDisposition::TooFar, "Too far away."),
        (UseDisposition::NotPossible, "Sorry, not possible."),
        (UseDisposition::Exhausted, "You are exhausted"),
    ] {
        for intent in [Intent::Refresh, Intent::Rotate] {
            let mut panel = Panel {
                selected: true,
                choice: "1".into(),
                catalogue: Some(wire::Catalogue {
                    page: 0,
                    more: false,
                    entries: vec![wire::Entry {
                        label: "Wooden cupboard".into(),
                        target: wire::Target::Item {
                            item: [1; 16],
                            expected_revision: 8,
                        },
                    }],
                }),
                ..Default::default()
            };
            let command = command(&panel, intent)?;
            assert!(oteryn_client_ui::house_furniture_rotation::request(
                &mut panel,
                command.payload.clone(),
            ));
            apply(
                &mut panel,
                &command,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload: wire::Reply::Applied(disposition).encode().ok_or("encode")?,
                },
            );
            assert!(!panel.pending);
            assert!(panel.catalogue.is_none());
            assert_eq!(panel.feedback, feedback);
        }
    }
    Ok(())
}

#[test]
fn session_delivers_furniture_catalogue_and_rotation_replies()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::{
        combat_input::{CombatCommand, CombatReport},
        play::{Stepper, play_channel, run_session},
    };
    use oteryn_client_runtime::raw_feature::FeatureCommand;
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
    use std::time::Duration;

    struct Peer {
        exchanges: std::collections::VecDeque<(wire::Request, Vec<u8>)>,
        idle: tokio::sync::mpsc::UnboundedSender<usize>,
    }

    impl Stepper for Peer {
        fn feature_selected(&self, capability: u32) -> bool {
            capability == wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1
        }
        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            let (request, payload) = self
                .exchanges
                .pop_front()
                .ok_or(SessionError::SessionUnusable)?;
            assert_eq!(command.capability, wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1);
            assert_eq!(command.kind, wire::COMMAND);
            assert_eq!(wire::Request::decode(&command.payload), Some(request));
            let sequence = 2 - self.exchanges.len() as u64;
            Ok(GatedCommandResult {
                command_id: sequence,
                server_sequence: sequence,
                status: CommandStatus::Accepted,
                payload,
            })
        }
        async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
            let _ = self.idle.send(self.exchanges.len());
            tokio::time::sleep(duration).await;
            Ok(())
        }
        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }
        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }
        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }
        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }
    }

    async fn idle_after(
        idle: &mut tokio::sync::mpsc::UnboundedReceiver<usize>,
        remaining: usize,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        tokio::time::timeout(Duration::from_secs(3), async {
            while idle.recv().await.ok_or("session ended")? != remaining {}
            Ok::<_, &str>(())
        })
        .await??;
        Ok(())
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let catalogue = wire::Catalogue {
                        page: 0,
                        more: false,
                        entries: vec![wire::Entry {
                            label: "Wooden cupboard".into(),
                            target: wire::Target::Item {
                                item: [1; 16],
                                expected_revision: 8,
                            },
                        }],
                    };
                    let exchanges = [
                        (
                            wire::Request::Query(0),
                            wire::Reply::Catalogue(catalogue.clone()).encode().ok_or("catalogue")?,
                        ),
                        (
                            catalogue.rotate(0).ok_or("rotation request")?,
                            wire::Reply::Applied(wire::UseDisposition::Committed)
                                .encode()
                                .ok_or("rotation reply")?,
                        ),
                    ]
                    .into();
                    let (link, commands, outbox) = play_channel();
                    let (idle, mut idle_rx) = tokio::sync::mpsc::unbounded_channel();
                    let task = tokio::spawn(run_session(Peer { exchanges, idle }, commands, outbox));

                    idle_after(&mut idle_rx, 2).await?;
                    link.house_rotation_open();
                    assert!(link.house_rotation_panel().pending);
                    idle_after(&mut idle_rx, 1).await?;
                    let panel = link.house_rotation_panel();
                    assert!(!panel.pending, "catalogue reply left rotation pending");
                    assert_eq!(panel.catalogue, Some(catalogue));

                    link.house_rotation_edit("1".into());
                    link.house_rotation_request(Intent::Rotate);
                    assert!(link.house_rotation_panel().pending);
                    idle_after(&mut idle_rx, 0).await?;
                    let panel = link.house_rotation_panel();
                    assert!(!panel.pending, "rotation reply left rotation pending");
                    assert!(panel.catalogue.is_none());
                    assert_eq!(panel.feedback, "Furniture rotated. Refresh the list");
                    drop(link);
                    task.await?;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "rotation scenario thread failed")?
}
