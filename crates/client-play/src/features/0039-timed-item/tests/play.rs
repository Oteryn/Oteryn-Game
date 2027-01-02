use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
type Error = Box<dyn std::error::Error + Send + Sync>;
type Exchange = (u32, Vec<u8>, CommandStatus, Vec<u8>);
struct Script {
    entries: Mutex<VecDeque<Exchange>>,
    release: tokio::sync::Semaphore,
}
struct Peer {
    exchanges: Arc<Script>,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 3 | 39)
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        // The test releases the transport result only after observing pending.
        self.exchanges
            .release
            .acquire()
            .await
            .map_err(|_| SessionError::SessionUnusable)?
            .forget();
        let (kind, payload, status, reply) = self
            .exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(command.capability, 39);
        assert_eq!(command.kind, kind);
        assert_eq!(command.payload, payload);
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: reply,
        })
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
async fn ready(link: &PlayLink) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !link.timed_item_panel().selected || link.timed_item_panel().pending {
            tokio::task::yield_now().await;
        }
    })
    .await
    .checked()?;
    Ok(())
}
async fn send(
    link: &PlayLink,
    exchanges: &Arc<Script>,
    intent: Intent,
    kind: u32,
    payload: Vec<u8>,
    status: CommandStatus,
    reply: Vec<u8>,
) -> Result<(), Error> {
    exchanges
        .entries
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back((kind, payload, status, reply));
    link.timed_item_request(intent);
    assert!(link.timed_item_panel().pending);
    let draft = link.timed_item_panel().fields;
    link.timed_item_edit(0, "changed".into());
    assert_eq!(link.timed_item_panel().fields, draft);
    // A second click before a response must not produce another command.
    link.timed_item_request(intent);
    exchanges.release.add_permits(1);
    ready(link).await.checked()?;
    assert!(
        exchanges
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}
use oteryn_client_runtime::timed_item as wire;
use oteryn_client_ui::timed_item::Intent;

#[test]
fn pc06_timed_item_scenario() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, mut incoming, outbox) = play_channel();
                    link.timed_item_request(Intent::Inspect);
                    assert!(!link.timed_item_panel().pending);
                    assert!(incoming.try_recv().is_err());
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox.clone(),
                    ));
                    ready(&link).await.checked()?;
                    let event = oteryn_input_actions::NormalizedInputEvent::Key {
                        code: oteryn_input_actions::KeyCode::new(28).checked()?,
                        state: oteryn_input_actions::ButtonState::Pressed,
                        modifiers: oteryn_input_actions::Modifiers::one(
                            oteryn_input_actions::Modifier::Control,
                        )
                        .with(oteryn_input_actions::Modifier::Alt),
                        repeat: false,
                    };
                    assert!(link.timed_item_input(&[event]));
                    assert!(link.timed_item_panel().open);
                    let fields = ["7", "0"];
                    for (i, value) in fields.iter().enumerate() {
                        link.timed_item_edit(i, (*value).into());
                    }
                    let intent = Intent::Inspect;
                    let payload = wire::encode_timed_item_intent(wire::TimedItemIntent {
                        action: wire::TimedAction::Inspect,
                        target: oteryn_session::ItemHandle::new(7).ok_or("handle")?,
                        expected_revision: 0,
                        npc: None,
                    })
                    .checked()?;
                    let reply = wire::encode_timed_item_result(wire::TimedItemResult {
                        disposition: wire::TimedDisposition::Ok,
                        revision: 2,
                        charges: Some(8),
                        remaining_ms: Some(1000),
                        retired: false,
                        fee_gold: 0,
                    })
                    .checked()?;
                    send(
                        &link,
                        &exchanges,
                        intent,
                        38,
                        payload.clone(),
                        CommandStatus::Accepted,
                        reply.clone(),
                    )
                    .await
                    .checked()?;
                    assert!(!link.timed_item_panel().summary.is_empty());

                    outbox.entities(vec![repair_wire::aldo()?]);
                    outbox.push(vec![SessionEvent::NpcConversation(
                        oteryn_session::AppliedDelta {
                            server_sequence: 1,
                            base_revision: 0,
                            new_revision: 1,
                            value: repair_wire::conversation(),
                        },
                    )]);
                    for action in [Intent::Use, Intent::Repair] {
                        let request = wire::TimedItemIntent {
                            action: if action == Intent::Use {
                                wire::TimedAction::Use
                            } else {
                                wire::TimedAction::Repair
                            },
                            target: oteryn_session::ItemHandle::new(7).ok_or("handle")?,
                            expected_revision: 2,
                            npc: (action == Intent::Repair).then_some(repair_wire::ALDO),
                        };
                        let bytes = wire::encode_timed_item_intent(request).checked()?;
                        send(
                            &link,
                            &exchanges,
                            action,
                            38,
                            bytes,
                            CommandStatus::Accepted,
                            reply.clone(),
                        )
                        .await
                        .checked()?;
                    }
                    let confirmed = link.timed_item_panel().summary;
                    let reconnect_payload = payload.clone();
                    let payload = wire::encode_timed_item_intent(wire::TimedItemIntent {
                        action: wire::TimedAction::Inspect,
                        target: oteryn_session::ItemHandle::new(7).ok_or("handle")?,
                        expected_revision: 2,
                        npc: None,
                    })
                    .checked()?;
                    for disposition in [
                        wire::TimedDisposition::Rejected,
                        wire::TimedDisposition::Stale,
                        wire::TimedDisposition::InsufficientFunds,
                    ] {
                        let refused = wire::encode_timed_item_result(
                            wire::TimedItemResult::refused(disposition),
                        )
                        .checked()?;
                        send(
                            &link,
                            &exchanges,
                            intent,
                            38,
                            payload.clone(),
                            CommandStatus::Rejected,
                            refused,
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.timed_item_panel().summary, confirmed);
                        assert!(!link.timed_item_panel().feedback.is_empty());
                    }
                    link.timed_item_edit(0, "0".into());
                    link.timed_item_request(intent);
                    assert!(!link.timed_item_panel().pending);
                    // The answer was about item 7, so it goes with the number.
                    assert!(link.timed_item_panel().summary.is_empty());
                    link.timed_item_edit(0, "7".into());
                    let reconnect_reply = reply.clone();
                    let summary = link.timed_item_panel().summary;
                    send(
                        &link,
                        &exchanges,
                        intent,
                        38,
                        payload.clone(),
                        CommandStatus::Rejected,
                        vec![],
                    )
                    .await
                    .checked()?;
                    assert!(link.timed_item_panel().feedback.contains("refused"));
                    assert_eq!(link.timed_item_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        38,
                        payload.clone(),
                        CommandStatus::Accepted,
                        vec![255],
                    )
                    .await
                    .checked()?;
                    assert!(link.timed_item_panel().feedback.contains("Invalid"));
                    assert_eq!(link.timed_item_panel().summary, summary);
                    send(
                        &link,
                        &exchanges,
                        intent,
                        38,
                        payload,
                        CommandStatus::DuplicateReplay,
                        reply,
                    )
                    .await
                    .checked()?;
                    assert_eq!(link.timed_item_panel().summary, confirmed);
                    // An unexpected transport end while a request is in flight resets every session field.
                    link.timed_item_request(intent);
                    assert!(link.timed_item_panel().pending);
                    exchanges.release.add_permits(1);
                    task.await.checked()?;
                    let ended = link.timed_item_panel();
                    assert!(!ended.pending && !ended.selected && !ended.open);
                    assert!(ended.summary.is_empty());
                    assert!(ended.fields.iter().all(String::is_empty));
                    assert!(ended.feedback.contains("ended"));
                    link.timed_item_request(intent);
                    assert!(!link.timed_item_panel().pending);
                    let (reconnected, receiver, outbox) = play_channel();
                    let reconnect = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        receiver,
                        outbox,
                    ));
                    ready(&reconnected).await.checked()?;
                    let fresh = reconnected.timed_item_panel();
                    assert!(!fresh.open && !fresh.pending);
                    assert!(fresh.summary.is_empty() && fresh.fields.iter().all(String::is_empty));
                    for (index, value) in fields.into_iter().enumerate() {
                        reconnected.timed_item_edit(index, value.into());
                    }
                    send(
                        &reconnected,
                        &exchanges,
                        intent,
                        38,
                        reconnect_payload,
                        CommandStatus::Accepted,
                        reconnect_reply,
                    )
                    .await
                    .checked()?;
                    assert!(!reconnected.timed_item_panel().summary.is_empty());
                    drop(reconnected);
                    reconnect.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
                .checked()?;
            Ok(())
        })
        .checked()?
        .join()
        .map_err(|_| "scenario thread failed")
        .checked()?
}
trait Checked<T> {
    fn checked(self) -> Result<T, Error>;
}
impl<T, E: std::fmt::Debug> Checked<T> for Result<T, E> {
    fn checked(self) -> Result<T, Error> {
        self.map_err(|error| format!("{error:?}").into())
    }
}

#[path = "repair_wire.rs"]
mod repair_wire;

/// Aldo takes worn soft boots only; the server refuses every other item of the backpack.
#[test]
fn only_worn_soft_boots_are_offered_for_repair() -> Result<(), Error> {
    use crate::play::{FeatureForm, PreferenceStore, mailbox::lock};
    let (link, mut commands, _outbox) = play_channel();
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Timed items")
        .ok_or("timed item form")?;
    let boots = repair_wire::boots()?;
    // The wire names an item by its place in the catalogue, not by its Tibia number.
    let worn = PreferenceStore::item_definition_ref(6530).ok_or("worn soft boots")?;
    let sword = PreferenceStore::item_definition_ref(3264).ok_or("sword")?;
    assert_ne!(worn, 6530);
    for (definition, sent) in [(sword, false), (6530, false), (worn, true)] {
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.properties.timed_item.selected = true;
            mailbox.properties.timed_item.open = true;
            mailbox.properties.timed_item.fields[0] = boots.to_string();
            mailbox.properties.timed_item.feedback.clear();
            mailbox.inventory.inventory = Some(oteryn_session::CharacterInventory {
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: boots,
                    item_definition_ref: u32::try_into(definition)?,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                }],
                ..Default::default()
            });
        }
        let fields = link.timed_item_panel().fields.to_vec();
        link.feature_form_submit(form, 2, fields);
        assert!(commands.try_recv().is_err());
        // Boots reach the next question, whether Aldo is there.
        let refused =
            "Choose Timed item from the worn soft boots' item menu in your main backpack.";
        assert_eq!(link.timed_item_panel().feedback != refused, sent);
    }
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn repair_from_aldo_conversation_uses_live_npc_identity() -> Result<(), Error> {
    repair_from_aldo(0, false)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn timed_item_menu_retries_expired_boots_once_with_the_server_revision() -> Result<(), Error> {
    repair_from_aldo(4, false)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn timed_item_menu_offers_the_newest_worn_pair_for_repair() -> Result<(), Error> {
    repair_from_aldo(0, true)
}

fn repair_from_aldo(expired_revision: u64, two_pairs: bool) -> Result<(), Error> {
    use crate::play::FeatureForm;
    use oteryn_session::{Admission, CharacterId, Session};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let (client, server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(repair_wire::peer(server, expired_revision, two_pairs));
                    let session = Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: CharacterId::decode(&repair_wire::id(5))?,
                            admission_material: b"aldo-repair",
                            client_build_id: "repair-play-test",
                            supported_capabilities: if expired_revision != 0 {
                                oteryn_session::CLIENT_SUPPORTED_CAPABILITIES
                            } else {
                                repair_wire::CAPS
                            },
                            deadline: Duration::from_secs(3),
                        },
                    )
                    .await?;
                    let view = crate::play::PlayView::from_join(session.join_snapshot())?
                        .with_join_scene(&session)?;
                    let aldo = repair_wire::aldo()?.position;
                    let target = view
                        .npc_at(oteryn_renderer::TileCoord::new(aldo.x, aldo.y))
                        .ok_or("Aldo missing from the joined scene")?;
                    let (link, receiver, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session, receiver, outbox));
                    ready(&link).await?;
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while !link.npc_dialogue_panel().selected {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .map_err(|_| "NPC service negotiation not projected")?;

                    assert!(link.npc_dialogue_submit(target, "hi"));
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while link.npc_dialogue_panel().lines.is_empty() {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .map_err(|_| format!("Aldo did not answer: {:?}", link.npc_dialogue_panel()))?;
                    assert!(link.inventory_select(repair_wire::boots()?));
                    let boots = link
                        .inventory_panel()
                        .selected_item()
                        .ok_or("selected worn boots")?;
                    let inspect_from_menu = |target| -> Result<(), Error> {
                        #[cfg(bevy_shell)]
                        PlayLink {
                            owns_session: false,
                            commands: link.commands.clone(),
                            mailbox: Arc::clone(&link.mailbox),
                        }
                        .click_bevy_timed_item(target)
                        .checked()?;
                        #[cfg(not(bevy_shell))]
                        link.timed_item_inspect(target);
                        Ok(())
                    };
                    inspect_from_menu(boots.handle)?;
                    ready(&link).await?;

                    let form = FeatureForm::all()
                        .iter()
                        .copied()
                        .find(|form| form.title(&link) == "Timed items")
                        .ok_or("timed item form")?;
                    let shown = link.feature_form_view(form);
                    assert!(shown.open);
                    assert_eq!(shown.fields[0], boots.handle.to_string());
                    assert_eq!(shown.fields[1], repair_wire::WORN_REVISION.to_string());
                    if two_pairs {
                        link.feature_form_submit(form, 2, shown.fields);
                        assert!(!link.timed_item_panel().pending);
                        assert!(!shown.buttons.contains(&"Repair"));
                        assert!(shown.text.contains("first matching pair"), "{}", shown.text);
                        inspect_from_menu(repair_wire::newest_boots()?)?;
                        ready(&link).await?;
                    }
                    #[cfg(bevy_shell)]
                    {
                        link.feature_form_close(form);
                        PlayLink {
                            owns_session: false,
                            commands: link.commands.clone(),
                            mailbox: Arc::clone(&link.mailbox),
                        }
                        .click_bevy_aldo_repair()
                        .checked()?;
                    }
                    #[cfg(not(bevy_shell))]
                    {
                        let shown = link.feature_form_view(form);
                        let button = shown
                            .buttons
                            .iter()
                            .position(|label| *label == "Repair")
                            .ok_or("native Repair button")?;
                        link.feature_form_submit(form, button, shown.fields);
                    }
                    ready(&link).await?;
                    let result = link.timed_item_panel();
                    assert_eq!(
                        result.fields[1],
                        (expired_revision + 1).to_string(),
                        "Repair must use the live Aldo conversation: {}",
                        result.feedback,
                    );
                    assert!(result.summary.contains("10000 gold"));
                    drop(link);
                    task.await?;
                    peer.await??;
                    Ok::<(), Error>(())
                })
                .checked()?
        })?
        .join()
        .map_err(|_| "repair scenario thread failed")?
}
