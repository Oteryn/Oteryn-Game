use crate::gameplay_transport::item_move::{ItemMoveStep, retry_sql_step};
use crate::gameplay_transport::{
    PendingCommand, WriteState, current_write, record_committed, record_unresolved,
    with_command_identity, with_command_write,
};

#[tokio::test]
async fn mint_write_state_routes_only_absent_retry_to_rejection() -> Result<(), String> {
    assert_eq!(current_write(), WriteState::not_issued());
    record_committed();
    assert_eq!(current_write(), WriteState::not_issued());

    let (absent, absent_write) =
        with_command_write(WriteState::not_issued(), async { retry_sql_step() }).await;
    assert_eq!(absent, ItemMoveStep::RetryPrecommitSql);
    assert_eq!(absent_write, WriteState::not_issued());

    let session = crate::foundation::GameSessionId::decode(&[
        1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
    ]).map_err(|error| format!("{error:?}"))?;
    let original = PendingCommand::from_wire(session, oteryn_protocol_oteryn::ClientCommandView {
        command_id: 1,
        command_type: oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        payload: &[0x2A],
    }).ok_or("command identity")?;
    let (committed, committed_write) = with_command_identity(
        original,
        with_command_write(WriteState::not_issued(), async {
            record_unresolved();
            assert_eq!(current_write(), WriteState::IssuedUnknown(original));
            record_committed();
            record_unresolved();
            retry_sql_step()
        }),
    ).await;
    assert_eq!(committed, ItemMoveStep::RetryReceiptSql);
    assert_eq!(committed_write, WriteState::Committed(()));
    Ok(())
}
