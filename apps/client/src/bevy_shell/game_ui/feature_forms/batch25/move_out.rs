//! The House move-out window: the typed date, the state the server holds and the way back.
use super::{fill, id, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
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
const TOO_SOON: &str = "1799000000000";
const DUE: &str = "1800000000000";
const DUE_MS: i64 = 1_800_000_000_000;

const NO_NOTICE: HouseMoveOutReply = HouseMoveOutReply {
    operation: None,
    state: 0,
    due_at_unix_ms: 0,
    census_count: 0,
    delivered: 0,
};

/// The answer `house_move_out_wire` (`dispatch-house`, `house_move_out.rs`) gives, with the
/// refusal as `routing/house_move_out.rs` sends it.
fn answer(notice: &mut HouseMoveOutReply, payload: &[u8]) -> Result<Answer, String> {
    let request = decode_house_move_out_request(payload).map_err(fault)?;
    let pending = notice.state == 1;
    let refusal = match request.action {
        1 if pending => Some(RefusalDetail::MoveOutAlreadyPending),
        1 if request.due_at_unix_ms != DUE_MS => Some(RefusalDetail::InvalidNoticeWindow),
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

fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut notice = NO_NOTICE;
    let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, payload| match kind {
        COMMAND_TYPE_HOUSE_MOVE_OUT | COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY => {
            answer(&mut notice, payload)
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

#[test]
fn a_notice_carries_the_typed_date_and_can_be_cancelled() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            fill(&mut played.client, 0, HOUSE)?;
            fill(&mut played.client, 1, "tomorrow")?;
            press(&mut played.client, "Notice")?;
            reads(
                &mut played.client,
                "Enter a positive Unix time in milliseconds",
            )?;
            assert!(played.unread(COMMAND_TYPE_HOUSE_MOVE_OUT).is_empty());
            for (button, date, (action, due_at_unix_ms), shown) in [
                ("Query", TOO_SOON, (0, 0), "No notice: due 0 ms"),
                (
                    "Notice",
                    TOO_SOON,
                    (1, 1_799_000_000_000),
                    "The requested move-out date is outside the notice window.",
                ),
                (
                    "Notice",
                    DUE,
                    (1, DUE_MS),
                    "\nNotice: due 1800000000000 ms; delivered 0/0",
                ),
                (
                    "Notice",
                    DUE,
                    (1, DUE_MS),
                    "A move-out notice is already pending.",
                ),
                ("Query", DUE, (0, 0), "Move-out status updated"),
                (
                    "Cancel",
                    DUE,
                    (2, 0),
                    "Cancelled: due 1800000000000 ms; delivered 0/0",
                ),
                (
                    "Cancel",
                    DUE,
                    (2, 0),
                    "There is no move-out notice to cancel.",
                ),
            ] {
                fill(&mut played.client, 1, date)?;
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
                assert_eq!(played.sent(kind)?, expected, "{button} {date}");
                reads(&mut played.client, shown)?;
            }
            assert!(played.unread(COMMAND_TYPE_HOUSE_MOVE_OUT).is_empty());
        }
        Ok(())
    })
}
