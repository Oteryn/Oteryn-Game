//! P05 replay of a Task Board query and a Bounty Point upgrade.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use task_board::full::{Bounty, Reply, TalismanPath, Weekly, decode_request, encode_reply};

type Error = Box<dyn std::error::Error>;

struct Captured {
    query: Vec<u8>,
    upgrade: Vec<u8>,
    expected: String,
}

fn reply(refusal: u8, bounty_points: u64, damage: TalismanPath) -> Reply {
    let mut talisman = [TalismanPath {
        next_cost: 5,
        ..TalismanPath::default()
    }; 4];
    talisman[0] = damage;
    Reply {
        weekly_results: None,
        refusal,
        period: 2_913,
        points: 0,
        bounty_points,
        soulseals: 0,
        weekly: Weekly {
            started: false,
            difficulty: 0,
            expanded: false,
            multiplier: 1,
            kill_experience: 0,
            delivery_experience: 0,
            pending_points: 0,
            pending_soulseals: 0,
            kills: Vec::new(),
            deliveries: Vec::new(),
        },
        bounty: Bounty {
            elite: false,
            state: 0,
            difficulty: 0,
            selected: 0,
            current: 0,
            rerolls: 0,
            daily_reroll_at: 0,
            daily_bounty_claimed_for_committed_reset: false,
            offers: Vec::new(),
            active: None,
            lists: Vec::new(),
        },
        talisman,
        shop: Vec::new(),
    }
}

fn fixture(funded: bool) -> Result<Captured, Error> {
    let encode = |reply: &Reply| encode_reply(reply).map_err(|e| format!("{e:?}"));
    let before = TalismanPath {
        level: 0,
        bonus: 0,
        next_cost: 5,
    };
    let after = TalismanPath {
        level: 1,
        bonus: 300,
        next_cost: 17,
    };
    if funded {
        Ok(Captured {
            query: encode(&reply(0, 30, before))?,
            upgrade: encode(&reply(0, 25, after))?,
            expected: "bounty_points_before=30\nbounty_points_after=25\ntalisman_before=0,0,5|0,0,5|0,0,5|0,0,5\ntalisman_after=1,300,17|0,0,5|0,0,5|0,0,5\nrefusal=0\n".into(),
        })
    } else {
        Ok(Captured {
            query: encode(&reply(0, 0, before))?,
            upgrade: encode(&reply(4, 0, before))?,
            expected: "bounty_points_before=0\nbounty_points_after=0\ntalisman_before=0,0,5|0,0,5|0,0,5|0,0,5\ntalisman_after=0,0,5|0,0,5|0,0,5|0,0,5\nrefusal=4\n".into(),
        })
    }
}

fn captured() -> Result<Captured, Error> {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return fixture(true);
    };
    let path = std::path::Path::new(&path);
    Ok(Captured {
        query: std::fs::read(path.join("p05-query.bin"))?,
        upgrade: std::fs::read(path.join("p05-upgrade.bin"))?,
        expected: std::fs::read_to_string(path.join("p05-expected.txt"))?,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload: payload.to_vec(),
    }
}

/// The Talisman lines the player must see for a `level,bonus,next_cost|...` capture value.
fn talisman_lines(value: &str) -> Vec<String> {
    value
        .split('|')
        .enumerate()
        .map(|(path, fields)| {
            let f: Vec<&str> = fields.split(',').collect();
            format!(
                "Talisman {} ({}): level {}, bonus {}, next cost {}",
                path + 1,
                ["Damage", "Life leech", "Loot", "Bestiary"][path],
                f[0],
                f[1],
                f[2]
            )
        })
        .collect()
}

fn shown(panel: &TaskBoardPanel) -> Vec<String> {
    panel_text(panel)
        .lines()
        .filter(|line| line.starts_with("Talisman "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn e2e_p05_replays_bounty_point_upgrade() -> Result<(), Error> {
    check_replay(captured()?)
}

#[test]
fn e2e_p05_preserves_talisman_when_bounty_points_are_insufficient() -> Result<(), Error> {
    check_replay(fixture(false)?)
}

fn check_replay(captured: Captured) -> Result<(), Error> {
    let e = captured.expected.as_str();
    let mut panel = TaskBoardPanel {
        selected: true,
        markers_selected: true,
        ..TaskBoardPanel::default()
    };
    full_request(&mut panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(
        &mut panel,
        &result(CommandStatus::Accepted, &captured.query),
    );
    assert_eq!(shown(&panel), talisman_lines(value(e, "talisman_before")?));
    assert_eq!(
        panel
            .weekly
            .as_ref()
            .map(|r| r.bounty_points.to_string())
            .as_deref(),
        Some(value(e, "bounty_points_before")?)
    );

    let upgrade =
        talisman::request(&mut panel, talisman::Intent::Upgrade(0)).ok_or("upgrade request")?;
    let sent = decode_request(&upgrade.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((sent.action, sent.selection), (18, 0));
    apply_full_result(
        &mut panel,
        &result(CommandStatus::Accepted, &captured.upgrade),
    );
    let refusal = value(e, "refusal")?;
    let expected_feedback = match refusal {
        "0" => None,
        "4" => Some("The server refused: insufficient points, tokens, or rule resources"),
        "6" => Some("The server refused: progression or claim limit reached"),
        _ => return Err(format!("unexpected upgrade refusal {refusal}").into()),
    };
    assert_eq!(panel.feedback(), expected_feedback);
    assert_eq!(shown(&panel), talisman_lines(value(e, "talisman_after")?));
    assert_eq!(
        panel
            .weekly
            .as_ref()
            .map(|r| r.bounty_points.to_string())
            .as_deref(),
        Some(value(e, "bounty_points_after")?)
    );
    if refusal == "0" {
        assert_ne!(value(e, "talisman_before")?, value(e, "talisman_after")?);
    } else {
        assert_eq!(value(e, "talisman_before")?, value(e, "talisman_after")?);
        assert_eq!(
            value(e, "bounty_points_before")?,
            value(e, "bounty_points_after")?
        );
    }

    // A malformed reply keeps the confirmed board.
    let kept = panel.weekly.clone();
    talisman::request(&mut panel, talisman::Intent::Upgrade(0)).ok_or("upgrade request")?;
    apply_full_result(&mut panel, &result(CommandStatus::Accepted, &[0x07]));
    assert_eq!(
        panel.feedback(),
        Some("The server returned an invalid Task Board reply")
    );
    assert_eq!(panel.weekly, kept);
    Ok(())
}

#[test]
fn task_board_daily_bounty_gap_0578_refusal_refreshes_cap() -> Result<(), Error> {
    let mut board = reply(0, 0, TalismanPath::default());
    board.bounty.rerolls = REROLL_TOKEN_CAP - 1;
    board.bounty.daily_reroll_at = 1;
    let mut panel = TaskBoardPanel {
        selected: true,
        open: true,
        daily_bounty_selected: true,
        daily_bounty_claimed_selected: true,
        weekly: Some(board.clone()),
        ..Default::default()
    };
    full_request(&mut panel, FullIntent::ClaimDailyBountyToken).ok_or("daily claim")?;
    assert!(full_request(&mut panel, FullIntent::ClaimDailyBountyToken).is_none());
    assert_eq!(panel.weekly.as_ref(), Some(&board));

    // The balance may reach the cap in the world before the claim arrives.
    board.refusal = 6;
    board.bounty.rerolls = REROLL_TOKEN_CAP;
    let payload = task_board::full::encode_reply_with_extensions(&board, Default::default(), true)
        .map_err(|e| format!("{e:?}"))?;
    apply_full_result(&mut panel, &result(CommandStatus::Accepted, &payload));
    assert_eq!(panel.weekly.as_ref(), Some(&board));
    assert_eq!(
        panel.feedback(),
        Some("The server refused: progression or claim limit reached")
    );
    assert!(!panel.pending);
    assert!(full_request(&mut panel, FullIntent::ClaimDailyBountyToken).is_none());
    board.refusal = 0;
    board.bounty.rerolls -= 1;
    let payload = task_board::full::encode_reply_with_extensions(&board, Default::default(), true)
        .map_err(|e| format!("{e:?}"))?;
    apply_full_result(&mut panel, &result(CommandStatus::Accepted, &payload));
    assert!(full_request(&mut panel, FullIntent::ClaimDailyBountyToken).is_some());
    Ok(())
}

#[test]
fn task_board_markers_follow_reply_negotiation() -> Result<(), Error> {
    use task_board::full::{KillTask, Markers, encode_reply_with_markers};

    let mut board = reply(0, 0, TalismanPath::default());
    board.weekly.started = true;
    board.weekly.kills.push(KillTask {
        race: "oteryn:creature.rat".into(),
        required: 25,
        current: 0,
    });
    let markers = Markers {
        weekly_bestiary: 1,
        ..Markers::default()
    };
    let payload = encode_reply_with_markers(&board, markers).map_err(|e| format!("{e:?}"))?;
    let extended = result(CommandStatus::Accepted, &payload);
    let mut panel = TaskBoardPanel::default();
    apply_full_result(&mut panel, &extended);
    assert!(panel.weekly.is_none());

    panel.markers_selected = true;
    apply_full_result(&mut panel, &extended);
    assert_eq!(panel.weekly.as_ref(), Some(&board));
    assert_eq!(panel.markers, markers);

    let legacy = encode_reply(&board).map_err(|e| format!("{e:?}"))?;
    apply_full_result(&mut panel, &result(CommandStatus::Accepted, &legacy));
    assert_eq!(panel.markers, Markers::default());
    Ok(())
}
