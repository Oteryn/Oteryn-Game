//! The House move-out window: the chosen date, the state the server holds and the way back, and
//! the tab of the house transfer.
use super::{
    super::services::picks::{choose, tab},
    fill, id, press, reads, window,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_client_ui::house::{format_ownership_date, parse_ownership_date};
use oteryn_protocol_oteryn::{
    house_move_out::{
        CAPABILITY_HOUSE_MOVE_OUT_V1, COMMAND_TYPE_HOUSE_MOVE_OUT,
        COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY, HouseMoveOutReply, HouseMoveOutRequest,
        decode_house_move_out_request, encode_house_move_out_reply, encode_house_move_out_request,
    },
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_command_refusal_detail,
    },
};

const CAPABILITIES: [u32; 3] = [
    CAPABILITY_HOUSE_MOVE_OUT_V1,
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];
/// `content/houses/houses-00000-00499.json`.
const HOUSE: &str = "oteryn:content.house.fibula_village_1";
/// The slots of the year, the month and the day.
const DATE: [usize; 3] = [1, 2, 3];

/// The time `days` from now.
fn later(days: i64) -> TestResult<i64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    Ok(i64::try_from(now.as_millis())? + days * 86_400_000)
}

/// The end of the day of this time.
fn day_end(ms: i64) -> TestResult<i64> {
    let text = format_ownership_date(ms);
    let day = text.get(..10).ok_or("no date")?;
    Ok(parse_ownership_date(&format!("{day} 23:59:59 UTC")).map_err(fault)?)
}

const NO_NOTICE: HouseMoveOutReply = HouseMoveOutReply {
    operation: None,
    state: 0,
    due_at_unix_ms: 0,
    census_count: 0,
    delivered: 0,
};

/// The answer `house_move_out_wire` (`dispatch-house`, `house_move_out.rs`) gives, with the
/// refusal as `routing/house_move_out.rs` sends it.
fn answer(notice: &mut HouseMoveOutReply, due: i64, payload: &[u8]) -> Result<Answer, String> {
    let request = decode_house_move_out_request(payload).map_err(fault)?;
    let pending = notice.state == 1;
    let refusal = match request.action {
        1 if pending => Some(RefusalDetail::MoveOutAlreadyPending),
        1 if request.due_at_unix_ms != due => Some(RefusalDetail::InvalidNoticeWindow),
        2 if !pending => Some(RefusalDetail::NoCancellableNotice),
        _ => None,
    };
    if let Some(reason) = refusal {
        let mut bytes = Vec::new();
        append_command_refusal_detail(&mut bytes, &CAPABILITIES, reason);
        return Ok(Answer::reject(bytes));
    }
    match request.action {
        1 => {
            *notice = HouseMoveOutReply {
                operation: Some(id(12)),
                state: 1,
                due_at_unix_ms: request.due_at_unix_ms,
                ..NO_NOTICE
            };
        }
        2 => notice.state = 4,
        _ => {}
    }
    encode_house_move_out_reply(notice)
        .map(Answer::accept)
        .map_err(fault)
}

fn opened(size: [u32; 2], due: i64) -> TestResult<Played> {
    let mut notice = NO_NOTICE;
    let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| match kind {
        COMMAND_TYPE_HOUSE_MOVE_OUT | COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY => {
            answer(&mut notice, due, payload)
        }
        _ => Err("no move-out command".into()),
    })?;
    let client = &mut played.client;
    client.wait("the move-out of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_move_out_panel().selected)
    })?;
    client.link()?.house_move_out_open();
    reads(client, "House move-out")?;
    Ok(played)
}

/// Presses the button, which sends this action and time for the typed house.
fn step(
    played: &mut Played,
    button: &str,
    (action, due_at_unix_ms): (u8, i64),
    answer: &str,
) -> TestResult {
    press(&mut played.client, button)?;
    let kind = if action == 0 {
        COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
    } else {
        COMMAND_TYPE_HOUSE_MOVE_OUT
    };
    let expected = encode_house_move_out_request(&HouseMoveOutRequest {
        house: HOUSE.into(),
        action,
        due_at_unix_ms,
    })
    .map_err(fault)?;
    assert_eq!(played.sent(kind)?, expected, "{button}");
    reads(&mut played.client, answer)
}

#[test]
fn a_notice_carries_the_chosen_date_and_can_be_cancelled() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // The window offers tomorrow; the server of this test wants the 15th of next January.
            let tomorrow = day_end(later(1)?)?;
            let year = format_ownership_date(later(0)?);
            let year = year.get(..4).ok_or("no year")?.parse::<u16>()? + 1;
            let day = format!("{year}-01-15");
            let due = parse_ownership_date(&format!("{day} 23:59:59 UTC")).map_err(fault)?;
            let shown = format_ownership_date(due);
            let mut played = opened(size, due)?;
            fill(&mut played.client, 0, HOUSE)?;
            step(&mut played, "Query", (0, 0), "No notice")?;
            step(
                &mut played,
                "Notice",
                (1, tomorrow),
                "The requested move-out date is outside the notice window.",
            )?;
            let client = &mut played.client;
            let year = year.to_string();
            for (slot, option) in DATE.into_iter().zip([year.as_str(), "02", "31"]) {
                choose(client, slot, option)?;
            }
            // February has no 31st.
            press(client, "Notice")?;
            reads(client, "Choose a valid date")?;
            assert!(played.unread(COMMAND_TYPE_HOUSE_MOVE_OUT).is_empty());
            choose(&mut played.client, 2, "01")?;
            choose(&mut played.client, 3, "15")?;
            let notice = format!("Notice: due {shown}; delivered 0/0");
            let cancelled = format!("Cancelled: due {shown}; delivered 0/0");
            for (button, request, answer) in [
                ("Notice", (1, due), notice.as_str()),
                ("Notice", (1, due), "A move-out notice is already pending."),
                ("Query", (0, 0), "Move-out status updated"),
                ("Cancel", (2, 0), cancelled.as_str()),
                ("Cancel", (2, 0), "There is no move-out notice to cancel."),
            ] {
                step(&mut played, button, request, answer)?;
            }
            assert!(played.unread(COMMAND_TYPE_HOUSE_MOVE_OUT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn the_transfer_tab_replaces_the_move_out_and_closes_alone() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, 1)?;
            let client = &mut played.client;
            tab(client, "House transfer")?;
            client.wait("the transfer in place of the move-out", |app| {
                Live::play(app).is_some_and(|play| {
                    play.link.house_transfer_panel().open && !play.link.house_move_out_panel().open
                })
            })?;
            reads(client, "Unavailable in this session")?;
            press(client, "Close")?;
            client.wait("no form behind the closed one", |app| window(app).is_none())?;
        }
        Ok(())
    })
}
