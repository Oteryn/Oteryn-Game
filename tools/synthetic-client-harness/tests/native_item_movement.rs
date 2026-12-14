//! C10: the production command loop connects drag/count state, sequenced inventory, and refusal text.
use oteryn_client::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, play_channel, run_session},
};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
use oteryn_session::{
    AppliedDelta, CharacterInventory, ExchangeProgress, ItemEntry, ItemMoveDestination,
    ItemMoveOutcome, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
    item_movement::{MoveRequest, MoveResponse, RefusalDetail},
};
use std::time::{Duration, Instant};
struct Items {
    inventory: CharacterInventory,
    events: Vec<SessionEvent>,
    moves: u64,
}
impl Stepper for Items {
    fn inventory(&self) -> Option<CharacterInventory> {
        Some(self.inventory.clone())
    }
    fn item_count_selected(&self) -> bool {
        true
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(Some(LogoutResult::Accepted))
    }
    async fn move_item_exchange(
        &mut self,
        request: MoveRequest,
        progress: &ExchangeProgress,
    ) -> Result<(u64, MoveResponse), SessionError> {
        let command_id = self.moves + 1;
        if !progress.fixture_first_write(COMMAND_TYPE_ITEM_MOVE_INTENT, command_id) {
            return Err(SessionError::LogoutInterrupted { sent: false });
        }
        self.moves = command_id;
        assert_eq!(request.source, self.inventory.entries[0].handle);
        if self.moves == 1 {
            assert_eq!(request.count, Some(7));
            assert!(matches!(
                request.destination,
                ItemMoveDestination::Container(..)
            ));
            self.inventory.entries[0].count =
                13.try_into().map_err(|_| SessionError::SessionUnusable)?;
            self.events.push(SessionEvent::Inventory(AppliedDelta {
                server_sequence: 1,
                base_revision: 1,
                new_revision: 2,
                value: self.inventory.clone(),
            }));
            Ok((
                command_id,
                MoveResponse {
                    outcome: ItemMoveOutcome::Moved,
                    detail: None,
                },
            ))
        } else {
            assert!(matches!(
                request.destination,
                ItemMoveDestination::Ground(_)
            ));
            Ok((
                command_id,
                MoveResponse {
                    outcome: ItemMoveOutcome::NoRoom,
                    detail: Some(RefusalDetail::NotEnoughCapacity),
                },
            ))
        }
    }
}
#[test]
fn drag_split_move_and_refusal_scenario() -> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(scenario)?
        .join()
        .map_err(|_| "scenario failed")??;
    Ok(())
}
fn wait_for(mut condition: impl FnMut() -> bool) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !condition() {
        if Instant::now() >= deadline {
            return Err("scenario deadline".into());
        }
        std::thread::yield_now();
    }
    Ok(())
}
fn scenario() -> Result<(), String> {
    let entry = ItemEntry {
        appearance_id: 0,
        handle: 2.try_into().map_err(|_| "handle")?,
        item_definition_ref: 3031.try_into().map_err(|_| "definition")?,
        count: 20.try_into().map_err(|_| "count")?,
        sub_type: 0,
    };
    let session = Items {
        inventory: CharacterInventory {
            entries: vec![entry],
            ..Default::default()
        },
        events: vec![],
        moves: 0,
    };
    let (link, commands, outbox) = play_channel();
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let task = runtime.spawn(run_session(session, commands, outbox));
    wait_for(|| link.inventory_panel().inventory.is_some())?;
    assert!(link.item_drag_begin(DragItem {
        equipped: false,
        handle: entry.handle,
        count: 20
    }));
    link.item_drag_drop(Some(ItemMoveDestination::Container(
        3.try_into().map_err(|_| "container")?,
        None,
    )));
    assert!(link.item_movement().prompt.is_some());
    link.item_move_confirm(Some(0));
    assert!(link.item_movement().prompt.is_some());
    link.item_move_confirm(Some(7));
    wait_for(|| {
        link.inventory_panel()
            .rows()
            .first()
            .is_some_and(|e| e.count.get() == 13)
    })?;
    // Since 0e5b912eb3 the loop publishes the inventory before it reduces the move reply.
    wait_for(|| link.item_movement().feedback == Some("Item moved"))?;
    assert_eq!(link.item_movement().feedback, Some("Item moved"));
    assert!(link.item_drag_begin(DragItem {
        equipped: false,
        handle: entry.handle,
        count: 13
    }));
    link.item_drag_drop(Some(ItemMoveDestination::Ground(
        oteryn_session::item_movement::WorldTilePosition {
            x: 1,
            y: 0,
            floor: 0,
        },
    )));
    link.item_move_confirm(Some(13));
    wait_for(|| !link.item_movement().pending)?;
    assert_eq!(
        link.item_movement().feedback,
        Some("This object is too heavy for you to carry.")
    );
    assert_eq!(link.inventory_panel().rows()[0].count.get(), 13);
    link.request_logout();
    runtime.block_on(task).map_err(|e| e.to_string())?;
    assert_eq!(link.item_movement(), Default::default());
    assert!(!link.item_drag_begin(DragItem {
        equipped: false,
        handle: entry.handle,
        count: 13
    }));
    Ok(())
}
