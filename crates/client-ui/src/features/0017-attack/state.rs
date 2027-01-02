use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BattlePanel {
    pub metadata: super::PlayerMetadataState,
    pub open: bool,
    pub pending: bool,
    pub pending_command: Option<CombatCommand>,
    pub native_running: bool,
    pub shutdown: bool,
    /// Visible actors in arrival order, including non-attackable NPCs.
    pub visible_actors: Vec<WorldSpatialEntity>,
    pub rows: Vec<WorldSpatialEntity>,
    /// The server's state. [`BattlePanel::shown`] adds what the player asked for since.
    pub combat: Option<ActorCombatState>,
    /// The target and mode commands without an answer, oldest first.
    pub sent: std::collections::VecDeque<CombatCommand>,
    /// Commands whose new state came before their answer, oldest first.
    pub applied: std::collections::VecDeque<CombatCommand>,
    /// Accepted commands whose new state has not arrived yet.
    pub accepted: Vec<(CombatCommand, std::time::Instant)>,
    pub feedback: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Attack(EntityRef),
    Stop,
    Fight(FightMode),
    Chase(ChaseMode),
}
