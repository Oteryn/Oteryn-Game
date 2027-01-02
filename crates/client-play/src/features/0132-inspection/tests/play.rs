use super::feature_0098_quick_loot::peer;
struct Selected;
impl crate::play::Stepper for Selected {
    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        Ok(())
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }
    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }

    fn server_mechanic_selected(&self, _: u32) -> bool {
        true
    }
}
#[test]
fn cp02_0132_inspection_scenario() {
    let (link, mut rx, outbox) = crate::play::play_channel();
    assert!(!link.inspect(oteryn_client_ui::inspection::Request::Catalogue(42)));
    outbox.discovery_initialize(&Selected);
    assert!(link.inspect(oteryn_client_ui::inspection::Request::Catalogue(42)));
    assert!(
        matches!(rx.try_recv(), Ok(crate::combat_input::PlayCommand::ServerMechanic(command)) if command.capability == 132 && command.command_type == 153)
    );
}

#[test]
fn late_target_inspection_and_refusal_do_not_overwrite_newer_battle_selection()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L13-234
    use oteryn_client_ui::inspection::{Reply, Request, decode_request, encode_reply};
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    let target = |byte| oteryn_session::EntityRef {
        identity: [byte; 16],
        generation: 1,
    };
    let first = Request::Player(target(1));
    assert!(link.inspect(first));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("first inspect command".into());
    };
    assert_eq!(decode_request(&command.payload), Ok(first));
    outbox.discovery_result(
        132,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_reply(&Reply::refused(8)).map_err(|error| format!("{error:?}"))?,
        },
    );
    let second = Request::Player(target(2));
    assert!(link.inspect(second));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("second inspect command".into());
    };
    assert_eq!(decode_request(&command.payload), Ok(second));
    let accepted = Reply {
        status: 1,
        items: vec![],
        requests: vec![],
        catalogue: None,
    };
    outbox.discovery_result(
        132,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: oteryn_session::CommandStatus::Accepted,
            payload: oteryn_client_ui::inspection::encode_player_reply(
                &accepted,
                Some("You see Test."),
            )
            .map_err(|error| format!("{error:?}"))?,
        },
    );
    outbox.discovery_result(
        132,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_reply(&Reply::refused(8)).map_err(|error| format!("{error:?}"))?,
        },
    );
    assert_eq!(link.inspection_panel().reply, Some(accepted));
    assert_eq!(
        link.inspection_panel().player_description.as_deref(),
        Some("You see Test.")
    );
    assert!(link.inspect(first));
    assert!(link.inspection_panel().player_description.is_none());
    Ok(())
}

#[test]
fn cp02_inspection_native_session_scenario() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
    use oteryn_client_ui::inspection::*;
    peer::scenario(|link, push, wait| {
        let reply = Reply {
            status: 1,
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 42,
                count: 2,
                tier: 1,
                name: "Sword".into(),
                attributes: vec![("Attack".into(), "30".into())],
            }],
            requests: vec![],
            catalogue: None,
        };
        push(peer::Exchange {
            command: ServerMechanicCommand {
                capability: 132,
                command_type: 153,
                payload: encode_request(Request::Catalogue(42))
                    .map_err(|error| format!("{error:?}"))?,
            },
            payload: encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
            status: oteryn_session::CommandStatus::Accepted,
        });
        assert!(link.discovery_action(132, 7, &["42".into()], 0));
        wait(&|| link.discovery_panel().inspection.reply.is_some());
        assert!(panel_text(&link.discovery_panel().inspection).contains("Sword"));
        assert!(panel_text(&link.discovery_panel().inspection).contains("Attack: 30"));
        push(peer::Exchange {
            command: ServerMechanicCommand {
                capability: 132,
                command_type: 153,
                payload: encode_request(Request::Catalogue(42))
                    .map_err(|error| format!("{error:?}"))?,
            },
            payload: vec![255],
            status: oteryn_session::CommandStatus::Accepted,
        });
        assert!(link.discovery_action(132, 8, &[], 0));
        wait(&|| !link.discovery_panel().inspection.pending);
        assert!(link.discovery_panel().inspection.reply.is_none());
        assert!(
            link.discovery_panel()
                .inspection
                .feedback
                .contains("invalid")
        );
        Ok(())
    })
}

#[test]
fn gameplay_inspection_option_sets_and_revokes_session_permission()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
    use oteryn_client_ui::inspection::{Reply, Request, encode_reply, encode_request};
    peer::scenario(|link, push, wait| {
        let mut settings = crate::play::SettingsState::new(None);
        for allowed in [true, false] {
            let command = ServerMechanicCommand {
                capability: 132,
                command_type: 153,
                payload: encode_request(Request::Permission {
                    action: if allowed { 4 } else { 5 },
                    target: None,
                })
                .map_err(|e| format!("{e:?}"))?,
            };
            push(peer::Exchange {
                command,
                payload: encode_reply(&Reply::refused(8)).map_err(|e| format!("{e:?}"))?,
                status: oteryn_session::CommandStatus::Accepted,
            });
            settings.preferences.gameplay.allow_inspection = allowed;
            settings.sync_local_preferences(link);
            wait(&|| !link.discovery_panel().inspection.pending);
            settings.sync_local_preferences(link);
        }
        Ok(())
    })
}

#[test]
fn disabling_inspection_sends_revoke_after_unreadable_grant_ack()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::inspection as wire;
    let (link, mut cmds, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.gameplay.allow_inspection = true;
    settings.sync_local_preferences(&link);
    cmds.try_recv()?;
    outbox.discovery_result(
        132,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: vec![],
        },
    );
    settings.preferences.gameplay.allow_inspection = false;
    settings.sync_local_preferences(&link);
    let crate::combat_input::PlayCommand::ServerMechanic(command) = cmds.try_recv()? else {
        return Err("missing revoke".into());
    };
    assert_eq!(
        wire::decode_request(&command.payload).map_err(|e| format!("{e:?}"))?,
        wire::Request::Permission {
            action: 5,
            target: None
        }
    );
    Ok(())
}
