//! S14b/S14c commands extend the existing leader listing and durable session owner.
#[path = "team_finder_members/actor.rs"]
mod actor;
#[path = "team_finder_members/commands.rs"]
mod commands;
#[path = "team_finder_members/handles.rs"]
mod handles;
#[path = "team_finder_members/projection.rs"]
mod projection;

pub use commands::execute;
pub use handles::SessionTeamFinderView;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RUNTIME_WAIT: std::sync::Arc<tokio::sync::Notify>;
}
