use oteryn_client_runtime::{combat::EntityRef, raw_feature::live_status::ManaShieldStatus};

#[derive(Debug, Clone, Copy)]
pub enum QueryError {
    Refused,
    Expired,
    InvalidReply,
    Unavailable,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ActorLiveState {
    pub selected: bool,
    pub follow_pending: bool,
    pub shield_pending: bool,
    pub follow: Option<Result<Option<EntityRef>, QueryError>>,
    pub shield: Option<Result<ManaShieldStatus, QueryError>>,
}

impl ActorLiveState {
    pub fn finish_follow(&mut self, target: Result<Option<EntityRef>, QueryError>) {
        if std::mem::take(&mut self.follow_pending) {
            self.follow = Some(target);
        }
    }

    pub fn finish_shield(&mut self, capacity: Result<ManaShieldStatus, QueryError>) {
        if std::mem::take(&mut self.shield_pending) {
            self.shield = Some(capacity);
        }
    }

    pub fn follow_target(&self) -> Option<EntityRef> {
        self.follow.and_then(Result::ok).flatten()
    }

    pub fn shield_capacity(&self) -> Option<ManaShieldStatus> {
        self.shield
            .and_then(Result::ok)
            .filter(|shield| shield.remaining > 0)
    }

    pub fn retain_visible(&mut self, visible: impl FnOnce(EntityRef) -> bool) {
        if let Some(Ok(target)) = &mut self.follow {
            *target = target.filter(|target| visible(*target));
        }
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
        state.finish_follow(Ok(Some(target)));
        let shield = ManaShieldStatus {
            remaining: 1,
            maximum: Some(3),
        };
        state.finish_shield(Ok(shield));
        assert_eq!(state.follow_target(), Some(target));
        assert_eq!(state.shield_capacity(), Some(shield));
        assert_eq!(
            super::super::view::shield_capacity(state.shield_capacity()).as_deref(),
            Some("1/3")
        );
        state.retain_visible(|_| false);
        assert_eq!(state.follow_target(), None);
        state.finish_follow(Ok(Some(target)));
        assert_eq!(state.follow_target(), None);
        state.shield_pending = true;
        state.finish_shield(Ok(ManaShieldStatus {
            remaining: 0,
            maximum: Some(0),
        }));
        assert_eq!(state.shield_capacity(), None);
    }
}
