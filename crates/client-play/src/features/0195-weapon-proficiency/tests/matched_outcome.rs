use super::*;

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_matched_outcome_survives_resets_until_panel_opens() -> TestResult {
    check_matched_outcome_after_reset(&["disconnect", "logout", "scope"], false, false)
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_matched_outcome_survives_houses_query_with_trailing_space() -> TestResult {
    check_matched_outcome_after_reset(&["scope"], true, false)
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_projected_matched_outcomes_survive_resets() -> TestResult {
    check_matched_outcome_after_reset(&["disconnect", "logout", "scope"], false, true)
}

#[cfg(bevy_shell)]
fn check_matched_outcome_after_reset(
    resets: &'static [&'static str],
    query_house: bool,
    project_first: bool,
) -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    use oteryn_platform_client::native_login::PublicClass;

    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(async {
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
                                definition: std::num::NonZeroU32::new(258)
                                    .ok_or("weapon definition")?,
                                slot: 1,
                                operation: ModificationOperation::Modify { level: 0 },
                                expected_revision: 123,
                            }
                            .encode(),
                            Reply::Modified(ModificationReply {
                                result: ModificationResult::Accepted,
                                slot: None,
                            }),
                            "Modification: Accepted; slot: None",
                        ),
                    ] {
                        let character =
                            format!("matched-{reset}-{kind}-{query_house}-{project_first}");
                        let queries = Arc::new(Mutex::new(Vec::new()));
                        let mut peer = Peer {
                            paid: Arc::default(),
                            receipt: Some(ReceiptPeer {
                                probes: None,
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
                                &FeatureCommand {
                                    capability: 195,
                                    kind,
                                    payload
                                },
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
                        assert_eq!(
                            link.weapon_proficiency_recovery_text().as_deref(),
                            Some(expected)
                        );
                        assert!(link.weapon_proficiency_panel().result.is_none());
                        if project_first {
                            let labels =
                                link.bevy_item_details_link().test_proficiency_open_text()?;
                            assert!(
                                labels
                                    .iter()
                                    .flat_map(|label| label.lines())
                                    .any(|line| line == expected)
                            );
                            assert!(matches!(
                                outbox.fixture_feature_command(commands.try_recv()?),
                                Some(command) if command.kind == 660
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
                            let world =
                                oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                                    .ok_or("receipt fixture WorldId")?;
                            let expected_query = oteryn_client_runtime::house::query(
                                world,
                                &link.house_panel().fields[1],
                                None,
                            )?;
                            // The tab opens with the player's own houses.
                            assert!(matches!(
                                outbox.fixture_feature_command(commands.try_recv()?),
                                Some(command)
                                    if command.kind
                                        == oteryn_client_runtime::house::house_sale::COMMAND
                            ));
                            assert!(matches!(
                                outbox.fixture_feature_command(commands.try_recv()?),
                                Some(command) if command == expected_query
                            ));
                        }
                        let labels = link.bevy_item_details_link().test_proficiency_open_text()?;
                        let visible = labels
                            .iter()
                            .flat_map(|label| label.lines())
                            .any(|line| line == expected);
                        outcomes.push((reset, kind, visible));
                        assert!(matches!(
                            outbox.fixture_feature_command(commands.try_recv()?),
                                Some(command) if command.kind == 660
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

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_dismiss_advances_each_ordered_pair_of_recovered_outcomes() -> TestResult {
    check_recovered_outcome_pair(false, None)
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_close_keeps_the_next_recovered_outcome() -> TestResult {
    check_recovered_outcome_pair(true, None)
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn test_proficiency_publish_paced_actor(&self) {
        use oteryn_session::{
            ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity,
        };
        let identity = [42; 16];
        self.own_identity(Some(identity));
        self.appearances(vec![oteryn_session::VisibleAppearance {
            entity: WorldSpatialEntity {
                motion: Some(Default::default()),
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity,
                    generation: 1,
                },
                position: ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                detail: EntityDetail::Actor {
                    direction: StepDirection::North,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            },
            look: None,
            light: None,
            forge_stacks: None,
        }]);
    }

    pub fn test_proficiency_logout_refused(&self) {
        self.logout_refused(Some(LogoutResult::InFight {
            retry_after_ms: 2_001,
        }));
    }

    pub fn test_proficiency_set_recovery_guidance(&self, character: &str) -> TestResult {
        use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(2), async {
                    while self.scope_waiting() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                retain_paid_submission(character, WORLD_A).await?;
                // Drive the synthetic receipt outside any live worker's dispatch queue.
                let (_link, _commands, recovery) =
                    crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                let mut peer = Peer {
                    paid: Arc::default(),
                    receipt: Some(ReceiptPeer {
                        probes: None,
                        session: 2,
                        next_command_id: 60,
                        response: Some(LookupReply::Rejected),
                        selected: true,
                        queries: Arc::default(),
                        ready: None,
                    }),
                };
                let mut recovery_admission = receipt::Admission::new(&recovery);
                assert!(receipt::recover(&mut peer, &recovery, &mut recovery_admission).await?);
                let admission = receipt::Admission::new(self);
                assert!(receipt::block_unresolved_mutation(
                    self,
                    &admission,
                    &FeatureCommand {
                        capability: 195,
                        kind: 379,
                        payload: Vec::new()
                    },
                    receipt::submission_stamp(),
                ));
                Ok(())
            })
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub fn test_proficiency_apply_north_glide(
        &mut self,
    ) -> Result<(), oteryn_renderer::BatchError> {
        let mut step = crate::play::tests::moved_to(100, 99, 7);
        step.step_wait_ms = 60_000;
        self.apply(&step)?;
        assert!(self.walk_started().is_some());
        Ok(())
    }

    pub fn test_proficiency_finish_glide(&mut self) {
        if let Some((glide, start)) = &mut self.walk {
            *start -= glide.duration();
        }
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub fn test_proficiency_recovered_pair(control: &'static str) -> Result<(), String> {
        check_recovered_outcome_pair(true, Some(control)).map_err(|error| error.to_string())
    }
}

#[cfg(bevy_shell)]
fn check_recovered_outcome_pair(close: bool, deferred: Option<&'static str>) -> TestResult {
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};

    let outcome = |kind| match kind {
        0 => (
            LookupReply::Decoded(Reply::Selected(SelectPerkReply {
                result: SelectPerkResult::Accepted,
                selections: vec![Some(0)],
            })),
            "Selection: Accepted; levels: [Some(0)]",
        ),
        1 => (
            LookupReply::Decoded(Reply::Modified(ModificationReply {
                result: ModificationResult::Accepted,
                slot: None,
            })),
            "Modification: Accepted; slot: None",
        ),
        2 => (
            LookupReply::Decoded(Reply::NotFound),
            "The server refused the proficiency action",
        ),
        _ => (
            LookupReply::Rejected,
            "The server refused the proficiency action",
        ),
    };
    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(async {
                for first in 0..4 {
                    for second in 0..4 {
                        if close && (first, second) != (0, 1) {
                            continue;
                        }
                        let character =
                            format!("queued-receipts-{close}-{first}-{second}-{deferred:?}");
                        let admit =
                            || crate::play::PlayLink::admitted_play_channel(WORLD_A, &character);
                        let mut session = 1;
                        let mut expected = Vec::new();
                        // Equal outcomes on different weapons must still produce two notices.
                        let second_weapon = if outcome(first).1 == outcome(second).1 {
                            259
                        } else {
                            258
                        };
                        for (weapon, kind) in [(258u32, first), (second_weapon, second)] {
                            let (_link, _commands, outbox) = admit();
                            let queries = Arc::new(Mutex::new(Vec::new()));
                            let mut peer = Peer {
                                paid: Arc::default(),
                                receipt: Some(ReceiptPeer {
                                    probes: None,
                                    session,
                                    next_command_id: 31,
                                    response: Some(LookupReply::LoseMutationReply {
                                        weapon,
                                        previously_selected: 1,
                                    }),
                                    selected: true,
                                    queries: Arc::clone(&queries),
                                    ready: None,
                                }),
                            };
                            let (kind_id, payload) = if kind == 0 {
                                let mut payload = weapon.to_be_bytes().to_vec();
                                payload.extend([0, 0]);
                                (378, payload)
                            } else {
                                (
                                    379,
                                    ModificationRequest {
                                        definition: std::num::NonZeroU32::new(weapon)
                                            .ok_or("weapon definition")?,
                                        slot: 1,
                                        operation: ModificationOperation::Modify { level: 0 },
                                        expected_revision: 123,
                                    }
                                    .encode(),
                                )
                            };
                            let result = receipt::exchange(
                                &mut peer,
                                &receipt::Admission::new(&outbox),
                                &FeatureCommand {
                                    capability: 195,
                                    kind: kind_id,
                                    payload,
                                },
                                receipt::submission_stamp(),
                            )
                            .await;
                            assert!(matches!(result, Err(SessionError::Io(_))), "{result:?}");
                            for _ in 0..if kind == 3 { 3 } else { 1 } {
                                session += 1;
                                let (reply, _) = outcome(kind);
                                let transport = peer.receipt.as_mut().ok_or("receipt peer")?;
                                transport.session = session;
                                transport.response = Some(reply);
                                let (_link, _commands, outbox) = admit();
                                assert!(
                                    receipt::recover(
                                        &mut peer,
                                        &outbox,
                                        &mut receipt::Admission::new(&outbox)
                                    )
                                    .await?
                                );
                            }
                            let key =
                                queries.lock().map_err(|_| "receipt queries lock")?[0].encode();
                            expected.push((key, outcome(kind).1));
                            session += 1;
                        }
                        let (link, commands, outbox) = admit();
                        if let Some(control) = deferred {
                            link.test_proficiency_deferred_close(
                                commands,
                                &outbox,
                                control,
                                expected[0].1,
                                expected[1].1,
                            )?;
                            continue;
                        }
                        if close {
                            outbox.weapon_proficiency_initialize(true);
                            link.test_proficiency_close_recovery_head(
                                expected[0].1,
                                expected[1].1,
                            )?;
                            continue;
                        }
                        crate::play::mailbox::lock(&outbox.0)
                            .weapon_proficiency
                            .open = true;
                        for (key, text) in expected {
                            let (_, notice, _) =
                                link.weapon_proficiency_presentation().ok_or("open panel")?;
                            let notice = notice.ok_or("queued recovery outcome")?;
                            assert_eq!(notice.text.as_ref(), text, "{first} then {second}");
                            assert_eq!(notice.receipt_key(), key, "{first} then {second}");
                            link.acknowledge_weapon_proficiency_recovery(&notice);
                            link.acknowledge_weapon_proficiency_recovery(&notice);
                        }
                        assert!(!link.weapon_proficiency_recovery_notice_pending());
                    }
                }
                Ok(())
            })
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_recovery_instruction_r60_german() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};

    proficiency_recovery_thread(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        with_language(Language::De, || {
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    let character = "recovery-instruction-german";
                    retain_paid_submission(character, WORLD_A).await?;
                    let (link, commands, outbox) =
                        crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                    let (ready, settled) = tokio::sync::oneshot::channel();
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid: Arc::default(),
                            receipt: Some(ReceiptPeer {
                                probes: None,
                                session: 2,
                                next_command_id: 31,
                                response: Some(LookupReply::Rejected),
                                selected: true,
                                queries: Arc::default(),
                                ready: Some(ready),
                            }),
                        },
                        commands,
                        outbox,
                    ));
                    settled.await?;
                    while !link.weapon_proficiency_panel().state_selected {
                        tokio::task::yield_now().await;
                    }
                    link.test_proficiency_render_reconnect_instruction().await?;
                    task.await?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                })
                .await?
            })
        })
    })
}

#[test]
fn proficiency_rejected_recovery_guides_reconnect_without_probing() -> TestResult {
    check_unresolved_recovery(
        "mutation-after-rejected-lookup",
        LookupReply::Rejected,
        false,
    )
}

#[test]
fn proficiency_interrupted_recovery_guides_reconnect_without_probing() -> TestResult {
    check_unresolved_recovery(
        "mutation-after-interrupted-lookup",
        LookupReply::Handoff,
        true,
    )
}

fn check_unresolved_recovery(
    character: &'static str,
    unresolved: LookupReply,
    handoff: bool,
) -> TestResult {
    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                retain_paid_submission(character, WORLD_A).await?;
                let mut original = None;
                for (session, response, blocked) in [
                    (2, unresolved, true),
                    (3, LookupReply::Decoded(Reply::NotFound), false),
                ] {
                    let probes = Arc::new(AtomicUsize::new(0));
                    let queries = Arc::new(Mutex::new(Vec::new()));
                    let paid = Arc::new(Mutex::new(None));
                    let (link, commands, outbox) =
                        crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                    let (ready, settled) = tokio::sync::oneshot::channel();
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid: Arc::clone(&paid),
                            receipt: Some(ReceiptPeer {
                                probes: Some(Arc::clone(&probes)),
                                session,
                                next_command_id: 60,
                                response: Some(response),
                                selected: true,
                                queries: Arc::clone(&queries),
                                ready: Some(ready),
                            }),
                        },
                        commands,
                        outbox.clone(),
                    ));
                    tokio::time::timeout(Duration::from_secs(2), settled).await??;
                    if blocked && handoff {
                        assert!(outbox.scope_waiting());
                        link.scope_presented(receipt_session(9));
                    }
                    tokio::time::timeout(Duration::from_secs(2), async {
                        while outbox.scope_waiting()
                            || !link.weapon_proficiency_panel().state_selected
                        {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    link.weapon_proficiency_request(Intent::Catalogue);
                    tokio::time::timeout(Duration::from_secs(2), async {
                        while link.weapon_proficiency_panel().catalogue.is_none() {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    link.weapon_proficiency_select_weapon(0);
                    tokio::time::timeout(Duration::from_secs(2), async {
                        while link.weapon_proficiency_panel().shaping.is_none() {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    let before = probes.load(Ordering::Relaxed);
                    link.weapon_proficiency_request(Intent::Modify);
                    tokio::time::timeout(Duration::from_secs(2), async {
                        while link.weapon_proficiency_panel().pending {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    let panel = link.weapon_proficiency_panel();
                    let extra_probes = probes.load(Ordering::Relaxed) - before;
                    let mutation_sent = paid.lock().map_err(|_| "paid command lock")?.is_some();
                    if blocked {
                        let text = oteryn_client_ui::weapon_proficiency::panel_text(&panel);
                        let guidance = concat!(
                            "A previous proficiency action is still unresolved. ",
                            "Log out and reconnect to check its outcome."
                        );
                        assert_eq!(
                            (
                                text.contains(guidance),
                                panel.feedback,
                                extra_probes,
                                mutation_sent
                            ),
                            (true, None, 0, false),
                            "{text}",
                        );
                    } else {
                        assert!(mutation_sent);
                        assert_eq!(extra_probes, 1);
                        assert_eq!(
                            panel.result.as_deref(),
                            Some("Modification: Accepted; slot: None")
                        );
                    }
                    let sent = queries.lock().map_err(|_| "receipt queries lock")?.clone();
                    assert_eq!(sent.len(), 1);
                    assert_eq!(&sent, std::slice::from_ref(original.get_or_insert(sent[0])));
                    drop(link);
                    tokio::time::timeout(Duration::from_secs(2), task).await??;
                }
                Ok(())
            })
    })
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_recovered_select_preserves_newer_catalogue() -> TestResult {
    use crate::combat_input::ProficiencySubmission;
    use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};

    struct Readmission {
        peer: Peer,
        initial: Option<tokio::sync::oneshot::Receiver<()>>,
    }

    impl Stepper for Readmission {
        async fn feature_exchange(
            &mut self,
            command: &FeatureCommand,
            _: Option<
                crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
            >,
            progress: &oteryn_session::ExchangeProgress,
        ) -> Result<GatedCommandResult, SessionError> {
            let reply = self.feature(command).await?;
            crate::play::tests::tests_audit::fixture_feature_exchange(command, progress, reply)
        }

        fn feature_selected(&self, capability: u32) -> bool {
            matches!(capability, 287 | 500) || self.peer.feature_selected(capability)
        }

        fn game_session_id(&self) -> Option<[u8; 16]> {
            self.peer.game_session_id()
        }

        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            if command.capability == 500 {
                if let Some(release) = self.initial.take() {
                    release.await.map_err(|_| SessionError::SessionUnusable)?;
                }
                return Ok(GatedCommandResult {
                    command_id: 1,
                    status: CommandStatus::Rejected,
                    server_sequence: 1,
                    payload: Vec::new(),
                });
            }
            let mut result = self.peer.feature(command).await?;
            if command.kind == 660 {
                let mut current = catalogue();
                current.entries[0].levels[0].selected = Some(1);
                result.payload = current.encode().ok_or(SessionError::SessionUnusable)?;
            }
            Ok(result)
        }

        fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
            use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
            if domain != 100 {
                return None;
            }
            encode_catalog(&[SpellCatalogEntry {
                cast_index: 1,
                name: "Light Healing".into(),
                words: "exura".into(),
                level: 8,
                mana: 20,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: true,
                cooldown_groups: vec![1],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            }])
            .ok()
        }

        async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, SessionError> {
            self.peer.step(direction).await
        }

        async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
            self.peer.serve(duration).await
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            self.peer.drain()
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            self.peer.logout().await
        }

        async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
            self.peer.combat(command).await
        }
    }

    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    let admit = || {
                        crate::play::PlayLink::admitted_play_channel(WORLD_A, "historical-select")
                    };
                    let peer = |session, response| Peer {
                        paid: Arc::default(),
                        receipt: Some(ReceiptPeer {
                            probes: None,
                            session,
                            next_command_id: 31,
                            response,
                            selected: true,
                            queries: Arc::default(),
                            ready: None,
                        }),
                    };
                    let (link, commands, outbox) = admit();
                    link.commands
                        .send(ProficiencySubmission::queued(
                            FeatureCommand {
                                capability: 195,
                                kind: 378,
                                payload: vec![0, 0, 1, 2, 0, 0],
                            },
                            Some(receipt::submission_stamp()),
                        ))
                        .map_err(|_| "queue original Select")?;
                    run_session(peer(1, None), commands, outbox).await;

                    let (link, commands, outbox) = admit();
                    let (release, initial) = tokio::sync::oneshot::channel();
                    let task = tokio::spawn(run_session(
                        Readmission {
                            peer: peer(
                                2,
                                Some(LookupReply::Decoded(Reply::Selected(SelectPerkReply {
                                    result: SelectPerkResult::Accepted,
                                    selections: vec![Some(0)],
                                }))),
                            ),
                            initial: Some(initial),
                        },
                        commands,
                        outbox,
                    ));
                    while !link.weapon_proficiency_panel().selected {
                        tokio::task::yield_now().await;
                    }
                    link.bevy_item_details_link().test_proficiency_open_text()?;
                    assert!(link.weapon_proficiency_panel().pending);
                    release
                        .send(())
                        .map_err(|_| "release initial server info")?;
                    let notice = loop {
                        if let Some(notice) = link.weapon_proficiency_recovery_text() {
                            break notice;
                        }
                        tokio::task::yield_now().await;
                    };
                    assert_eq!(notice.as_ref(), "Selection: Accepted; levels: [Some(0)]");
                    let panel = link.weapon_proficiency_panel();
                    assert_eq!(
                        panel.catalogue.ok_or("new catalogue")?.entries[0].levels[0].selected,
                        Some(1)
                    );
                    drop(link);
                    task.await?;
                    Ok(())
                })
                .await?
            })
    })
}
