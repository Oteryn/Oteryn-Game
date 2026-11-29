use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::server_mechanic::{ServerMechanicCommand, ServerMechanicResponse};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{browse_field, container_tree, item_view};
use oteryn_session::{
    CommandStatus, ItemMoveOutcome, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(serde::Deserialize)]
struct Receipt {
    definition: u32,
    session: String,
    tiered: bool,
    capabilities: Vec<u32>,
    inventory_payload: Vec<u8>,
    container_payload: Vec<u8>,
    request: Vec<u8>,
    command_id: u64,
    server_sequence: u64,
    status: u32,
    response: Vec<u8>,
    outcome: String,
}

struct ReplayPeer {
    inventory: item_view::CharacterInventory,
    views: container_tree::ContainerViews,
    tiered: bool,
    receipt: Option<Receipt>,
    dispatched: Arc<AtomicUsize>,
}

impl Stepper for ReplayPeer {
    fn inventory(&self) -> Option<item_view::CharacterInventory> {
        Some(self.inventory.clone())
    }

    fn container_views(&self) -> Option<container_tree::ContainerViews> {
        Some(self.views.clone())
    }

    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 179
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1
            && self.tiered
    }

    async fn server_mechanic(
        &mut self,
        command: &ServerMechanicCommand,
    ) -> Result<ServerMechanicResponse, SessionError> {
        let receipt = self.receipt.take().ok_or(SessionError::SessionUnusable)?;
        if (command.capability, command.command_type) != (179, 348)
            || command.payload != receipt.request
        {
            return Err(SessionError::SessionUnusable);
        }
        self.dispatched.fetch_add(1, Ordering::Release);
        Ok(ServerMechanicResponse {
            command_id: receipt.command_id,
            status: CommandStatus::Accepted,
            server_sequence: receipt.server_sequence,
            payload: receipt.response,
        })
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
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
        Err(SessionError::SessionUnusable)
    }
}

fn require_full_quiver(
    inventory: &item_view::CharacterInventory,
    views: &container_tree::ContainerViews,
) -> Result<(), &'static str> {
    let worn = inventory
        .equipment
        .iter()
        .find(|entry| entry.slot == item_view::EquipmentSlot::LeftHand)
        .ok_or("I17c full quiver replay lost the shield-hand item")?;
    let [view] = views.views.as_slice() else {
        return Err("I17c full quiver replay requires its one live view");
    };
    if view.container_handle != worn.item.handle
        || view.capacity != 6
        || view.entries.len() != 6
        || view.parent_handle.is_some()
        || view.browse.is_some()
    {
        return Err("I17c full quiver replay requires six occupied slots on the worn root quiver");
    }
    Ok(())
}

#[test]
#[ignore = "requires a fresh live I17c receipt capture"]
fn replays_i17c_native_hotkeys_from_live_capture() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("OTERYN_I17C_CAPTURE").ok_or("missing live I17c capture")?;
    let receipts: Vec<Receipt> = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(receipts.len(), 10);
    let tiered = receipts[0].tiered;
    let mut previous = (0, 0);
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let key = |code| -> Result<NormalizedInputEvent, Box<dyn std::error::Error>> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        })
    };
    let event = key(58)?;
    let wrong_key = key(59)?;
    let mut session = String::new();
    for (index, receipt) in receipts.into_iter().enumerate() {
        if index == 0 || index == 3 {
            assert!(!receipt.session.is_empty() && receipt.session != session);
            session.clone_from(&receipt.session);
            previous = (0, 0);
        }
        assert_eq!(receipt.session, session);
        assert!(receipt.command_id > previous.0 && receipt.server_sequence > previous.1);
        previous = (receipt.command_id, receipt.server_sequence);
        assert_eq!(receipt.status, CommandStatus::Accepted as u32);
        assert_eq!(receipt.tiered, tiered);
        let expected = match receipt.outcome.as_str() {
            "Moved" => ItemMoveOutcome::Moved,
            "SlotMismatch" => ItemMoveOutcome::SlotMismatch,
            "NoRoom" => ItemMoveOutcome::NoRoom,
            _ => return Err("unknown expected outcome".into()),
        };
        let definition = receipt.definition;
        let selected = |capability| receipt.capabilities.contains(&capability);
        assert!(selected(179));
        assert_eq!(
            tiered,
            selected(oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1)
        );
        let appearances = selected(item_view::CAPABILITY_ITEM_APPEARANCE_V1);
        let inventory = item_view::decode_character_inventory_with_appearances(
            &receipt.inventory_payload,
            selected(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1),
            appearances,
        )
        .map_err(|error| format!("invalid live inventory payload: {error:?}"))?;
        let views = container_tree::decode_container_views_with_appearances(
            &receipt.container_payload,
            selected(browse_field::CAPABILITY_BROWSE_FIELD_V1),
            selected(container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2),
            appearances,
        )
        .map_err(|error| format!("invalid live container view payload: {error:?}"))?;
        if index == 9 {
            require_full_quiver(&inventory, &views)?;
            assert!(
                require_full_quiver(&inventory, &container_tree::ContainerViews::default())
                    .is_err()
            );
            let mut stale = views.clone();
            stale.views[0].entries.pop();
            assert!(require_full_quiver(&inventory, &stale).is_err());
        }
        let dispatched = Arc::new(AtomicUsize::new(0));
        let peer = ReplayPeer {
            inventory,
            views,
            tiered,
            receipt: Some(receipt),
            dispatched: Arc::clone(&dispatched),
        };
        let (link, commands, outbox) = play_channel();
        runtime.spawn(run_session(peer, commands, outbox))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !link.hotkey_equip_panel().items.contains(&definition) {
            if std::time::Instant::now() >= deadline {
                return Err("native session did not publish bindable items".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(link.hotkey_equip_assign(0, definition));
        assert!(!link.hotkey_equip_input(std::slice::from_ref(&wrong_key)));
        assert!(!link.hotkey_equip_panel().pending);
        assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let panel = link.hotkey_equip_panel();
            if !panel.pending && dispatched.load(Ordering::Acquire) == 1 {
                assert_eq!(panel.outcome, Some(expected));
                assert!(panel.feedback.is_none());
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "native replay step {} definition {definition}: expected {expected:?}, dispatched={}, panel={panel:?}",
                    index + 1, dispatched.load(Ordering::Acquire),
                ).into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}
