use super::*;
use oteryn_client_runtime::highscores::wire::{self, HighscoreRow};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

type BoxError = Box<dyn std::error::Error>;

fn row(rank: u64, name: &str, vocation: &str, level: u32, value: u64) -> HighscoreRow {
    HighscoreRow {
        rank,
        name: name.into(),
        vocation: vocation.into(),
        level,
        value,
    }
}

fn panel() -> HighscoresPanel {
    HighscoresPanel {
        selected: true,
        ..HighscoresPanel::default()
    }
}

#[test]
fn malformed_highscores_reply_keeps_the_visible_page() -> Result<(), BoxError> {
    assert_malformed_reply_keeps_the_visible_page()
}

fn assert_malformed_reply_keeps_the_visible_page() -> Result<(), BoxError> {
    let mut panel = panel();
    panel.category = 1;
    let kept = wire::HighscoresResult {
        world: None,
        total_pages: None,
        own_page: None,
        category: 1,
        snapshot_id: 1,
        computed_at: 0,
        page: 1,
        has_more: false,
        rows: vec![row(1, "Ada", "Knight", 120, 9_000_000)],
        own_row: None,
    };
    panel.reply = Some(kept.clone());
    request(&mut panel, Action::Refresh).ok_or("highscores query not produced")?;
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![0xff, 0x01],
        },
    );
    assert_eq!(panel.reply, Some(kept));
    assert_eq!(
        panel.feedback.as_deref(),
        Some("The server returned invalid highscores")
    );
    Ok(())
}

#[test]
fn world_request_respects_the_selected_world_type() -> Result<(), Box<dyn std::error::Error>> {
    use super::{Action, HighscoresPanel};
    use oteryn_client_runtime::highscores::catalogue::{Entry, WorldId, WorldType};

    let world = WorldId::decode(&[1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1])
        .map_err(|e| format!("{e:?}"))?;
    let mut panel = HighscoresPanel {
        selected: true,
        catalogue_selected: true,
        catalogue_loaded: true,
        world_type: Some(WorldType::Open),
        admitted_world: Some(world),
        catalogue: vec![Entry {
            world,
            world_type: WorldType::Optional,
        }],
        ..Default::default()
    };

    assert!(super::request(&mut panel, Action::World(Some(world))).is_none());
    assert!(super::request(&mut panel, Action::World(None)).is_none());
    assert!(!panel.pending);
    assert_eq!(panel.world_type, Some(WorldType::Open));

    panel.world_type = Some(WorldType::Optional);
    assert!(super::request(&mut panel, Action::World(Some(world))).is_some());
    Ok(())
}
