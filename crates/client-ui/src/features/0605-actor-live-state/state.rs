use oteryn_client_runtime::combat::EntityRef;

#[derive(Debug, Default)]
pub struct ActorLiveState {
    pub selected: bool,
    pub follow_pending: bool,
    pub shield_pending: bool,
    pub follow: Option<EntityRef>,
    pub shield: Option<u32>,
}

impl ActorLiveState {
    pub fn finish_follow(&mut self, target: Option<EntityRef>) {
        if std::mem::take(&mut self.follow_pending) {
            self.follow = target;
        }
    }

    pub fn finish_shield(&mut self, capacity: Option<u32>) {
        if std::mem::take(&mut self.shield_pending) {
            self.shield = capacity.filter(|&amount| amount > 0);
        }
    }

    pub fn retain_visible(&mut self, visible: impl FnOnce(EntityRef) -> bool) {
        self.follow = self.follow.filter(|target| visible(*target));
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

    #[test]
    fn gap_0605_actor_live_state_reconciles_empty_and_ignores_unsolicited_replies() {
        let target = EntityRef {
            identity: [2; 16],
            generation: 5,
        };
        let mut state = ActorLiveState {
            selected: true,
            follow_pending: true,
            shield_pending: true,
            ..Default::default()
        };
        state.finish_follow(Some(target));
        state.finish_shield(Some(1));
        assert_eq!(state.follow, Some(target));
        assert_eq!(state.shield, Some(1));
        state.retain_visible(|_| false);
        assert_eq!(state.follow, None);
        state.finish_follow(Some(target));
        assert_eq!(state.follow, None);
        state.shield_pending = true;
        state.finish_shield(Some(0));
        assert_eq!(state.shield, None);
    }
}
