use super::*;
use crate::play::{PlayLink, feature_0195_weapon_proficiency::view::ProficiencyAction};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{self as wire, DomainSnapshot, weapon_proficiency_state::Slot};
use oteryn_session::{Admission, Session, WorldSpatialEntity, read_frame, write_frame};
use std::future::Future;
use tokio::io::DuplexStream;

const CAPS: &[u32] = &[4, 6, 195, 287, 448, 500, 736];
const A: u32 = 258;
const B: u32 = 259;
const DEADLINE: Duration = Duration::from_secs(5);

mod receipt_lifecycle {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/receipt_lifecycle.rs"
    ));
}

// Activate the weapon control when the worker publishes the catalogue reply,
// before it reaches the next recovery check. All exchanges use the real Session.
struct SelectOnCatalogue {
    session: Session<DuplexStream>,
    link: std::sync::Weak<PlayLink>,
    row: Option<usize>,
}

impl Stepper for SelectOnCatalogue {
    fn set_logout_gate(&mut self, gate: oteryn_session::LogoutGate) {
        Stepper::set_logout_gate(&mut self.session, gate);
    }

    async fn feature_exchange(
        &mut self,
        command: &FeatureCommand,
        stamp: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        self.session.feature_exchange(command, stamp, progress).await
    }

    fn entities_changed(&self, held: &[WorldSpatialEntity]) -> Option<Vec<WorldSpatialEntity>> {
        if let (Some(row), Some(link)) = (self.row, self.link.upgrade()) {
            let panel = link.weapon_proficiency_panel();
            if panel.weapon == 0 && panel.catalogue.is_some() && !panel.pending {
                assert!(
                    link.weapon_proficiency_action_bound(&panel, ProficiencyAction::Weapon(row))
                );
            }
        }
        self.session.entities_changed(held)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        self.session.feature_selected(capability)
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        self.session.game_session_id()
    }
    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        self.session.feature_snapshot(domain)
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        self.session.feature(command).await
    }
    async fn proficiency_mutation(
        &mut self,
        command: &FeatureCommand,
        stamp: crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
    ) -> Result<GatedCommandResult, SessionError> {
        self.session.proficiency_mutation(command, stamp).await
    }
    async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, SessionError> {
        self.session.step(direction).await
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.session.serve(duration).await
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        self.session.drain()
    }
    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        self.session.combat(command).await
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Stepper::logout(&mut self.session).await
    }
}

async fn admit_peer(peer: &mut DuplexStream, id: u8, capabilities: &[u32]) -> TestResult {
    assert_eq!(
        wire::decode_wire_envelope(&read_frame(peer).await?)?.message_type(),
        wire::MessageType::ClientBootstrap
    );
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&receipt_session(id))?,
            world_id: wire::WorldId::decode(&receipt_session(10))?,
            channel_id: wire::ChannelId::decode(&receipt_session(11))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })?,
    )
    .await?;
    use wire::world_spatial_entities as spatial;
    let position = oteryn_session::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let identity = receipt_session(12);
    let spatial =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: position,
            own_identity: identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: spatial::EntityRef {
                    identity,
                    generation: 1,
                },
                kind: spatial::EntityKind::Player,
                position,
                motion: None,
                display_name: None,
                detail: spatial::EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|e| format!("{e:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let open_container = wire::item_view::encode_open_container(&Default::default())
        .map_err(|e| format!("{e:?}"))?;
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let spells = encode_catalog(&[SpellCatalogEntry {
        cast_index: 1,
        name: "Heal".into(),
        words: "exura".into(),
        level: 1,
        mana: 2,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: Vec::new(),
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }])
    .map_err(|e| format!("{e:?}"))?;
    let domains = [
        (1, 2, &spatial),
        (2, 1, &overlay),
        (9, 1, &inventory),
        (11, 1, &open_container),
        (100, 1, &spells),
    ]
    .map(|(domain_id, snapshot_type, payload)| DomainSnapshot {
        domain_id,
        snapshot_type,
        revision: 1,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn read_command(peer: &mut DuplexStream, kind: u32) -> TestResult<(u64, Vec<u8>)> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    Ok((command.command_id, command.payload.to_vec()))
}

async fn reply(
    peer: &mut DuplexStream,
    id: u64,
    status: CommandStatus,
    payload: &[u8],
) -> TestResult {
    write_frame(
        peer,
        &wire::encode_command_result(1, id, id, status, payload)?,
    )
    .await?;
    Ok(())
}

type RunningPlay = (Arc<PlayLink>, DuplexStream, tokio::task::JoinHandle<()>);

async fn start_session(
    character: &str,
    id: u8,
    row: Option<usize>,
    capabilities: &[u32],
) -> TestResult<RunningPlay> {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let (session, admitted) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&receipt_session(12))?,
                admission_material: b"grant",
                client_build_id: "shaping-recovery-test",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        admit_peer(&mut peer, id, capabilities),
    );
    admitted?;
    let (link, commands, outbox) = PlayLink::admitted_play_channel(WORLD_A, character);
    let link = Arc::new(link);
    let task = tokio::spawn(run_session(
        SelectOnCatalogue {
            session: session?,
            link: Arc::downgrade(&link),
            row,
        },
        commands,
        outbox,
    ));
    Ok((link, peer, task))
}

async fn open_panel(character: &str, id: u8, row: Option<usize>) -> TestResult<RunningPlay> {
    let (link, mut peer, task) = start_session(character, id, row, CAPS).await?;
    let (info, _) = read_command(&mut peer, 6241).await?;
    assert!(
        link.weapon_proficiency_input(&[NormalizedInputEvent::Key {
            code: KeyCode::new(19)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE
                .with(Modifier::Control)
                .with(Modifier::Shift),
            repeat: false,
        }])
    );
    reply(&mut peer, info, CommandStatus::Rejected, &[]).await?;
    let (command, payload) = read_command(&mut peer, 660).await?;
    assert_eq!(payload, 0u32.to_be_bytes());
    let mut catalogue = catalogue();
    let mut axe = catalogue.entries[0].clone();
    axe.definition = B;
    axe.weapon = "oteryn:item.test_axe".into();
    axe.name = "Test axe".into();
    catalogue.entries.push(axe);
    catalogue.total = 2;
    reply(
        &mut peer,
        command,
        CommandStatus::Accepted,
        &catalogue.encode().ok_or("catalogue")?,
    )
    .await?;
    Ok((link, peer, task))
}

async fn state_reply(peer: &mut DuplexStream, weapon: u32) -> TestResult<State> {
    let (id, payload) = read_command(peer, 732).await?;
    assert_eq!(payload, weapon.to_be_bytes());
    let state = State {
        definition: weapon,
        revision: u64::from(weapon),
        slots: [
            Some(Slot {
                level: 0,
                rank: 1,
                current: "Attack +2".into(),
                next: "Attack +3".into(),
                maximum: "Attack +5".into(),
                offers: vec!["Defence +3".into(), "Attack +4".into(), "Speed +4".into()],
            }),
            None,
        ],
        modify_dust: [250, 1000],
        rank_dust: [25; 10],
        reshape_dust: 100,
        clear_dust: 10,
        orbs: 1,
    };
    let mut payload = state.encode().ok_or("shaping state")?;
    payload.extend([42; 16]);
    reply(peer, id, CommandStatus::Accepted, &payload).await?;
    Ok(state)
}

async fn submit_shaping(
    character: &str,
    session: u8,
    intent: Intent,
    operation: ModificationOperation,
) -> TestResult<(RunningPlay, Request)> {
    let (link, mut peer, task) = open_panel(character, session, Some(0)).await?;
    state_reply(&mut peer, A).await?;
    while link.weapon_proficiency_panel().pending {
        tokio::task::yield_now().await;
    }
    if intent == Intent::ConfirmClear {
        assert!(link.weapon_proficiency_action_bound(
            &link.weapon_proficiency_panel(),
            ProficiencyAction::Shape(Intent::Clear)
        ));
    }
    let action = if intent == Intent::Modify {
        ProficiencyAction::Modify(0)
    } else {
        ProficiencyAction::Shape(intent)
    };
    assert!(link.weapon_proficiency_action_bound(&link.weapon_proficiency_panel(), action));
    state_reply(&mut peer, A).await?;
    let (id, payload) = read_command(&mut peer, operation.command_type()).await?;
    let request = ModificationRequest::decode(operation.command_type(), &payload)
        .ok_or("mutation request")?;
    assert_eq!(request.definition.get(), A);
    assert_eq!(request.operation, operation);
    assert_eq!(request.expected_revision, u64::from(A));
    let receipt = Request {
        actor_placement: [42; 16],
        original_session: wire::GameSessionId::decode(&receipt_session(session))?,
        original_command_id: std::num::NonZeroU64::new(id).ok_or("mutation command id")?,
        submission: Submission::Modify,
    };
    Ok(((link, peer, task), receipt))
}

async fn lose_shaping_reply(
    character: &str,
    intent: Intent,
    operation: ModificationOperation,
) -> TestResult<Request> {
    let ((_link, peer, task), receipt) = submit_shaping(character, 1, intent, operation).await?;
    drop(peer);
    task.await?;
    Ok(receipt)
}

async fn check_recovery(
    character: &str,
    id: u8,
    request: Request,
    row: Option<usize>,
    recovered: Option<&Reply>,
) -> TestResult {
    let (link, mut peer, task) = open_panel(character, id, row).await?;
    let expected = if row.is_some() {
        Some(state_reply(&mut peer, B).await?)
    } else {
        None
    };
    let (lookup, payload) = read_command(&mut peer, 6476).await?;
    assert_eq!(Request::decode(&payload), Some(request));
    let during = link.weapon_proficiency_panel();
    assert!(during.pending);
    let (status, payload) = match recovered {
        Some(result) => (
            CommandStatus::Accepted,
            result.encode().ok_or("receipt reply")?,
        ),
        None => (CommandStatus::Rejected, Vec::new()),
    };
    reply(&mut peer, lookup, status, &payload).await?;
    while link.weapon_proficiency_panel().pending {
        tokio::task::yield_now().await;
    }
    let after = link.weapon_proficiency_panel();
    let weapon = expected.as_ref().map_or(0, |state| state.definition);
    assert_eq!(during.weapon, weapon, "selection during receipt lookup");
    assert_eq!(after.weapon, weapon, "selection after receipt reply");
    assert_eq!(after.shaping, expected);
    assert_eq!(
        after.revision,
        expected.as_ref().map_or(0, |state| state.revision)
    );
    assert_eq!(after.catalogue, during.catalogue);
    assert!(!after.state_refresh_needed);
    assert_eq!(
        link.weapon_proficiency_recovery_notice_pending(),
        recovered.is_some() || id == 4
    );
    link.weapon_proficiency_tick(std::time::Instant::now());
    assert!(!link.weapon_proficiency_panel().pending);
    drop(link);
    task.await?;
    Ok(())
}

fn run_case(case: impl Future<Output = TestResult> + Send + 'static) -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async { tokio::time::timeout(DEADLINE, case).await? })
    })
}

#[test]
fn proficiency_rejected_shaping_recovery_preserves_empty_selection() -> TestResult {
    run_case(async {
        let character = "shaping-recovery-empty";
        let key = lose_shaping_reply(
            character,
            Intent::Modify,
            ModificationOperation::Modify { level: 0 },
        )
        .await?;
        for id in [2, 3] {
            check_recovery(character, id, key, None, None).await?;
        }
        Ok(())
    })
}

const MATCHED: Reply = Reply::Modified(ModificationReply {
    result: ModificationResult::Accepted,
    slot: None,
});

macro_rules! newer_selection_case {
    ($name:ident, $intent:ident, $operation:expr, $reply:expr) => {
        #[test]
        fn $name() -> TestResult {
            run_case(async {
                let character = stringify!($name);
                let key = lose_shaping_reply(character, Intent::$intent, $operation).await?;
                let recovered = $reply;
                check_recovery(character, 2, key, Some(1), recovered).await?;
                if recovered.is_none() {
                    for id in [3, 4] {
                        check_recovery(character, id, key, Some(1), None).await?;
                    }
                }
                Ok(())
            })
        }
    };
}

newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_modify,
    Modify,
    ModificationOperation::Modify { level: 0 },
    None
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_rank,
    RankUp,
    ModificationOperation::RankUp,
    Some(&MATCHED)
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_orb,
    OrbRank,
    ModificationOperation::OrbRank,
    Some(&Reply::NotFound)
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_offer,
    ReshapeOffer,
    ModificationOperation::ReshapeOffer,
    Some(&MATCHED)
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_choose,
    ReshapeChoose,
    ModificationOperation::ReshapeChoose { choice: Some(0) },
    Some(&MATCHED)
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_decline,
    DeclineOffer,
    ModificationOperation::ReshapeChoose { choice: None },
    Some(&Reply::NotFound)
);
newer_selection_case!(
    proficiency_shaping_recovery_preserves_newer_selection_clear,
    ConfirmClear,
    ModificationOperation::Clear,
    Some(&MATCHED)
);
