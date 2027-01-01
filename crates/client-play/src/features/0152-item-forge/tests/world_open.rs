use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use crate::play::{PlayLink, Stepper, mailbox::lock, play_channel};
use oteryn_client_runtime::{
    forge_preview,
    raw_feature::FeatureCommand,
    server_mechanic::ServerMechanicCommand,
    world_interaction::{Action, Command, Target},
};
use oteryn_client_ui::localization::{self, Language};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
    forge_world_open::{CAPABILITY_FORGE_WORLD_OPEN_V1, COMMAND_TYPE_FORGE_WORLD_OPEN, Status},
    item_forge::CAPABILITY_ITEM_FORGE_V1,
    world_map::{
        MapDefinition, MapOrigin, WorldMapViewSnapshot, decode_world_map_snapshot,
        encode_world_map_snapshot,
    },
};
use std::{num::NonZeroU32, time::Duration};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const BOTH: &[u32] = &[CAPABILITY_ITEM_FORGE_V1, CAPABILITY_FORGE_WORLD_OPEN_V1];
const FORGE_APPEARANCE: u16 = 37122;
const ORDINARY_APPEARANCE: u16 = 25061;
const FORGE_TILE: TileCoord = TileCoord::new(32209, 32274);
const ORDINARY_TILE: TileCoord = TileCoord::new(31959, 31896);
const GROUND_FLOOR: i16 = 7;

struct Peer {
    caps: &'static [u32],
    reply: Status,
    commands: Vec<ServerMechanicCommand>,
    previews: Vec<FeatureCommand>,
    ordinary_uses: usize,
    /// The logout fence closes between the object use and the preview read.
    logout_before_preview: bool,
}

impl Stepper for Peer {
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        self.caps.contains(&capability)
    }

    async fn server_mechanic(
        &mut self,
        request: &ServerMechanicCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        self.commands.push(request.clone());
        Ok(GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: self.reply.encode().into(),
        })
    }

    async fn feature(
        &mut self,
        request: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        if self.logout_before_preview {
            return Err(SessionError::LogoutInterrupted { sent: false });
        }
        self.previews.push(request.clone());
        Ok(GatedCommandResult {
            command_id: 2,
            status: CommandStatus::Rejected,
            server_sequence: 2,
            payload: Vec::new(),
        })
    }

    async fn world_context(&mut self, command: &Command, _: bool) -> Result<String, SessionError> {
        assert_eq!(command.action, Action::Use);
        self.ordinary_uses += 1;
        Ok("Ordinary use handled".into())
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

fn map_item(at: TileCoord, floor: i16, appearance_id: u16) -> WorldMapViewSnapshot {
    let mut map = super::super::feature_local_world_view::live_snapshot(at.x);
    map.header.origin.y = at.y;
    map.header.origin.floor = floor;
    let tile = &mut map.tiles[0];
    tile.position = map.header.origin;
    let mut object = tile.items[0];
    object.origin = MapOrigin::BaseOrdinal {
        ordinal: 7,
        object_revision: 1,
    };
    object.appearance_id = appearance_id;
    tile.items[0].definition = MapDefinition::Terrain(NonZeroU32::MIN);
    tile.items.push(object);
    map
}

async fn use_map_item(
    caps: &'static [u32],
    reply: Status,
    at: TileCoord,
    appearance_id: u16,
) -> TestResult<(PlayLink, Peer)> {
    let (link, peer, result) = run_map_item_use(caps, reply, at, appearance_id, false).await?;
    result?;
    Ok((link, peer))
}

async fn run_map_item_use(
    caps: &'static [u32],
    reply: Status,
    at: TileCoord,
    appearance_id: u16,
    logout_before_preview: bool,
) -> TestResult<(PlayLink, Peer, Result<(), SessionError>)> {
    let (link, mut rx, outbox) = play_channel();
    outbox.world_context_initialize(true, false);
    outbox.item_forge_initialize(caps.contains(&CAPABILITY_ITEM_FORGE_V1));
    let snapshot = map_item(at, GROUND_FLOOR, appearance_id);
    let payload = encode_world_map_snapshot(&snapshot)
        .map_err(|error| format!("encode map snapshot: {error:?}"))?;
    let map = decode_world_map_snapshot(&payload)
        .map_err(|error| format!("decode map snapshot: {error:?}"))?;
    let mut view = super::super::view()?;
    view.set_live_map(&map)?;
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.map = Some(Box::new(map));
        mailbox.item_forge.preview.selected = caps.contains(&CAPABILITY_ITEM_FORGE_V1);
    }

    let menu = view.world_context(at, &link).ok_or("map item menu")?;
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    let PlayCommand::WorldContext(command) = rx.try_recv()? else {
        return Err("Use did not reach the world-context dispatcher".into());
    };
    assert!(matches!(command.target, Target::Object(_)));
    let mut peer = Peer {
        caps,
        reply,
        commands: Vec::new(),
        previews: Vec::new(),
        ordinary_uses: 0,
        logout_before_preview,
    };
    let result = outbox.world_context_run(&mut peer, &command).await;
    assert!(!lock(&link.mailbox).world_context.pending);
    assert!(rx.try_recv().is_err());
    Ok((link, peer, result))
}

#[tokio::test]
async fn forge_world_open_leaves_other_map_item_uses_on_the_ordinary_route() -> TestResult {
    let (link, peer) =
        use_map_item(BOTH, Status::NotAForge, ORDINARY_TILE, ORDINARY_APPEARANCE).await?;
    assert!(peer.commands.is_empty());
    assert_eq!(peer.ordinary_uses, 1);
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Ordinary use handled")
    );
    assert!(!link.item_forge_panel().open);

    let (link, peer) = use_map_item(BOTH, Status::Opened, FORGE_TILE, FORGE_APPEARANCE).await?;
    assert_eq!(peer.commands.len(), 1);
    assert_eq!(peer.commands[0].command_type, COMMAND_TYPE_FORGE_WORLD_OPEN);
    assert_eq!(peer.ordinary_uses, 0);
    assert!(link.item_forge_panel().open);
    Ok(())
}

#[test]
fn forge_world_open_world_interaction_rejects_negative_static_object_floors() -> TestResult {
    let mut view = super::super::view()?;
    let (link, _, _) = play_channel();
    let tile = FORGE_TILE;
    let map = map_item(tile, GROUND_FLOOR, FORGE_APPEARANCE);
    view.set_live_map(&map)?;
    let menu = view
        .world_context(tile, &link)
        .ok_or("surface floor menu")?;
    let Target::Object(object) = menu.target else {
        return Err("surface floor did not resolve to a static object".into());
    };
    assert!(object.placement.ends_with(&[7, 7]));

    view.set_live_map(&map_item(tile, -GROUND_FLOOR, FORGE_APPEARANCE))?;
    assert!(view.world_context(tile, &link).is_none());
    Ok(())
}

#[test]
fn world_interaction_ordinary_static_use_keeps_the_published_object_target() -> TestResult {
    let mut view = super::super::view()?;
    let (link, mut commands, _) = play_channel();
    let snapshot = map_item(ORDINARY_TILE, GROUND_FLOOR, ORDINARY_APPEARANCE);
    view.set_live_map(&snapshot)?;
    let menu = view
        .world_context(ORDINARY_TILE, &link)
        .ok_or("ordinary use menu")?;
    let Target::Object(object) = &menu.target else {
        return Err("ordinary use did not resolve to a static object".into());
    };
    assert!(object.placement.ends_with(&[7, 7]));
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::WorldContext(Command { target: Target::Object(target), action: Action::Use, .. })
            if target == *object
    ));
    Ok(())
}

#[tokio::test]
async fn forge_world_open_use_sends_published_stack_index_with_both_capabilities() -> TestResult {
    let (_, peer) = use_map_item(BOTH, Status::Opened, FORGE_TILE, FORGE_APPEARANCE).await?;
    assert_eq!(
        peer.commands,
        [ServerMechanicCommand {
            capability: CAPABILITY_FORGE_WORLD_OPEN_V1,
            command_type: COMMAND_TYPE_FORGE_WORLD_OPEN,
            payload: vec![209, 125, 18, 126, 7, 1, 2, 145],
        }]
    );
    assert_eq!(peer.ordinary_uses, 0);
    for caps in [
        &[CAPABILITY_ITEM_FORGE_V1][..],
        &[CAPABILITY_FORGE_WORLD_OPEN_V1][..],
        &[],
    ] {
        let (link, peer) = use_map_item(caps, Status::Opened, FORGE_TILE, FORGE_APPEARANCE).await?;
        assert!(peer.commands.is_empty());
        assert_eq!(peer.ordinary_uses, 1);
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some("Ordinary use handled")
        );
    }
    Ok(())
}

#[tokio::test]
async fn forge_world_open_world_interaction_resolves_static_object_on_bundle_floor() -> TestResult {
    let (link, peer) = use_map_item(BOTH, Status::Opened, FORGE_TILE, FORGE_APPEARANCE).await?;
    assert_eq!(
        peer.commands,
        [ServerMechanicCommand {
            capability: CAPABILITY_FORGE_WORLD_OPEN_V1,
            command_type: COMMAND_TYPE_FORGE_WORLD_OPEN,
            payload: vec![209, 125, 18, 126, 7, 1, 2, 145],
        }]
    );
    assert!(link.item_forge_panel().open);
    Ok(())
}

#[tokio::test]
async fn forge_world_open_opens_existing_panel_and_refreshes_preview() -> TestResult {
    let (link, peer) = use_map_item(BOTH, Status::Opened, FORGE_TILE, FORGE_APPEARANCE).await?;
    assert!(link.item_forge_panel().open);
    assert!(link.world_context_feedback().is_none());
    assert_eq!(peer.previews.len(), 1);
    assert_eq!(
        peer.previews[0].kind,
        forge_preview::COMMAND_TYPE_FORGE_PREVIEW
    );
    assert!(matches!(
        forge_preview::Request::decode(&peer.previews[0].payload),
        Some(forge_preview::Request {
            selection: forge_preview::Selection::BrowseSlots { after: 0 },
            ..
        })
    ));
    Ok(())
}

/// The worker knows only the object use, so the stopped preview read frees its own panel.
#[tokio::test]
async fn forge_world_open_frees_the_preview_a_logout_stopped() -> TestResult {
    let (link, _, result) =
        run_map_item_use(BOTH, Status::Opened, FORGE_TILE, FORGE_APPEARANCE, true).await?;
    assert!(matches!(
        result,
        Err(SessionError::LogoutInterrupted { sent: false })
    ));
    let panel = link.item_forge_panel();
    assert!(panel.open);
    assert!(panel.preview.pending.is_none(), "the preview stays locked");
    assert_eq!(
        panel.preview.feedback.as_deref(),
        Some("Not sent. Try again.")
    );
    Ok(())
}

#[tokio::test]
async fn forge_world_open_refusals_show_localized_feedback_without_retrying() -> TestResult {
    for (status, message) in [
        (Status::NotAForge, "That object is not a Forge."),
        (Status::OutOfReach, "The Forge is out of reach."),
        (Status::Busy, "The Forge is busy. You may try again."),
        (
            Status::Unavailable,
            "The Forge is unavailable in this session.",
        ),
    ] {
        let (link, peer) = use_map_item(BOTH, status, FORGE_TILE, FORGE_APPEARANCE).await?;
        assert_eq!(peer.commands.len(), 1, "{status:?}");
        assert!(peer.previews.is_empty(), "{status:?}");
        assert!(!link.item_forge_panel().open, "{status:?}");
        assert_eq!(peer.ordinary_uses, 0, "{status:?}");
        assert_eq!(
            link.world_context_feedback().as_deref(),
            Some(localization::translate(localization::current(), message)),
            "{status:?}"
        );
        for language in Language::ALL
            .into_iter()
            .filter(|lang| *lang != Language::En)
        {
            assert_ne!(
                localization::translate(language, message),
                message,
                "{language:?}"
            );
        }
    }
    Ok(())
}
