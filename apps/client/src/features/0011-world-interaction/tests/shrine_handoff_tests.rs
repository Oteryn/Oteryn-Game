use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel};
use oteryn_client_runtime::{
    imbue::{ImbueResponse, imbuement},
    world_interaction::{Action, Command, Response, Target, world_object::WorldObjectTarget},
};
use oteryn_session::{
    CommandStatus, ItemHandle, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;

enum WorldUsePeer {
    Shrine(Option<imbuement::ImbuementWindow>),
    MultiTraining,
}

impl Stepper for WorldUsePeer {
    async fn world_context(&mut self, _: &Command, _: bool) -> Result<String, SessionError> {
        Ok(if matches!(self, Self::Shrine(Some(_))) {
            "Imbuement shrine opened".into()
        } else {
            "Use: requirements not met".into()
        })
    }

    async fn world_context_response(
        &mut self,
        command: &Command,
        raw_wire: bool,
    ) -> Result<Response, SessionError> {
        assert!(matches!(
            (&command.target, command.action),
            (Target::Object(_), Action::Use)
        ));
        match std::mem::replace(self, Self::Shrine(None)) {
            Self::MultiTraining => Ok(Response::MultiOfflineTraining),
            Self::Shrine(Some(window)) => Ok(Response::Imbuement(ImbueResponse {
                status: CommandStatus::Accepted,
                reply: Some(imbuement::ImbuementReply {
                    result: imbuement::ImbuementResult::Ok,
                    window: Some(window),
                }),
                success: Vec::new(),
            })),
            Self::Shrine(None) => self
                .world_context(command, raw_wire)
                .await
                .map(Response::Feedback),
        }
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

#[tokio::test]
async fn imbuement_shrine_use_opens_panel_through_world_context_handoff() -> Result<(), SessionError>
{
    let (link, _, outbox) = play_channel();
    outbox.imbue_initialize(true);
    let command = Command {
        action: Action::Use,
        target: Target::Object(WorldObjectTarget {
            placement: vec![1; 40],
            expected_revision: 1,
        }),
        selection: None,
    };

    outbox
        .world_context_run(&mut WorldUsePeer::Shrine(None), &command)
        .await?;
    assert!(!link.imbue_panel().open);
    assert!(link.imbue_panel().window.is_none());
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Use: requirements not met")
    );

    // Initial shrine window from gameplay_transport/imbuement.rs:352.
    let window = imbuement::ImbuementWindow {
        slot_count: 0,
        applied: Vec::new(),
        offers: Vec::new(),
        clear_gold: 15_000,
    };
    link.imbue_item(ItemHandle::MIN);
    outbox
        .world_context_run(&mut WorldUsePeer::Shrine(Some(window.clone())), &command)
        .await?;
    let panel = link.imbue_panel();
    assert!(panel.open);
    assert_eq!(panel.window, Some(window));
    assert_eq!(panel.item, None);
    Ok(())
}

#[test]
fn multi_training_statue_use_delivers_one_picker_offer() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use crate::play::PlayView;
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition,
        world_map::{
            MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
        },
    };
    use std::num::NonZeroU32;

    let mut view = PlayView::new(TileCoord::new(100, 200), 0, &[])?;
    let position = ActorPosition {
        x: 101,
        y: 200,
        floor: 0,
    };
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [7; 32],
            bundle_digest: [8; 32],
            reset_epoch: 1,
            origin: position,
            first_visible_floor: 0,
        },
        tiles: vec![MapTile {
            position,
            items: vec![MapItem {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: 1,
                },
                appearance_id: 52963,
            }],
            more: false,
            ground_speed: 0,
        }],
    })?;

    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, false);
    let menu = view
        .world_context(TileCoord::new(101, 200), &link)
        .ok_or("statue menu")?;
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    let PlayCommand::WorldContext(command) = commands.try_recv()? else {
        return Err("statue USE did not reach the ordinary world context route".into());
    };
    assert_eq!(command.target, menu.target);
    assert!(!link.take_multi_training_offer());

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(outbox.world_context_run(&mut WorldUsePeer::MultiTraining, &command))?;
    assert!(link.take_multi_training_offer());
    assert!(!link.take_multi_training_offer());
    assert!(
        commands.try_recv().is_err(),
        "opening the picker does not enqueue a logout"
    );
    Ok(())
}
