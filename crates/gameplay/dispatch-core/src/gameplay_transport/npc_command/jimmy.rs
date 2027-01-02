//! Core part of `gameplay_transport::npc_command::jimmy`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

#[cfg(any(test, feature = "test-support"))]
use super::*;

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn jimmy_roster_for_fixture(&self) -> Result<Vec<ExactActorRef>, &'static str> {
        self.jimmy_assassins
            .lock()
            .map(|actors| actors.clone())
            .map_err(|_| "Jimmy roster")
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rooftop<'a> {
    pub assassin: &'a str,
    pub transition: &'a str,
    pub npc: &'a str,
    pub greeting: &'a str,
    pub x: (i32, i32),
    pub y: (i32, i32),
    pub kills: usize,
    pub floor: i16,
    pub stage: i64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ROOFTOP: std::sync::LazyLock<Rooftop<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/jimmy-rooftop.json"
    ))
    .expect("invalid jimmy-rooftop content")
});

pub fn npc() -> &'static str {
    ROOFTOP.npc
}

#[test]
fn loads_rooftop() {
    assert!(ROOFTOP.x.0 <= ROOFTOP.x.1);
}
