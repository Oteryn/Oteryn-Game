use oteryn_client_runtime::{combat::EntityRef, raw_feature::live_status::PlayerStatus};

#[derive(Debug, Default)]
pub struct PlayerStatusState {
    pub selected: bool,
    pending: Option<(EntityRef, bool)>,
    value: Option<(EntityRef, PlayerStatus)>,
}

impl PlayerStatusState {
    pub fn begin(&mut self, target: EntityRef) -> bool {
        if !self.selected || self.pending.is_some() {
            return false;
        }
        self.pending = Some((target, true));
        self.value = None;
        true
    }

    pub fn is_current(&self, target: EntityRef) -> bool {
        self.pending == Some((target, true))
    }

    pub fn finish(&mut self, target: EntityRef, value: Option<PlayerStatus>) {
        if let Some((pending, valid)) = self.pending
            && pending == target
        {
            self.pending = None;
            self.value = value.filter(|_| valid).map(|status| (target, status));
        }
    }

    pub fn retain_visible(&mut self, mut visible: impl FnMut(EntityRef) -> bool) {
        if let Some((target, valid)) = &mut self.pending
            && !visible(*target)
        {
            // Keep the request slot until the old command is drained or replies.
            *valid = false;
        }
        self.value = self.value.filter(|(target, _)| visible(*target));
    }

    pub fn value(&self) -> Option<(EntityRef, PlayerStatus)> {
        self.value
    }

    pub fn reset(&mut self) {
        *self = Self {
            selected: self.selected,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::raw_feature::live_status::PlayerPresence;

    #[test]
    fn gap_0600_player_status_reply_cannot_survive_leaving_and_reentering() {
        let player = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let status = PlayerStatus {
            presence: PlayerPresence::Away,
            no_logout: true,
        };
        let mut state = PlayerStatusState {
            selected: true,
            ..Default::default()
        };
        assert!(state.begin(player));
        state.retain_visible(|_| false);
        state.retain_visible(|_| true);
        assert!(!state.is_current(player));
        assert!(!state.begin(player));
        state.finish(player, Some(status));
        assert_eq!(state.value(), None);
        assert!(state.begin(player));
        state.finish(player, Some(status));
        assert_eq!(state.value(), Some((player, status)));
        state.retain_visible(|_| false);
        assert_eq!(state.value(), None);
    }
}
