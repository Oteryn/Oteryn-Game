use crate::gameplay_transport::item_move::{ItemMoveStep, retry_sql_step};
use crate::gameplay_transport::{WriteState, advance_write, current_write, with_command_write};

#[tokio::test]
async fn mint_write_state_routes_only_absent_retry_to_rejection() {
    assert_eq!(current_write(), WriteState::Absent);
    advance_write(WriteState::Committed);
    assert_eq!(current_write(), WriteState::Absent);

    let (absent, absent_write) =
        with_command_write(WriteState::Absent, async { retry_sql_step() }).await;
    assert_eq!(absent, ItemMoveStep::RetryPrecommitSql);
    assert_eq!(absent_write, WriteState::Absent);

    let (committed, committed_write) = with_command_write(WriteState::Absent, async {
        advance_write(WriteState::Committed);
        advance_write(WriteState::Unresolved);
        retry_sql_step()
    })
    .await;
    assert_eq!(committed, ItemMoveStep::RetryReceiptSql);
    assert_eq!(committed_write, WriteState::Committed);
}

#[tokio::test]
async fn committed_mint_retry_postgres_case_is_route_less_safe() {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return;
    };
    let (step, write) = with_command_write(WriteState::Absent, async {
        advance_write(WriteState::Committed);
        retry_sql_step()
    })
    .await;
    assert_eq!(step, ItemMoveStep::RetryReceiptSql);
    assert_ne!(step, ItemMoveStep::RetryPrecommitSql);
    assert_eq!(write, WriteState::Committed);
}
