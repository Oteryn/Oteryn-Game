use super::ArenaPanel;
pub use oteryn_client_runtime::arena::{DromeAction, DromeResult as DromeReply};
use oteryn_client_runtime::{
    arena::{self, ArenaAction},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Catalogue,
    Action(ArenaAction),
}

pub fn request(panel: &mut ArenaPanel, intent: Intent) -> Option<FeatureCommand> {
    if !panel.selected {
        panel.feedback = Some(tr!("Arena unavailable in this session"));
        return None;
    }
    // A click behind an automatic poll waits for its turn and never replaces an earlier one.
    if panel.polling || !panel.queued.is_empty() {
        if !panel.queued.contains(&intent) {
            panel.queued.push_back(intent);
        }
        return None;
    }
    send(panel, intent)
}

/// The next click that waited for an automatic poll.
pub fn request_queued(panel: &mut ArenaPanel) -> Option<FeatureCommand> {
    if panel.pending.is_some() {
        return None;
    }
    let intent = panel.queued.pop_front()?;
    send(panel, intent)
}

fn send(panel: &mut ArenaPanel, intent: Intent) -> Option<FeatureCommand> {
    if panel.pending.is_some() {
        return None;
    }
    let (kind, payload) = match intent {
        Intent::Catalogue => (arena::COMMAND_TYPE_ARENA_CATALOGUE, Vec::new()),
        Intent::Action(action) => {
            let Ok(payload) = arena::encode_match_request(action) else {
                panel.feedback = Some(tr!("Invalid reward selection"));
                return None;
            };
            (arena::COMMAND_TYPE_ARENA_MATCH, payload)
        }
    };
    panel.pending = Some(intent);
    panel.polling = false;
    panel.feedback = None;
    Some(FeatureCommand {
        capability: arena::CAPABILITY_ARENA_V1,
        kind,
        payload,
    })
}

pub fn apply_result(panel: &mut ArenaPanel, result: &GatedCommandResult) -> bool {
    let Some(kind) = panel.pending.take() else {
        return false;
    };
    panel.polling = false;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = Some(tr!("The server refused the arena request"));
        return false;
    }
    let valid = match kind {
        Intent::Catalogue => arena::decode_catalogue(&result.payload)
            .map(|rows| panel.challenges = rows)
            .is_ok(),
        Intent::Action(ArenaAction::Drome(_)) => DromeReply::decode(&result.payload)
            .and_then(|reply| {
                oteryn_client_runtime::arena::decode_drome_hazards(&result.payload)
                    .map(|hazards| (reply, hazards))
            })
            .map(|(reply, hazards)| {
                if panel.hazards != hazards {
                    panel.hazards_received_at =
                        (!hazards.entries.is_empty()).then(std::time::Instant::now);
                    panel.hazards = hazards;
                }
                panel.refreshed_at = Some(std::time::Instant::now());
                panel.drome = Some(reply);
            })
            .is_ok(),
        Intent::Action(_) => arena::decode_match_result(&result.payload)
            .map(|reply| panel.result = Some(reply))
            .is_ok(),
    };
    panel.feedback = if valid {
        None
    } else {
        Some(tr!("Invalid arena reply; refresh to retry"))
    };
    valid
}
