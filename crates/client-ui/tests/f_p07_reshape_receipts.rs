use oteryn_client_ui::wheel_allocation::{
    CommandStatus, Intent, WheelCommand, WheelPanel, WheelResponse, apply_result, atelier, gems,
    panel_text, request, wheel,
};

type Error = Box<dyn std::error::Error>;

// Fixed Atelier v2 wire fixtures. The refusal retains revision 4 and modifier 31.
// The recovered receipt advances to revision 5 and changes only position 1.
// Each reply includes a Greater gem and fresh Premium and temple eligibility.
const CURRENT: &[u8] = &[
    8, 0, 16, 4, 26, 28, 10, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    16, 2, 24, 0, 40, 31, 40, 0, 40, 5, 64, 4, 72, 1, 80, 1, 96, 1, 104, 0,
];
const REFUSED: &[u8] = &[
    8, 1, 16, 4, 26, 28, 10, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    16, 2, 24, 0, 40, 31, 40, 0, 40, 5, 64, 4, 72, 1, 80, 1, 96, 1, 104, 0,
];
const RECOVERED: &[u8] = &[
    8, 0, 16, 5, 26, 28, 10, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    16, 2, 24, 0, 40, 7, 40, 0, 40, 5, 64, 4, 72, 1, 80, 1, 96, 1, 104, 0,
];

fn occurrence(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn response(
    kind: u32,
    status: CommandStatus,
    receipt: &[u8],
    live: &[u8],
) -> Result<WheelResponse, Error> {
    Ok(WheelResponse {
        kind,
        status,
        payload: receipt.to_vec(),
        wheel: Some(
            wheel::encode_wheel_reply(&wheel::WheelAllocationReply {
                refused: false,
                revision: 4,
                points: [0; 36],
                vessels: None,
            })
            .map_err(|error| format!("{error:?}"))?,
        ),
        atelier: Some(Ok(live.to_vec())),
        gift_activation: None,
        resources: Some(Ok(atelier::resources::encode_reply(
            &atelier::resources::ResourceBalances {
                carried_gold: 500_000,
                basic_fragments: 4,
                ..Default::default()
            },
        ))),
    })
}

fn review(panel: &mut WheelPanel, marker: u8, revision: u64) -> Result<WheelCommand, Error> {
    assert!(gems::stage(panel, Intent::Reshape, occurrence(marker)));
    let quote = panel.gems.review.as_ref().ok_or("reshape quote")?;
    assert!(quote.text.contains("125000 gold and 1 lesser fragments"));
    assert!(panel.pending.is_none());
    let command = gems::confirm(panel).ok_or("confirm current quote")?;
    assert_eq!(command.kind, atelier::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE);
    let sent =
        atelier::v2::decode_reshape(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(sent.expected_revision, revision);
    assert_eq!(sent.occurrence, occurrence(marker));
    assert_eq!((sent.gem, sent.position), ([17; 16], 1));
    Ok(command)
}

#[test]
fn reshape_refusal_and_recovered_success_require_a_current_revision_quote() -> Result<(), Error> {
    let mut panel = WheelPanel {
        selected: true,
        atelier_v2: true,
        ..Default::default()
    };
    let refresh = request(&mut panel, Intent::Refresh, [0; 16]).ok_or("initial refresh")?;
    assert!(apply_result(
        &mut panel,
        &response(refresh.kind, CommandStatus::Accepted, &[], CURRENT)?
    ));
    panel.modifier = Some((0, 31));
    let first = review(&mut panel, 1, 4)?;

    assert!(apply_result(
        &mut panel,
        &response(first.kind, CommandStatus::Accepted, REFUSED, CURRENT)?
    ));
    assert!(panel_text(&panel).contains("The server refused the change"));
    assert_eq!(
        panel.selected_gem().ok_or("unchanged gem")?.modifiers,
        [31, 0, 5]
    );
    assert!(panel.retry.is_none());
    let second = review(&mut panel, 2, 4)?;
    assert!(apply_result(
        &mut panel,
        &response(
            second.kind,
            CommandStatus::DuplicateOutcomeExpired,
            &[],
            CURRENT
        )?
    ));
    assert!(!gems::stage(&mut panel, Intent::Reshape, occurrence(3)));
    let retry =
        request(&mut panel, Intent::Retry, [0; 16]).ok_or("recover lost acknowledgement")?;
    assert_eq!(retry, second);

    assert!(apply_result(
        &mut panel,
        &response(
            retry.kind,
            CommandStatus::DuplicateReplay,
            RECOVERED,
            RECOVERED
        )?
    ));
    assert!(panel_text(&panel).contains("The server confirmed the request"));
    assert!(panel.retry.is_none());
    assert_eq!(
        panel.selected_gem().ok_or("recovered gem")?.modifiers,
        [7, 0, 5]
    );
    panel.modifier = Some((0, 7));

    let refresh = request(&mut panel, Intent::Refresh, [0; 16]).ok_or("refresh raced recovery")?;
    assert!(!apply_result(
        &mut panel,
        &response(refresh.kind, CommandStatus::Accepted, &[], CURRENT)?
    ));
    assert_eq!(
        panel
            .confirmed_atelier
            .as_ref()
            .ok_or("current Atelier")?
            .revision,
        5
    );
    assert!(!gems::stage(&mut panel, Intent::Reshape, occurrence(4)));

    let refresh = request(&mut panel, Intent::Refresh, [0; 16]).ok_or("current refresh")?;
    assert!(apply_result(
        &mut panel,
        &response(refresh.kind, CommandStatus::Accepted, &[], RECOVERED)?
    ));
    review(&mut panel, 5, 5)?;
    Ok(())
}
