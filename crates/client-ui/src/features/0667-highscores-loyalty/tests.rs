use super::*;
use crate::highscores::Action;
use crate::highscores_loyalty::LOYALTY_CATEGORY;
use oteryn_client_runtime::{
    highscores::wire::{HighscoreRow, HighscoresResult, encode_highscores_result},
    server_mechanic::CommandStatus,
};

#[test]
fn loyalty_v2_reply_projects_the_world_rank() -> Result<(), String> {
    let mut panel = HighscoresPanel {
        selected: true,
        loyalty_selected: true,
        loyalty_v2_selected: true,
        ..Default::default()
    };
    let request = highscores::request(
        &mut panel,
        Action::Filter {
            category: LOYALTY_CATEGORY,
            vocation: 1,
        },
    )
    .ok_or("missing Loyalty request")?;
    assert_eq!((request.capability, request.command_type), (9, 14));
    let reply = HighscoresResult {
        world: None,
        category: LOYALTY_CATEGORY,
        snapshot_id: 1,
        computed_at: 1,
        page: 1,
        has_more: false,
        rows: vec![HighscoreRow {
            rank: 73,
            name: "Loyal Knight".into(),
            vocation: "knight".into(),
            level: 90,
            value: 900,
        }],
        own_row: None,
        total_pages: None,
        own_page: None,
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: encode_highscores_result(&reply).map_err(|error| format!("{error:?}"))?,
        },
    );
    assert!(is_active(&panel));
    assert!(highscores::panel_text(&panel).contains("73 | Loyal Knight"));
    assert_eq!(
        missing_own_rank_text(&panel),
        Some("Your account is not ranked in this list")
    );
    Ok(())
}
