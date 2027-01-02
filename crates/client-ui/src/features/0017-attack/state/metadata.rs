//! Bounded session observations for battle filters; never infer unknown player facts.
use oteryn_client_runtime::{
    combat::EntityRef,
    cui3::battle_metadata::{self, PlayerMetadata},
    server_mechanic::{CommandStatus, ServerMechanicCommand, ServerMechanicResponse},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerMetadataState {
    pub selected: bool,
    pub values: BTreeMap<EntityRef, PlayerMetadata>,
    pending: Vec<EntityRef>,
    pending_creatures: Vec<EntityRef>,
    summons: std::collections::BTreeSet<EntityRef>,
    last_query: Option<Instant>,
    cursor: usize,
    pub error: Option<&'static str>,
}
pub fn request(
    state: &mut PlayerMetadataState,
    visible: &[EntityRef],
    now: Instant,
) -> Option<ServerMechanicCommand> {
    request_page(state, visible, &[], now)
}

fn request_page(
    state: &mut PlayerMetadataState,
    visible: &[EntityRef],
    creatures: &[EntityRef],
    now: Instant,
) -> Option<ServerMechanicCommand> {
    if !state.selected
        || visible.is_empty()
        || !state.pending.is_empty()
        || state
            .last_query
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(1))
    {
        return None;
    }
    state.values.retain(|entity, _| visible.contains(entity));
    let start = state.cursor % visible.len();
    let refs = visible
        .iter()
        .cycle()
        .skip(start)
        .take(visible.len().min(battle_metadata::MAX_ENTRIES))
        .copied()
        .collect::<Vec<_>>();
    let pending_creatures = refs
        .iter()
        .copied()
        .filter(|entity| creatures.contains(entity))
        .collect::<Vec<_>>();
    let payload = if pending_creatures.is_empty() {
        battle_metadata::encode_query(&refs)?
    } else {
        battle_metadata::encode_actor_query(&refs)?
    };
    state.pending_creatures = pending_creatures;
    state.summons.retain(|entity| visible.contains(entity));
    state.cursor = (start + refs.len()) % visible.len();
    state.pending = refs;
    state.last_query = Some(now);
    state.error = None;
    Some(ServerMechanicCommand {
        capability: 17,
        command_type: battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY,
        payload,
    })
}
impl PlayerMetadataState {
    pub fn request_actors(
        &mut self,
        visible: &[EntityRef],
        creatures: &[EntityRef],
        now: Instant,
    ) -> Option<ServerMechanicCommand> {
        request_page(self, visible, creatures, now)
    }
    pub fn is_summon(&self, entity: EntityRef) -> bool {
        self.summons.contains(&entity)
    }
    pub fn retain_visible(&mut self, visible: &[EntityRef]) {
        self.values.retain(|entity, _| visible.contains(entity));
        self.summons.retain(|entity| visible.contains(entity));
    }
    pub fn new(selected: bool) -> Self {
        Self {
            selected,
            ..Self::default()
        }
    }
    pub fn send_failed(&mut self) {
        self.pending.clear();
        self.selected = false;
        self.error = Some("Player details unavailable: session ended");
    }
    /// The query was dropped unanswered; the players are asked for again.
    pub fn request_dropped(&mut self) {
        self.pending.clear();
    }
    pub fn status(&self) -> &str {
        if !self.pending.is_empty() {
            "Loading player details…"
        } else {
            self.error.unwrap_or("")
        }
    }
    pub fn finish(&mut self, response: &ServerMechanicResponse) {
        let expected = std::mem::take(&mut self.pending);
        let creatures = std::mem::take(&mut self.pending_creatures);
        if expected.is_empty() {
            return;
        }
        for entity in &expected {
            self.values.remove(entity);
            self.summons.remove(entity);
        }
        let refusal = match response.status {
            CommandStatus::Rejected => {
                Some("Player details request refused; Any filters include unknown players")
            }
            CommandStatus::DuplicateOutcomeExpired => {
                Some("Player details reply expired; Any filters include unknown players")
            }
            CommandStatus::Accepted | CommandStatus::DuplicateReplay => None,
        };
        if refusal.is_some() {
            self.error = refusal;
            return;
        }
        let decoded = if creatures.is_empty() {
            battle_metadata::decode_reply(&response.payload).map(|rows| (rows, Vec::new()))
        } else {
            battle_metadata::decode_actor_reply(&response.payload)
        };
        let Some((mut rows, summons)) = decoded else {
            self.error = Some("Invalid player details reply; Any filters include unknown players");
            return;
        };
        if rows.len() != expected.len()
            || rows.iter().any(|row| !expected.contains(&row.entity))
            || summons.iter().any(|entity| !creatures.contains(entity))
        {
            self.error = Some(
                "Player details reply did not match the requested players; Any filters include unknown players",
            );
            return;
        }
        self.summons.extend(summons);
        rows.retain(|row| !creatures.contains(&row.entity));
        self.error = rows
            .iter()
            .any(|row| row.vocation.is_none() || row.same_guild.is_none())
            .then_some("Some player details are unknown; Any filters include these players");
        self.values
            .extend(rows.into_iter().map(|row| (row.entity, row)));
    }
}
