use super::*;

#[test]
fn proficiency_matched_outcome_survives_resets_until_panel_opens() -> TestResult {
    check_matched_outcome_after_reset(&["disconnect", "logout", "scope"], false, false)
}

#[test]
fn proficiency_matched_outcome_survives_houses_query_with_trailing_space() -> TestResult {
    check_matched_outcome_after_reset(&["scope"], true, false)
}

#[test]
fn proficiency_projected_matched_outcomes_survive_resets() -> TestResult {
    check_matched_outcome_after_reset(&["disconnect", "logout", "scope"], false, true)
}

fn check_matched_outcome_after_reset(
    resets: &'static [&'static str],
    query_house: bool,
    project_first: bool,
) -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    use oteryn_platform_client::native_login::PublicClass;

    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread().build()?.block_on(async {
            let mut outcomes = Vec::new();
            for &reset in resets {
                for (kind, payload, reply, expected) in [
                    (
                        378,
                        vec![0, 0, 1, 2, 0, 0],
                        Reply::Selected(SelectPerkReply {
                            result: SelectPerkResult::Accepted,
                            selections: vec![Some(0)],
                        }),
                        "Selection: Accepted; levels: [Some(0)]",
                    ),
                    (
                        379,
                        ModificationRequest {
                            definition: std::num::NonZeroU32::new(258).ok_or("weapon definition")?,
                            slot: 1,
                            operation: ModificationOperation::Modify { level: 0 },
                            expected_revision: 123,
                        }.encode(),
                        Reply::Modified(ModificationReply {
                            result: ModificationResult::Accepted,
                            slot: None,
                        }),
                        "Modification: Accepted; slot: None",
                    ),
                ] {
                    let character = format!("matched-{reset}-{kind}-{query_house}-{project_first}");
                    let queries = Arc::new(Mutex::new(Vec::new()));
                    let mut peer = Peer {
                        paid: Arc::default(),
                        receipt: Some(ReceiptPeer {
                            session: 1,
                            next_command_id: 31,
                            response: Some(LookupReply::Decoded(reply)),
                            selected: true,
                            queries: queries.clone(),
                            ready: None,
                        }),
                    };
                    let admit = || {
                        let (link, commands, outbox) =
                            crate::play::PlayLink::admitted_play_channel(WORLD_A, &character);
                        link.house_world(WORLD_A);
                        (link, commands, outbox)
                    };
                    let (_link, _commands, outbox) = admit();
                    assert!(matches!(
                        receipt::exchange(
                            &mut peer,
                            &receipt::Admission::new(&outbox),
                            &FeatureCommand { capability: 195, kind, payload },
                            receipt::submission_stamp(),
                        )
                        .await,
                        Err(SessionError::Io(_))
                    ));

                    peer.receipt.as_mut().ok_or("receipt peer")?.session = 2;
                    let (link, mut commands, outbox) = admit();
                    outbox.weapon_proficiency_initialize(true);
                    outbox.scope_publish(&mut peer);
                    let mut admission = receipt::Admission::new(&outbox);
                    assert!(!link.weapon_proficiency_is_open());
                    assert!(receipt::recover(&mut peer, &outbox, &mut admission).await?);
                    assert_eq!(link.weapon_proficiency_recovery_text().as_deref(), Some(expected));
                    assert!(link.weapon_proficiency_panel().result.is_none());
                    if project_first {
                        let labels = link.bevy_item_details_link().test_proficiency_open_text()?;
                        assert!(labels.iter().flat_map(|label| label.lines()).any(|line| line == expected));
                        assert!(matches!(
                            commands.try_recv()?,
                            crate::combat_input::PlayCommand::Feature(command) if command.kind == 660
                        ));
                    }
                    let (link, mut commands, outbox, mut admission) = match reset {
                        "scope" => {
                            peer.receipt.as_mut().ok_or("receipt peer")?.session = 3;
                            assert!(outbox.scope_publish(&mut peer));
                            link.scope_presented(receipt_session(3));
                            outbox.scope_initialized();
                            (link, commands, outbox, admission)
                        }
                        _ => {
                            if reset == "logout" {
                                outbox.accepted_logout_request();
                            } else {
                                outbox.end(PublicClass::SessionUnavailable);
                            }
                            assert_eq!(link.weapon_proficiency_panel(), Default::default());
                            let (link, commands, outbox) = admit();
                            let admission = receipt::Admission::new(&outbox);
                            (link, commands, outbox, admission)
                        }
                    };
                    assert!(link.weapon_proficiency_panel().result.is_none());
                    assert!(receipt::recover(&mut peer, &outbox, &mut admission).await?);
                    assert!(link.weapon_proficiency_panel().result.is_none());
                    outbox.weapon_proficiency_initialize(true);
                    if query_house {
                        link.bevy_house_list_fixture();
                        link.house_world(WORLD_A);
                        link.test_proficiency_after_houses_world_edit(
                            &format!("{WORLD_A} "),
                            "Query",
                            false,
                        )?;
                        let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                            .ok_or("receipt fixture WorldId")?;
                        let expected_query =
                            oteryn_client_runtime::house::query(world, &link.house_panel().fields[1], None)?;
                        assert!(matches!(
                            commands.try_recv()?,
                            crate::combat_input::PlayCommand::Feature(command) if command == expected_query
                        ));
                    }
                    let labels = link.test_proficiency_open_text()?;
                    let visible = labels.iter().flat_map(|label| label.lines()).any(|line| line == expected);
                    outcomes.push((reset, kind, visible));
                    assert!(matches!(
                        commands.try_recv()?,
                        crate::combat_input::PlayCommand::Feature(command) if command.kind == 660
                    ));
                    assert!(commands.try_recv().is_err());
                    assert_eq!(queries.lock().map_err(|_| "receipt queries lock")?.len(), 1);
                    assert_eq!(peer.receipt.ok_or("receipt peer")?.next_command_id, 34);
                }
            }
            assert!(
                outcomes.iter().all(|(_, _, visible)| *visible),
                "{outcomes:?}"
            );
            Ok(())
        })
    })
}
