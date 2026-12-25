use oteryn_client_ui::daily_reward::{
    CommandStatus, DailyRewardCommand, DailyRewardPanel, DailyRewardReply, DailyRewardResponse,
    Intent, apply_result, daily_reward::DailyRewardWall, decode_reply, panel_text, request,
};

// Recorded command 6322 wall and command 6321 claim payloads from the dispatch
// PostgreSQL cases for lost acknowledgement and withdrawn access.
const OPEN_WALL: &[u8] = &[8, 1, 16, 0, 24, 1, 32, 0, 40, 0, 56, 1, 64, 2];
// The open wall with the eligibility and balance fields set to zero.
const EMPTY_WALL: &[u8] = &[8, 1, 16, 0, 24, 1, 32, 0, 40, 0, 56, 0, 64, 0];
const CLAIMED_WALL: &[u8] = &[8, 2, 16, 1, 24, 1, 32, 1, 40, 0, 56, 0, 64, 1];
const NO_ACCESS: &[u8] = &[8, 4];
const CLAIMED: &[u8] = &[
    8, 1, 18, 16, 1, 162, 92, 71, 16, 177, 124, 3, 142, 181, 159, 10, 78, 122, 189, 221,
];

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn refresh(panel: &mut DailyRewardPanel, bytes: &[u8]) -> TestResult {
    assert_eq!(
        request(panel, Intent::Refresh),
        Some(DailyRewardCommand::Query)
    );
    let (wall, access) = DailyRewardWall::decode_remote(bytes).map_err(|err| format!("{err:?}"))?;
    assert!(apply_result(
        panel,
        &DailyRewardResponse {
            status: CommandStatus::Accepted,
            reply: Some(DailyRewardReply::RemoteWall(wall, access)),
        }
    ));
    Ok(())
}

fn open_panel() -> DailyRewardPanel {
    DailyRewardPanel {
        selected: true,
        open: true,
        access_selected: true,
        ..DailyRewardPanel::default()
    }
}

#[test]
fn remote_claim_receipt_hides_old_balance_until_wall_confirms_one_token_spent() -> TestResult {
    let mut panel = open_panel();
    refresh(&mut panel, OPEN_WALL)?;
    assert_eq!(
        panel.access.map(|access| access.instant_access_tokens),
        Some(2)
    );
    assert!(panel.remote_claim_available());
    assert_eq!(
        request(&mut panel, Intent::RemoteClaim),
        Some(DailyRewardCommand::RemoteClaim)
    );

    assert!(apply_result(
        &mut panel,
        &DailyRewardResponse {
            status: CommandStatus::DuplicateReplay,
            reply: Some(decode_reply(DailyRewardCommand::RemoteClaim, CLAIMED)?),
        }
    ));
    assert_eq!(panel.access, None);
    assert!(!panel.remote_claim_available());
    assert!(panel_text(&panel).contains("Daily reward claimed"));
    assert!(panel_text(&panel).contains("Status: claimed"));

    refresh(&mut panel, CLAIMED_WALL)?;
    assert_eq!(
        panel.access.map(|access| access.instant_access_tokens),
        Some(1)
    );
    assert!(!panel.remote_claim_available());
    assert!(panel_text(&panel).contains("Status: claimed"));
    Ok(())
}

#[test]
fn remote_claim_refusal_revokes_entitlement_and_refresh_shows_no_tokens() -> TestResult {
    let mut panel = open_panel();
    refresh(&mut panel, OPEN_WALL)?;
    assert!(panel.remote_claim_available());
    assert_eq!(
        request(&mut panel, Intent::RemoteClaim),
        Some(DailyRewardCommand::RemoteClaim)
    );

    assert!(!apply_result(
        &mut panel,
        &DailyRewardResponse {
            status: CommandStatus::Rejected,
            reply: Some(decode_reply(DailyRewardCommand::RemoteClaim, NO_ACCESS)?),
        }
    ));
    assert!(!panel.pending);
    assert_eq!(
        panel
            .access
            .map(|access| (access.instant_access_tokens, access.remote_eligible)),
        Some((2, false))
    );
    assert!(!panel.remote_claim_available());
    assert!(panel_text(&panel).contains("The daily reward cannot be claimed now"));

    refresh(&mut panel, EMPTY_WALL)?;
    assert_eq!(
        panel.access.map(|access| access.instant_access_tokens),
        Some(0)
    );
    assert_eq!(request(&mut panel, Intent::RemoteClaim), None);
    assert!(panel_text(&panel).contains("Status: not available"));
    assert_eq!(panel.claim_receipts, [None; 8]);
    Ok(())
}
