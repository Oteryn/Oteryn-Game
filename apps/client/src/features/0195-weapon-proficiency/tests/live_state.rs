use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
use oteryn_client_runtime::weapon_proficiency::{
    ModificationOperation, ModificationReply, ModificationRequest, ModificationResult,
    ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
};
use oteryn_client_runtime::weapon_proficiency_state::State;
use oteryn_client_ui::weapon_proficiency::Intent;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::{Reply, Request, Submission};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// A named catalogue wire fixture, delivered through the same Stepper boundary as the server.
fn catalogue() -> ProficiencyCataloguePage {
    ProficiencyCataloguePage {
        offset: 0,
        total: 1,
        entries: vec![ProficiencyCatalogueEntry {
            definition: 258,
            weapon: "oteryn:item.test_sword".into(),
            name: "Test sword".into(),
            experience: 90_000,
            thresholds: [1; 9],
            levels: vec![ProficiencyCatalogueLevel {
                selected: Some(0),
                perks: vec!["Attack +1".into(), "Defence +2".into()],
            }],
        }],
    }
}

struct Peer {
    paid: Arc<Mutex<Option<ModificationRequest>>>,
    receipt: Option<ReceiptPeer>,
}

struct ReceiptPeer {
    session: u8,
    next_command_id: u64,
    response: Option<Reply>,
    selected: bool,
    queries: Arc<Mutex<Vec<Request>>>,
}

fn receipt_session(id: u8) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[15] = id;
    bytes
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 195 | 448)
            || (capability == 736 && self.receipt.as_ref().is_some_and(|peer| peer.selected))
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        self.receipt
            .as_ref()
            .map(|peer| receipt_session(peer.session))
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let command_id = self
            .receipt
            .as_mut()
            .map_or(u64::from(command.kind), |peer| {
                let command_id = peer.next_command_id;
                peer.next_command_id += 1;
                command_id
            });
        let accepted = |payload| GatedCommandResult {
            command_id,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        };
        let payload = match (command.capability, command.kind) {
            (195, 660) => {
                assert_eq!(command.payload, 0u32.to_be_bytes());
                catalogue().encode().ok_or(SessionError::SessionUnusable)?
            }
            (448, 732) => {
                assert_eq!(command.payload, 258u32.to_be_bytes());
                let mut payload = State {
                    definition: 258,
                    revision: 123,
                    slots: [None, None],
                    modify_dust: [250, 1000],
                    rank_dust: [25; 10],
                    reshape_dust: 100,
                    clear_dust: 10,
                    orbs: 1,
                }
                .encode()
                .ok_or(SessionError::SessionUnusable)?;
                if self.feature_selected(736) {
                    payload.extend([42; 16]);
                }
                payload
            }
            (736, 6476) => {
                let peer = self.receipt.as_ref().ok_or(SessionError::SessionUnusable)?;
                assert!(peer.selected);
                let request =
                    Request::decode(&command.payload).ok_or(SessionError::SessionUnusable)?;
                peer.queries
                    .lock()
                    .map_err(|_| SessionError::SessionUnusable)?
                    .push(request);
                peer.response
                    .as_ref()
                    .and_then(Reply::encode)
                    .ok_or(SessionError::SessionUnusable)?
            }
            (195, 379) => {
                let paid = ModificationRequest::decode(command.kind, &command.payload)
                    .ok_or(SessionError::SessionUnusable)?;
                assert_eq!(paid.definition.get(), 258);
                assert_eq!(paid.slot, 1);
                assert_eq!(paid.operation, ModificationOperation::Modify { level: 0 });
                assert_eq!(paid.expected_revision, 123);
                *self
                    .paid
                    .lock()
                    .map_err(|_| SessionError::SessionUnusable)? = Some(paid);
                if self.receipt.is_some() {
                    return Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into());
                }
                ModificationReply {
                    result: ModificationResult::Accepted,
                    slot: None,
                }
                .encode()
            }
            _ => return Err(SessionError::SessionUnusable),
        };
        Ok(accepted(payload))
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn proficiency_session_routes_state_from_native_selection_into_exact_paid_revision()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let paid = Arc::new(Mutex::new(None));
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        paid: Arc::clone(&paid),
                        receipt: None,
                    },
                    commands,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(2), async {
                    while !link.weapon_proficiency_panel().state_selected {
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
                assert_eq!(link.weapon_proficiency_panel().catalogue, Some(catalogue()));
                // This production entry calls select_weapon, shared with native field-zero dropdown.
                link.weapon_proficiency_select_weapon(0);
                tokio::time::timeout(Duration::from_secs(2), async {
                    while link.weapon_proficiency_panel().shaping.is_none() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert_eq!(link.weapon_proficiency_panel().revision, 123);
                link.weapon_proficiency_request(Intent::Modify);
                tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        let panel = link.weapon_proficiency_panel();
                        if !panel.pending && panel.state_refresh_needed {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(paid.lock().map_err(|_| "paid command lock")?.is_some());
                let panel = link.weapon_proficiency_panel();
                assert_eq!(panel.revision, 0);
                assert!(panel.shaping.is_none());
                assert!(!panel.mutation_uncertain);
                drop(link);
                task.await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            })
        })?
        .join()
        .map_err(|_| "proficiency session thread panicked")?
}

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn proficiency_lost_reply_recovers_original_once() -> TestResult {
    proficiency_receipt_reconnect(
        "original-character",
        false,
        Some(Reply::Modified(ModificationReply {
            result: ModificationResult::Accepted,
            slot: None,
        })),
    )
}

#[test]
fn proficiency_lost_reply_not_found_clears_without_applying() -> TestResult {
    proficiency_receipt_reconnect("missing-character", false, Some(Reply::NotFound))
}

#[test]
fn proficiency_reconnect_without_receipt_capability_uses_legacy_path() -> TestResult {
    proficiency_receipt_reconnect("legacy-character", true, None)
}

#[test]
fn proficiency_stale_receipt_is_ignored_after_outstanding_clears() -> TestResult {
    proficiency_receipt_reconnect("stale-character", true, Some(Reply::NotFound))
}

fn proficiency_receipt_reconnect(
    character: &'static str,
    readmit: bool,
    reply: Option<Reply>,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let paid = Arc::new(Mutex::new(None));
                    let queries = Arc::new(Mutex::new(Vec::new()));
                    let (link, commands, outbox) = play_channel();
                    link.world_channels(character, "", &[]);
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid: paid.clone(),
                            receipt: Some(ReceiptPeer {
                                session: 1,
                                next_command_id: 31,
                                response: None,
                                selected: true,
                                queries: queries.clone(),
                            }),
                        },
                        commands,
                        outbox,
                    ));
                    tokio::time::timeout(Duration::from_secs(2), async {
                        while !link.weapon_proficiency_panel().state_selected {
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
                    link.weapon_proficiency_request(Intent::Modify);
                    tokio::time::timeout(Duration::from_secs(2), task).await??;
                    assert!(paid.lock().map_err(|_| "paid command lock")?.is_some());
                    drop(link);

                    let (link, commands, outbox) = play_channel();
                    link.world_channels(character, "", &[]);
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid,
                            receipt: Some(ReceiptPeer {
                                session: 2,
                                next_command_id: 51,
                                response: reply.clone(),
                                selected: reply.is_some(),
                                queries: queries.clone(),
                            }),
                        },
                        commands,
                        outbox,
                    ));
                    tokio::time::timeout(Duration::from_secs(2), async {
                        loop {
                            let panel = link.weapon_proficiency_panel();
                            if panel.state_selected
                                && !panel.pending
                                && (reply.is_none()
                                    || panel.result.is_some()
                                    || panel.feedback.is_some())
                            {
                                break;
                            }
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;
                    let panel = link.weapon_proficiency_panel();
                    match &reply {
                        Some(Reply::Modified(_)) => {
                            assert!(
                                panel
                                    .result
                                    .as_deref()
                                    .is_some_and(|v| v.contains("Accepted"))
                            );
                            assert!(panel.state_refresh_needed);
                        }
                        Some(Reply::NotFound) => {
                            assert!(panel.result.is_none());
                            assert!(panel.shaping.is_none());
                            assert_eq!(panel.revision, 0);
                            assert_eq!(
                                panel.feedback,
                                Some("The server refused the proficiency action")
                            );
                        }
                        _ => {
                            assert!(panel.result.is_none());
                            assert!(panel.feedback.is_none());
                        }
                    }
                    let expected = Request {
                        actor_placement: [42; 16],
                        original_session: oteryn_protocol_oteryn::GameSessionId::decode(
                            &receipt_session(1),
                        )?,
                        original_command_id: std::num::NonZeroU64::new(34).ok_or("mutation id")?,
                        submission: Submission::Modify,
                    };
                    assert_eq!(
                        queries
                            .lock()
                            .map_err(|_| "receipt queries lock")?
                            .as_slice(),
                        if reply.is_some() {
                            std::slice::from_ref(&expected)
                        } else {
                            &[]
                        },
                    );
                    drop(link);
                    task.await?;

                    if readmit {
                        let (link, commands, outbox) = play_channel();
                        link.world_channels(character, "", &[]);
                        let task = tokio::spawn(run_session(
                            Peer {
                                paid: Arc::new(Mutex::new(None)),
                                receipt: Some(ReceiptPeer {
                                    session: 3,
                                    next_command_id: 71,
                                    response: Some(Reply::Modified(ModificationReply {
                                        result: ModificationResult::Accepted,
                                        slot: None,
                                    })),
                                    selected: true,
                                    queries: queries.clone(),
                                }),
                            },
                            commands,
                            outbox,
                        ));
                        tokio::time::timeout(Duration::from_secs(2), async {
                            while !link.weapon_proficiency_panel().state_selected {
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
                        assert_eq!(
                            queries.lock().map_err(|_| "receipt queries lock")?.len(),
                            usize::from(reply.is_some()),
                        );
                        assert!(link.weapon_proficiency_panel().result.is_none());
                        drop(link);
                        task.await?;
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "proficiency receipt session thread panicked")?
}
