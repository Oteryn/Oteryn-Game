use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::imbue::{ImbueResponse, imbuement};
use oteryn_client_ui::imbue::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Peer {
    requests: Arc<Mutex<Vec<imbuement::ImbuementRequest>>>,
    details: bool,
    catalogue: bool,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        self.details && matches!(capability, 37 | 447)
    }
    fn depot_items(&self) -> oteryn_client_runtime::depot::Items {
        let mut items = oteryn_client_runtime::depot::Items::default();
        {
            items
                .inventory
                .entries
                .push(oteryn_client_runtime::depot::ItemEntry {
                    appearance_id: 0,
                    handle: NonZeroU64::MIN.saturating_add(41),
                    item_definition_ref: std::num::NonZeroU32::MIN,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                });
        }
        items
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        use oteryn_client_runtime::imbuement_details as wire;
        if !self.details
            || command.capability != wire::CAPABILITY_IMBUEMENT_DETAILS_V1
            || command.kind != wire::COMMAND_TYPE_IMBUEMENT_DETAILS
        {
            return Err(SessionError::SessionUnusable);
        }
        let item =
            wire::decode_query(&command.payload).map_err(|_| SessionError::SessionUnusable)?;
        let reply = wire::Reply {
            item,
            quotes: vec![wire::Quote {
                family: 3,
                tier: 2,
                gold: 400,
                requires_premium: true,
                recipe_available: true,
                success_percent: 100,
                materials: vec![wire::Material {
                    definition_key: "oteryn:item.tibia.i11466".into(),
                    quantity: 25,
                }],
            }],
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 9,
            server_sequence: 9,
            status: CommandStatus::Accepted,
            payload: wire::encode_reply(&reply).map_err(|_| SessionError::SessionUnusable)?,
        })
    }

    fn imbue_selected(&self) -> bool {
        true
    }
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        let request = imbuement::decode_imbuement_request(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
        let reply = imbuement::ImbuementReply {
            result: if matches!(request.action, imbuement::ImbuementAction::Apply { .. }) {
                imbuement::ImbuementResult::MaterialsMissing
            } else {
                imbuement::ImbuementResult::Ok
            },
            window: matches!(request.action, imbuement::ImbuementAction::Query).then(|| {
                imbuement::ImbuementWindow {
                    slot_count: 2,
                    applied: vec![imbuement::AppliedImbuement {
                        slot: 0,
                        // The catalogue test applies the expanded elemental offers.
                        family: if self.catalogue { 1 } else { 2 },
                        tier: 1,
                        remaining_ms: 5000,
                    }],
                    offers: if self.catalogue {
                        (1..=26)
                            .filter(|f| !matches!(f, 2 | 13))
                            .flat_map(|family| {
                                [2, 3].map(move |tier| imbuement::ImbuementOffer {
                                    family,
                                    tier,
                                    gold: if tier == 3 { 250_000 } else { 60_000 },
                                    requires_premium: true,
                                })
                            })
                            .collect()
                    } else {
                        vec![imbuement::ImbuementOffer {
                            family: 3,
                            tier: 2,
                            gold: 400,
                            requires_premium: true,
                        }]
                    },
                    clear_gold: 75,
                }
            }),
        };
        let encoded =
            imbuement::encode_imbuement_reply(&reply).map_err(|_| SessionError::SessionUnusable)?;
        crate::play::tests::tests_audit::fixture_feature_exchange(
            command, progress, oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encoded,
            },
        )
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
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

async fn ready(
    link: &PlayLink,
    requests: &Arc<Mutex<Vec<imbuement::ImbuementRequest>>>,
    count: usize,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let ready = {
                let mailbox = crate::play::mailbox::lock(&link.mailbox);
                mailbox.imbue.selected && !mailbox.imbue.pending && !mailbox.scope_initialize
            };
            if ready
                && requests
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .len()
                    == count
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn imbuement_panel_queries_and_sends_every_wire_action() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let requests = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    requests: Arc::clone(&requests),
                    details: false,
                    catalogue: false,
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, &requests, 0).await?;
                link.imbue_item(NonZeroU64::new(42).ok_or("item")?);
                link.open_imbue();
                ready(&link, &requests, 1).await?;
                assert!(panel_text(&link.imbue_panel()).contains("400 gold (premium)"));
                assert!(link.imbue_slot(1));
                link.imbue_request(Intent::Apply);
                ready(&link, &requests, 2).await?;
                assert!(panel_text(&link.imbue_panel()).contains("materials are missing"));
                assert!(link.imbue_slot(0));
                link.imbue_request(Intent::Clear);
                ready(&link, &requests, 3).await?;
                let actions = requests
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .map(|request| request.action)
                    .collect::<Vec<_>>();
                assert_eq!(
                    actions,
                    vec![
                        imbuement::ImbuementAction::Query,
                        imbuement::ImbuementAction::Apply {
                            slot: 1,
                            imbuement: 0
                        },
                        imbuement::ImbuementAction::Clear { slot: 0 }
                    ]
                );
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Imbuement UI test thread panicked")?
}

include!(
    "play_imbuement_selected_slot_drives_live_command_and_item_change_discards_old_quote_1.rs"
);

#[path = "scope_materials.rs"]
mod scope_materials;

#[path = "equipment_tracker.rs"]
mod equipment_tracker;

#[test]
fn t174_all_scroll_families_reach_the_client_imbue_play_queue() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let requests = Arc::new(Mutex::new(Vec::new()));
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        requests: requests.clone(),
                        details: false,
                        catalogue: true,
                    },
                    incoming,
                    outbox,
                ));
                ready(&link, &requests, 0).await?;
                link.imbue_item(NonZeroU64::new(42).ok_or("item")?);
                link.open_imbue();
                ready(&link, &requests, 1).await?;
                let offers = link.imbue_panel().window.ok_or("window")?.offers;
                assert_eq!(offers.len(), 48);
                assert!(link.imbue_slot(1));
                for (n, (family, name)) in [
                    (21, "Scorch"),
                    (22, "Venom"),
                    (23, "Frost"),
                    (24, "Electrify"),
                    (25, "Reap"),
                    (26, "Vibrancy"),
                ]
                .into_iter()
                .enumerate()
                {
                    let index = offers
                        .iter()
                        .position(|o| o.family == family && o.tier == 3)
                        .ok_or("powerful offer")?;
                    assert!(link.imbue_offer(index));
                    assert!(panel_text(&link.imbue_panel()).contains(name));
                    link.imbue_request(Intent::Apply);
                    ready(&link, &requests, n + 2).await?;
                    assert_eq!(
                        requests.lock().unwrap_or_else(PoisonError::into_inner)[n + 1].action,
                        imbuement::ImbuementAction::Apply {
                            slot: 1,
                            imbuement: u8::try_from(index)?
                        }
                    );
                }
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "scroll play queue panic")?
}

#[test]
fn paid_imbuement_requires_confirmation_of_the_exact_snapshot() -> Result<(), Error> {
    for intent in [Intent::Apply, Intent::Clear] {
        let (link, mut receiver, outbox) = play_channel();
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        m.imbue.selected = true;
        m.imbue.open = true;
        m.imbue.select_item(NonZeroU64::MIN);
        m.imbue.window = Some(imbuement::ImbuementWindow {
            slot_count: 1,
            applied: vec![imbuement::AppliedImbuement {
                slot: 0,
                family: 2,
                tier: 1,
                remaining_ms: 5000,
            }],
            offers: vec![imbuement::ImbuementOffer {
                family: 3,
                tier: 1,
                gold: 100,
                requires_premium: false,
            }],
            clear_gold: 50,
        });
        if intent == Intent::Apply {
            m.imbue.window.as_mut().ok_or("window")?.applied.clear();
        }
        let expected = m.imbue.clone();
        assert!(!crate::play::feature_0068_imbue::input::enqueue_confirmed(
            &mut m,
            &link.commands,
            &expected,
            intent,
            false
        ));
        assert!(receiver.try_recv().is_err());
        for changed in 0..5 {
            m.imbue = expected.clone();
            match changed {
                0 => m.imbue.item = Some(NonZeroU64::MIN.saturating_add(1)),
                1 => m.imbue.slot = 1,
                2 => m.imbue.offer = 1,
                3 => m.imbue.window.as_mut().ok_or("window")?.offers[0].gold += 1,
                _ => m.imbue.window.as_mut().ok_or("window")?.clear_gold += 1,
            }
            assert!(!crate::play::feature_0068_imbue::input::enqueue_confirmed(
                &mut m,
                &link.commands,
                &expected,
                intent,
                true
            ));
            assert!(receiver.try_recv().is_err());
        }
        m.imbue = expected.clone();
        assert!(crate::play::feature_0068_imbue::input::enqueue_confirmed(
            &mut m,
            &link.commands,
            &expected,
            intent,
            true
        ));
        drop(m);
        assert!(outbox.fixture_imbue_request(receiver.try_recv()?).is_some());
    }
    Ok(())
}
