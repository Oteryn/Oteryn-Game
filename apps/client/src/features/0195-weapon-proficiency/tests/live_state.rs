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
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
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
    // A counting peer also accepts the fresh modification after recovery.
    probes: Option<Arc<AtomicUsize>>,
    session: u8,
    next_command_id: u64,
    response: Option<LookupReply>,
    selected: bool,
    queries: Arc<Mutex<Vec<Request>>>,
    ready: Option<tokio::sync::oneshot::Sender<()>>,
}

enum LookupReply {
    Decoded(Reply),
    Rejected,
    Malformed,
    Handoff,
    #[cfg(bevy_shell)]
    LoseMutationReply { weapon: u32, previously_selected: u8 },
    #[cfg(bevy_shell)]
    AutomaticReturn(tokio::sync::oneshot::Receiver<()>),
    Timeout,
}

const WORLD_A: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
const WORLD_B: &str = "01890a5d-ac96-774b-bcce-b302099a8059";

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
        let (weapon, previously_selected) = self.lost_mutation_fixture();
        let payload = match (command.capability, command.kind) {
            (195, 660) => {
                assert_eq!(command.payload, 0u32.to_be_bytes());
                let mut page = catalogue();
                if let Some(previously_selected) = previously_selected {
                    page.entries[0].definition = weapon;
                    page.entries[0].levels[0].selected = Some(previously_selected);
                }
                page.encode().ok_or(SessionError::SessionUnusable)?
            }
            (448, 732) => {
                if let Some(probes) = self.receipt.as_ref().and_then(|peer| peer.probes.as_ref()) {
                    probes.fetch_add(1, Ordering::Relaxed);
                }
                assert_eq!(command.payload, weapon.to_be_bytes());
                let mut payload = State {
                    definition: weapon,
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
                let peer = self.receipt.as_mut().ok_or(SessionError::SessionUnusable)?;
                assert!(peer.selected);
                let request =
                    Request::decode(&command.payload).ok_or(SessionError::SessionUnusable)?;
                peer.queries
                    .lock()
                    .map_err(|_| SessionError::SessionUnusable)?
                    .push(request);
                match &peer.response {
                    Some(LookupReply::Decoded(reply)) => {
                        reply.encode().ok_or(SessionError::SessionUnusable)?
                    }
                    Some(LookupReply::Rejected) => {
                        return Ok(GatedCommandResult {
                            status: CommandStatus::Rejected,
                            ..accepted(Vec::new())
                        });
                    }
                    Some(LookupReply::Malformed) => vec![2],
                    Some(LookupReply::Timeout) => {
                        return Err(SessionError::Timeout("receipt lookup"));
                    }
                    Some(LookupReply::Handoff) => {
                        peer.session = 9;
                        peer.response = Some(LookupReply::Decoded(Reply::NotFound));
                        return Err(SessionError::ActivityScopeChanged);
                    }
                    #[cfg(bevy_shell)]
                    Some(LookupReply::AutomaticReturn(_)) => {
                        return Err(SessionError::SessionUnusable);
                    }
                    #[cfg(bevy_shell)]
                    Some(LookupReply::LoseMutationReply { .. }) => {
                        return Err(SessionError::SessionUnusable);
                    }
                    None => return Err(SessionError::SessionUnusable),
                }
            }
            #[cfg(bevy_shell)]
            (195, 378) if self.receipt.is_some() => {
                let perk = previously_selected.map_or(0, |previous| 1 - previous);
                assert_eq!(command.payload[..4], weapon.to_be_bytes());
                assert_eq!(command.payload[4..], [0, perk]);
                return Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into());
            }
            (195, 379) => {
                let paid = ModificationRequest::decode(command.kind, &command.payload)
                    .ok_or(SessionError::SessionUnusable)?;
                assert_eq!(paid.definition.get(), weapon);
                assert_eq!(paid.slot, 1);
                assert_eq!(paid.operation, ModificationOperation::Modify { level: 0 });
                assert_eq!(paid.expected_revision, 123);
                *self
                    .paid
                    .lock()
                    .map_err(|_| SessionError::SessionUnusable)? = Some(paid);
                if self
                    .receipt
                    .as_ref()
                    .is_some_and(|peer| peer.probes.is_none())
                {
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
        #[cfg(bevy_shell)]
        if let Some(peer) = &mut self.receipt
            && let Some(LookupReply::AutomaticReturn(signal)) = &mut peer.response
            && signal.try_recv().is_ok()
        {
            peer.session = 9;
            peer.response = None;
            return Err(SessionError::ActivityScopeChanged);
        }
        if let Some(ready) = self.receipt.as_mut().and_then(|peer| peer.ready.take()) {
            let _ = ready.send(());
        }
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

impl Peer {
    fn lost_mutation_fixture(&self) -> (u32, Option<u8>) {
        #[cfg(bevy_shell)]
        if let Some(LookupReply::LoseMutationReply { weapon, previously_selected }) =
            self.receipt.as_ref().and_then(|peer| peer.response.as_ref())
        {
            return (*weapon, Some(*previously_selected));
        }
        (258, None)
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

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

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
                    retain_paid_submission(character, WORLD_A).await?;
                    let paid = Arc::new(Mutex::new(None));
                    let queries = Arc::new(Mutex::new(Vec::new()));
                    let (link, commands, outbox) =
                        crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                    link.house_world(WORLD_A);
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid,
                            receipt: Some(ReceiptPeer {
                                probes: None,
                                session: 2,
                                next_command_id: 51,
                                response: reply.clone().map(LookupReply::Decoded),
                                selected: reply.is_some(),
                                queries: queries.clone(),
                                ready: None,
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
                                    || link.weapon_proficiency_recovery_notice_pending())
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
                                link.weapon_proficiency_recovery_text()
                                    .as_deref()
                                    .is_some_and(|v| v.contains("Accepted"))
                            );
                            assert_eq!(panel.weapon, 0);
                            assert!(!panel.state_refresh_needed);
                            assert!(panel.result.is_none());
                        }
                        Some(Reply::NotFound) => {
                            assert!(panel.result.is_none());
                            assert!(panel.shaping.is_none());
                            assert_eq!(panel.revision, 0);
                            assert!(link.weapon_proficiency_recovery_notice_pending());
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
                        let (link, commands, outbox) =
                            crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                        link.house_world(WORLD_A);
                        let task = tokio::spawn(run_session(
                            Peer {
                                paid: Arc::new(Mutex::new(None)),
                                receipt: Some(ReceiptPeer {
                                    probes: None,
                                    session: 3,
                                    next_command_id: 71,
                                    response: Some(LookupReply::Decoded(Reply::Modified(
                                        ModificationReply {
                                            result: ModificationResult::Accepted,
                                            slot: None,
                                        },
                                    ))),
                                    selected: true,
                                    queries: queries.clone(),
                                    ready: None,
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
                        assert_eq!(queries.lock().map_err(|_| "receipt queries lock")?.len(), 1,);
                        assert_eq!(
                            link.weapon_proficiency_recovery_text().as_deref(),
                            Some(if reply.is_none() {
                                "Modification: Accepted; slot: None"
                            } else {
                                "The server refused the proficiency action"
                            }),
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

async fn retain_paid_submission(character: &str, world: &str) -> TestResult {
    let paid = Arc::new(Mutex::new(None));
    let (link, commands, outbox) = crate::play::PlayLink::admitted_play_channel(world, character);
    link.house_world(world);
    let task = tokio::spawn(run_session(
        Peer {
            paid: paid.clone(),
            receipt: Some(ReceiptPeer {
                probes: None,
                session: 1,
                next_command_id: 31,
                response: None,
                selected: true,
                queries: Arc::default(),
                ready: None,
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
    Ok(())
}

fn proficiency_recovery_thread(test: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)?
        .join()
        .map_err(|_| "proficiency recovery test thread panicked")?
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub(crate) fn proficiency_notice_test_channel(
        character: &'static str,
        exhausted: bool,
    ) -> TestResult<(
        Self,
        tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
        crate::play::Outbox,
    )> {
        let (link, commands, outbox) = Self::admitted_play_channel(WORLD_A, character);
        proficiency_recovery_thread(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    retain_paid_submission(character, WORLD_A).await?;
                    if exhausted {
                        for session in 2..=4 {
                            proficiency_readmit(character, WORLD_A, session, LookupReply::Rejected)
                                .await?;
                        }
                    } else {
                        proficiency_readmit(
                            character,
                            WORLD_A,
                            2,
                            LookupReply::Decoded(Reply::NotFound),
                        )
                        .await?;
                    }
                    Ok(())
                })
        })?;
        assert!(link.weapon_proficiency_recovery_notice_pending());
        Ok((link, commands, outbox))
    }
}

async fn proficiency_readmit(
    character: &str,
    world: &str,
    session: u8,
    response: LookupReply,
) -> Result<
    (
        Vec<Request>,
        oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
    ),
    Box<dyn std::error::Error + Send + Sync>,
> {
    proficiency_readmit_with(character, world, session, response, false, |_| Ok(())).await
}

async fn proficiency_readmit_with(
    character: &str,
    world: &str,
    session: u8,
    response: LookupReply,
    poll: bool,
    inspect: impl FnOnce(&crate::play::PlayLink) -> TestResult,
) -> Result<
    (
        Vec<Request>,
        oteryn_client_ui::weapon_proficiency::WeaponProficiencyPanel,
    ),
    Box<dyn std::error::Error + Send + Sync>,
> {
    let handoff = matches!(response, LookupReply::Handoff);
    let ends_session = matches!(response, LookupReply::Timeout);
    let queries = Arc::new(Mutex::new(Vec::new()));
    let (link, commands, outbox) = crate::play::PlayLink::admitted_play_channel(world, character);
    link.house_world(world);
    let (ready, settled) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(run_session(
        Peer {
            paid: Arc::default(),
            receipt: Some(ReceiptPeer {
                probes: None,
                session,
                next_command_id: 60,
                response: Some(response),
                selected: true,
                queries: queries.clone(),
                ready: Some(ready),
            }),
        },
        commands,
        outbox.clone(),
    ));
    if !ends_session {
        tokio::time::timeout(Duration::from_secs(2), settled).await??;
    }
    if handoff {
        assert!(outbox.scope_waiting());
        link.scope_presented(receipt_session(9));
        tokio::time::timeout(Duration::from_secs(2), async {
            while outbox.scope_waiting() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        link.weapon_proficiency_request(Intent::Catalogue);
    }
    if handoff || poll {
        tokio::time::timeout(Duration::from_secs(2), async {
            while link.weapon_proficiency_panel().catalogue.is_none() {
                if poll {
                    link.weapon_proficiency_tick(std::time::Instant::now());
                }
                tokio::task::yield_now().await;
            }
        })
        .await?;
    }
    let panel = link.weapon_proficiency_panel();
    inspect(&link)?;
    if poll {
        outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
        assert_eq!(link.weapon_proficiency_panel(), Default::default());
    }
    if ends_session {
        tokio::time::timeout(Duration::from_secs(2), task).await??;
    } else {
        drop(link);
        tokio::time::timeout(Duration::from_secs(2), task).await??;
    }
    let queries = queries.lock().map_err(|_| "receipt queries lock")?.clone();
    Ok((queries, panel))
}

#[test]
fn proficiency_nondefinitive_receipts_retry_and_stop_after_three_admissions() -> TestResult {
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "bounded-receipt-recovery";
                retain_paid_submission(character, WORLD_A).await?;
                let wrong_tag = Reply::Selected(SelectPerkReply {
                    result: SelectPerkResult::Accepted,
                    selections: vec![Some(0)],
                });
                let mut original = None;
                for (session, reply) in [
                    (2, LookupReply::Rejected),
                    (3, LookupReply::Decoded(wrong_tag)),
                    (4, LookupReply::Malformed),
                ] {
                    let (sent, panel) = proficiency_readmit_with(
                        character,
                        WORLD_A,
                        session,
                        reply,
                        false,
                        |link| {
                            assert_eq!(
                                link.weapon_proficiency_recovery_notice_pending(),
                                session == 4
                            );
                            Ok(())
                        },
                    )
                    .await?;
                    assert_eq!(sent.len(), 1);
                    let key = original.get_or_insert(sent[0]);
                    assert_eq!(&sent, std::slice::from_ref(key));
                    assert!(panel.result.is_none());
                    assert!(panel.feedback.is_none());
                }
                let (sent, panel) = proficiency_readmit(
                    character,
                    WORLD_A,
                    5,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert!(sent.is_empty());
                assert!(panel.feedback.is_none());
                Ok(())
            })
    })
}

#[test]
fn proficiency_handoff_during_receipt_lookup_does_not_resend_until_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "handoff-receipt-recovery";
                retain_paid_submission(character, WORLD_A).await?;
                let (sent, panel) =
                    proficiency_readmit(character, WORLD_A, 2, LookupReply::Handoff).await?;
                assert_eq!(sent.len(), 1);
                assert!(panel.result.is_none());
                let (retry, _) = proficiency_readmit(
                    character,
                    WORLD_A,
                    3,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert_eq!(retry, sent);
                Ok(())
            })
    })
}

#[test]
fn proficiency_receipt_is_bound_to_the_world() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "world-bound-receipt";
                retain_paid_submission(character, WORLD_A).await?;
                let (different, _) = proficiency_readmit(
                    character,
                    WORLD_B,
                    2,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert!(different.is_empty());
                let (same, _) = proficiency_readmit(
                    character,
                    WORLD_A,
                    3,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert_eq!(same.len(), 1);
                Ok(())
            })
    })
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn test_proficiency_receipt_after_device_forget(
        character: &'static str,
        expect_lookup: bool,
        forget: impl Fn() -> TestResult + Send + 'static,
    ) -> TestResult {
        use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
        proficiency_recovery_thread(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(retain_paid_submission(character, WORLD_A))?;
            let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                .ok_or("receipt fixture WorldId")?;
            receipt::with_device_forget_fixture((world, character.into()), &forget)?;
            let (sent, _) = runtime.block_on(proficiency_readmit(
                character,
                WORLD_A,
                2,
                LookupReply::Decoded(Reply::NotFound),
            ))?;

            runtime.block_on(retain_paid_submission(character, WORLD_A))?;
            for session in 3..=5 {
                let (sent, _) = runtime.block_on(proficiency_readmit(
                    character,
                    WORLD_A,
                    session,
                    LookupReply::Rejected,
                ))?;
                assert_eq!(sent.len(), 1);
            }
            let identity = (world, character.into());
            assert!(receipt::recovery_presentation(&identity).is_some());
            receipt::with_device_forget_fixture(identity, &forget)?;
            let mut notice = None;
            let (notice_lookups, _) = runtime.block_on(proficiency_readmit_with(
                character,
                WORLD_A,
                6,
                LookupReply::Decoded(Reply::NotFound),
                false,
                |link| {
                    notice = link.weapon_proficiency_recovery_text();
                    Ok(())
                },
            ))?;
            assert!(notice_lookups.is_empty());
            assert_eq!(
                (sent.len(), notice.as_deref()),
                (
                    usize::from(expect_lookup),
                    expect_lookup.then_some("The server refused the proficiency action"),
                ),
                "receipt lookups and notice after same-character readmission",
            );
            Ok(())
        })
    }
}

#[cfg(bevy_shell)]
mod options_forget {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/options_forget.rs"
    ));
}

#[test]
fn proficiency_third_lookup_timeout_keeps_the_receipt_for_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "receipt-timeout-after-two-replies";
                retain_paid_submission(character, WORLD_A).await?;
                let (first, _) =
                    proficiency_readmit(character, WORLD_A, 2, LookupReply::Rejected).await?;
                assert_eq!(first.len(), 1);
                for (session, response) in [
                    (3, LookupReply::Rejected),
                    (4, LookupReply::Timeout),
                    (5, LookupReply::Decoded(Reply::NotFound)),
                ] {
                    let (sent, _) =
                        proficiency_readmit(character, WORLD_A, session, response).await?;
                    assert_eq!(sent, first);
                }
                Ok(())
            })
    })
}

#[test]
fn proficiency_exhausted_notice_survives_poll_and_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "receipt-notice-after-readmission";
                retain_paid_submission(character, WORLD_A).await?;
                for session in 2..=4 {
                    let (sent, _) = proficiency_readmit_with(
                        character,
                        WORLD_A,
                        session,
                        LookupReply::Rejected,
                        session == 4,
                        |link| {
                            assert_eq!(
                                link.weapon_proficiency_recovery_notice_pending(),
                                session == 4
                            );
                            Ok(())
                        },
                    )
                    .await?;
                    assert_eq!(sent.len(), 1);
                }
                let (sent, _) = proficiency_readmit_with(
                    character,
                    WORLD_A,
                    5,
                    LookupReply::Decoded(Reply::NotFound),
                    true,
                    |link| {
                        assert!(link.weapon_proficiency_recovery_notice_pending());
                        assert!(link.weapon_proficiency_panel().feedback.is_none());
                        for _ in 0..2 {
                            assert_eq!(
                                link.weapon_proficiency_recovery_text().as_deref(),
                                Some("The server refused the proficiency action"),
                            );
                        }
                        assert!(link.weapon_proficiency_recovery_notice_pending());
                        Ok(())
                    },
                )
                .await?;
                assert!(sent.is_empty());
                Ok(())
            })
    })
}

mod matched_outcome {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/matched_outcome.rs"
    ));
}

#[cfg(bevy_shell)]
mod houses_world {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/houses_world.rs"
    ));
}

#[cfg(bevy_shell)]
mod notice_handoff {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/notice_handoff.rs"
    ));
}

mod shaping_recovery {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/shaping_recovery.rs"
    ));
}
