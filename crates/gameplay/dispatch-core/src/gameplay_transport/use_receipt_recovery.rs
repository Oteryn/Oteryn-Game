//! Receipts of the House and Guild routes.
pub mod house_command;
pub mod house_guild_command;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static MOVE_RECOVERY_TERMINAL_BUSY: std::cell::Cell<Option<super::HolderBusy>>;
}
