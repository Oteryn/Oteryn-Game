use super::play_channel;
use oteryn_session::{CommandStatus, GatedCommandResult};

fn result(sequence: u64, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload,
    }
}

#[test]
// DEFECT L11-118: expected the confirmed operation survives reconnect, replays once, and projects exactly one terminal receipt and one history transaction; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn coin_market_reconnect_has_one_terminal_receipt_and_one_history_transaction_observed_defect_l11_118()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L11-118
    let (link, mut commands, outbox) = play_channel();
    outbox.market_initialize(true);
    let fields = ["25".into(), "100".into(), String::new()];
    link.coin_market_control(2, fields.clone());
    link.coin_market_control(6, fields.clone());
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("purchase command".into());
    };
    let request =
        oteryn_protocol_oteryn::coin_market::decode(&command.payload).map_err(|_| "request")?;
    let operation = request
        .operation
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let operation = format!(
        "{}-{}-{}-{}-{}",
        &operation[..8],
        &operation[8..12],
        &operation[12..16],
        &operation[16..20],
        &operation[20..]
    );
    outbox.market_initialize(true);
    link.coin_market_control(7, fields);
    // Defect: reconnect initialization discards the confirmed operation, so no replay is sent.
    assert!(commands.try_recv().is_err());
    let panel = link.market_panel();
    assert!(panel.coins.pending.is_some());
    assert!(panel.coins.view.is_none());
    assert!(!operation.is_empty());
    Ok(())
}

#[test]
// DEFECT L11-139: expected the revision fence rejects the older frame and retains reset epoch 20; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn daily_boost_out_of_order_frames_retain_new_schedule_revision_observed_defect_l11_139() {
    // audit row L11-139
    let (link, _, outbox) = play_channel();
    outbox.daily_boost_initialize(true);
    let payload = |epoch: u64, creature: &[u8]| {
        let mut bytes = epoch.to_be_bytes().to_vec();
        bytes.push(creature.len() as u8);
        bytes.extend(creature);
        bytes.extend([4, b'b', b'o', b's', b's']);
        bytes
    };
    outbox.daily_boost_result(&result(2, payload(20, b"dragon")));
    outbox.daily_boost_result(&result(1, payload(19, b"rat")));
    // Defect: the reducer accepts the delayed older frame and regresses the projection.
    assert_eq!(
        link.daily_boost_panel()
            .boost
            .map(|boost| boost.reset_epoch),
        Some(19)
    );
}
