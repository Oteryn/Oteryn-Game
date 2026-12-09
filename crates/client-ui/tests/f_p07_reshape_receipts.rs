use oteryn_client_ui::wheel_allocation::{
    CommandStatus, Intent, WheelCommand, WheelPanel, WheelResponse, apply_result, atelier, gems,
    panel_text, request, wheel,
};

type Error = Box<dyn std::error::Error>;

// Reply payloads captured from serve_admitted in the P07 PostgreSQL reshape case.
// The capture uses the server reply after refusal and after the successor replays the committed receipt.
const CURRENT: &[u8] = &[
    8, 0, 16, 1, 26, 26, 10, 16, 123, 144, 46, 5, 236, 65, 243, 123, 67, 13, 193, 107, 152, 203,
    78, 19, 16, 1, 24, 0, 40, 4, 40, 2, 26, 24, 10, 16, 124, 121, 122, 146, 202, 39, 169, 133, 13,
    252, 17, 66, 62, 141, 18, 124, 16, 0, 24, 0, 40, 5, 26, 24, 10, 16, 138, 245, 41, 38, 34, 118,
    144, 252, 10, 56, 176, 41, 5, 152, 63, 120, 16, 0, 24, 0, 40, 4, 26, 26, 10, 16, 158, 80, 88,
    168, 71, 194, 204, 228, 10, 139, 182, 62, 188, 12, 7, 68, 16, 1, 24, 0, 40, 3, 40, 4, 26, 26,
    10, 16, 166, 11, 101, 94, 240, 56, 123, 207, 153, 108, 88, 36, 35, 179, 174, 164, 16, 1, 24, 0,
    40, 4, 40, 12, 26, 24, 10, 16, 188, 99, 229, 108, 94, 89, 212, 210, 41, 95, 224, 190, 86, 112,
    213, 202, 16, 0, 24, 0, 40, 4, 26, 24, 10, 16, 206, 13, 223, 92, 30, 212, 154, 231, 144, 94,
    16, 160, 185, 117, 225, 42, 16, 0, 24, 0, 40, 5, 26, 26, 10, 16, 227, 67, 136, 43, 246, 88,
    194, 57, 179, 23, 200, 194, 80, 220, 253, 164, 16, 1, 24, 0, 40, 5, 40, 13, 34, 6, 8, 0, 16, 0,
    24, 0, 34, 6, 8, 0, 16, 1, 24, 0, 34, 6, 8, 0, 16, 2, 24, 0, 34, 6, 8, 0, 16, 3, 24, 0, 34, 6,
    8, 0, 16, 4, 24, 0, 34, 6, 8, 0, 16, 5, 24, 0, 34, 6, 8, 0, 16, 6, 24, 0, 34, 6, 8, 0, 16, 7,
    24, 0, 34, 6, 8, 0, 16, 8, 24, 0, 34, 6, 8, 0, 16, 9, 24, 0, 34, 6, 8, 0, 16, 10, 24, 0, 34, 6,
    8, 0, 16, 11, 24, 0, 34, 6, 8, 0, 16, 12, 24, 0, 34, 6, 8, 0, 16, 13, 24, 0, 34, 6, 8, 0, 16,
    14, 24, 0, 34, 6, 8, 0, 16, 15, 24, 0, 34, 6, 8, 0, 16, 16, 24, 0, 34, 6, 8, 0, 16, 17, 24, 0,
    34, 6, 8, 0, 16, 18, 24, 0, 34, 6, 8, 0, 16, 19, 24, 0, 34, 6, 8, 0, 16, 20, 24, 0, 34, 6, 8,
    0, 16, 21, 24, 0, 34, 6, 8, 0, 16, 22, 24, 0, 34, 6, 8, 0, 16, 23, 24, 0, 34, 6, 8, 0, 16, 24,
    24, 0, 34, 6, 8, 0, 16, 25, 24, 0, 34, 6, 8, 0, 16, 26, 24, 0, 34, 6, 8, 0, 16, 27, 24, 0, 34,
    6, 8, 0, 16, 28, 24, 0, 34, 6, 8, 0, 16, 29, 24, 0, 34, 6, 8, 0, 16, 30, 24, 0, 34, 6, 8, 0,
    16, 31, 24, 0, 34, 6, 8, 0, 16, 33, 24, 0, 34, 6, 8, 0, 16, 34, 24, 0, 34, 6, 8, 0, 16, 35, 24,
    0, 34, 6, 8, 0, 16, 36, 24, 0, 34, 6, 8, 0, 16, 37, 24, 0, 34, 6, 8, 0, 16, 38, 24, 0, 34, 6,
    8, 0, 16, 39, 24, 0, 34, 6, 8, 0, 16, 40, 24, 0, 34, 6, 8, 0, 16, 41, 24, 0, 34, 6, 8, 0, 16,
    44, 24, 0, 34, 6, 8, 0, 16, 45, 24, 0, 34, 6, 8, 0, 16, 46, 24, 0, 34, 6, 8, 0, 16, 47, 24, 0,
    34, 6, 8, 0, 16, 48, 24, 0, 34, 6, 8, 1, 16, 0, 24, 0, 34, 6, 8, 1, 16, 1, 24, 0, 34, 6, 8, 1,
    16, 2, 24, 0, 34, 6, 8, 1, 16, 3, 24, 0, 34, 6, 8, 1, 16, 4, 24, 0, 34, 6, 8, 1, 16, 5, 24, 0,
    34, 6, 8, 1, 16, 42, 24, 0, 34, 6, 8, 1, 16, 43, 24, 0, 34, 6, 8, 1, 16, 44, 24, 0, 34, 6, 8,
    1, 16, 45, 24, 0, 34, 6, 8, 1, 16, 46, 24, 0, 34, 6, 8, 1, 16, 47, 24, 0, 34, 6, 8, 1, 16, 48,
    24, 0, 34, 6, 8, 1, 16, 49, 24, 0, 34, 6, 8, 1, 16, 50, 24, 0, 34, 6, 8, 1, 16, 51, 24, 0, 34,
    6, 8, 1, 16, 52, 24, 0, 34, 6, 8, 1, 16, 53, 24, 0, 34, 6, 8, 1, 16, 54, 24, 0, 34, 6, 8, 1,
    16, 55, 24, 0, 34, 6, 8, 1, 16, 56, 24, 0, 34, 6, 8, 1, 16, 57, 24, 0, 34, 6, 8, 1, 16, 58, 24,
    0, 34, 6, 8, 1, 16, 102, 24, 0, 34, 6, 8, 1, 16, 103, 24, 0, 34, 6, 8, 1, 16, 104, 24, 0, 34,
    6, 8, 1, 16, 105, 24, 0, 42, 12, 8, 0, 16, 200, 208, 7, 24, 0, 32, 1, 40, 5, 42, 12, 8, 1, 16,
    192, 132, 61, 24, 0, 32, 2, 40, 10, 42, 13, 8, 2, 16, 128, 155, 238, 2, 24, 1, 32, 1, 40, 5,
    50, 10, 8, 0, 16, 1, 24, 128, 137, 122, 32, 5, 50, 11, 8, 1, 16, 1, 24, 192, 150, 177, 2, 32,
    5, 50, 11, 8, 0, 16, 2, 24, 192, 150, 177, 2, 32, 15, 50, 11, 8, 1, 16, 2, 24, 128, 182, 220,
    5, 32, 15, 50, 11, 8, 0, 16, 3, 24, 128, 135, 167, 14, 32, 30, 50, 11, 8, 1, 16, 3, 24, 192,
    209, 225, 35, 32, 30, 58, 4, 8, 0, 16, 0, 58, 4, 8, 1, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 0,
    16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 1, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4,
    8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 64, 0, 72, 1, 80, 1,
    88, 5, 88, 7, 88, 10, 88, 15, 88, 22, 88, 27, 88, 30, 88, 32, 96, 1, 104, 0,
];
const REFUSED: &[u8] = &[
    8, 1, 16, 1, 26, 26, 10, 16, 123, 144, 46, 5, 236, 65, 243, 123, 67, 13, 193, 107, 152, 203,
    78, 19, 16, 1, 24, 0, 40, 4, 40, 2, 26, 24, 10, 16, 124, 121, 122, 146, 202, 39, 169, 133, 13,
    252, 17, 66, 62, 141, 18, 124, 16, 0, 24, 0, 40, 5, 26, 24, 10, 16, 138, 245, 41, 38, 34, 118,
    144, 252, 10, 56, 176, 41, 5, 152, 63, 120, 16, 0, 24, 0, 40, 4, 26, 26, 10, 16, 158, 80, 88,
    168, 71, 194, 204, 228, 10, 139, 182, 62, 188, 12, 7, 68, 16, 1, 24, 0, 40, 3, 40, 4, 26, 26,
    10, 16, 166, 11, 101, 94, 240, 56, 123, 207, 153, 108, 88, 36, 35, 179, 174, 164, 16, 1, 24, 0,
    40, 4, 40, 12, 26, 24, 10, 16, 188, 99, 229, 108, 94, 89, 212, 210, 41, 95, 224, 190, 86, 112,
    213, 202, 16, 0, 24, 0, 40, 4, 26, 24, 10, 16, 206, 13, 223, 92, 30, 212, 154, 231, 144, 94,
    16, 160, 185, 117, 225, 42, 16, 0, 24, 0, 40, 5, 26, 26, 10, 16, 227, 67, 136, 43, 246, 88,
    194, 57, 179, 23, 200, 194, 80, 220, 253, 164, 16, 1, 24, 0, 40, 5, 40, 13, 58, 4, 8, 0, 16, 0,
    58, 4, 8, 1, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 1,
    16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4,
    8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 64, 0, 72, 1, 80, 1, 88, 5, 88, 7, 88, 10, 88, 15, 88, 22, 88,
    27, 88, 30, 88, 32, 96, 1, 104, 0,
];
const RECOVERED: &[u8] = &[
    8, 0, 16, 2, 26, 26, 10, 16, 123, 144, 46, 5, 236, 65, 243, 123, 67, 13, 193, 107, 152, 203,
    78, 19, 16, 1, 24, 0, 40, 41, 40, 2, 26, 24, 10, 16, 124, 121, 122, 146, 202, 39, 169, 133, 13,
    252, 17, 66, 62, 141, 18, 124, 16, 0, 24, 0, 40, 5, 26, 24, 10, 16, 138, 245, 41, 38, 34, 118,
    144, 252, 10, 56, 176, 41, 5, 152, 63, 120, 16, 0, 24, 0, 40, 4, 26, 26, 10, 16, 158, 80, 88,
    168, 71, 194, 204, 228, 10, 139, 182, 62, 188, 12, 7, 68, 16, 1, 24, 0, 40, 3, 40, 4, 26, 26,
    10, 16, 166, 11, 101, 94, 240, 56, 123, 207, 153, 108, 88, 36, 35, 179, 174, 164, 16, 1, 24, 0,
    40, 4, 40, 12, 26, 24, 10, 16, 188, 99, 229, 108, 94, 89, 212, 210, 41, 95, 224, 190, 86, 112,
    213, 202, 16, 0, 24, 0, 40, 4, 26, 24, 10, 16, 206, 13, 223, 92, 30, 212, 154, 231, 144, 94,
    16, 160, 185, 117, 225, 42, 16, 0, 24, 0, 40, 5, 26, 26, 10, 16, 227, 67, 136, 43, 246, 88,
    194, 57, 179, 23, 200, 194, 80, 220, 253, 164, 16, 1, 24, 0, 40, 5, 40, 13, 58, 4, 8, 0, 16, 0,
    58, 4, 8, 1, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 1,
    16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 2, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 58, 4,
    8, 0, 16, 0, 58, 4, 8, 0, 16, 0, 64, 0, 72, 1, 80, 1, 88, 5, 88, 7, 88, 10, 88, 15, 88, 22, 88,
    27, 88, 30, 88, 32, 96, 1, 104, 0,
];
const GEM: [u8; 16] = [
    123, 144, 46, 5, 236, 65, 243, 123, 67, 13, 193, 107, 152, 203, 78, 19,
];
const ORIGINAL_MODIFIERS: [u16; 2] = [4, 2];
const RECOVERED_MODIFIERS: [u16; 2] = [41, 2];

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
                revision: 0,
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
    assert_eq!((sent.gem, sent.position), (GEM, 1));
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
    panel.select_gem(Some(GEM));
    panel.modifier = Some((0, ORIGINAL_MODIFIERS[0]));
    let first = review(&mut panel, 1, 1)?;

    assert!(apply_result(
        &mut panel,
        &response(first.kind, CommandStatus::Accepted, REFUSED, CURRENT)?
    ));
    assert!(panel_text(&panel).contains("The server refused the change"));
    assert_eq!(
        panel.selected_gem().ok_or("unchanged gem")?.modifiers,
        ORIGINAL_MODIFIERS
    );
    assert!(panel.retry.is_none());
    let second = review(&mut panel, 2, 1)?;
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
        RECOVERED_MODIFIERS
    );
    panel.modifier = Some((0, RECOVERED_MODIFIERS[0]));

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
        2
    );
    assert!(!gems::stage(&mut panel, Intent::Reshape, occurrence(4)));

    let refresh = request(&mut panel, Intent::Refresh, [0; 16]).ok_or("current refresh")?;
    assert!(apply_result(
        &mut panel,
        &response(refresh.kind, CommandStatus::Accepted, &[], RECOVERED)?
    ));
    review(&mut panel, 5, 2)?;
    Ok(())
}
