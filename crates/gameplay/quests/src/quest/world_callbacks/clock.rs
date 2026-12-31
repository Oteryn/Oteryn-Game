//! Clock-only callbacks still require the personal fenced writer.
use super::Callback;

crate::quest::const_profile::profile! { "clock.json";
    FLOWER: u16 = flower: word,
    PICKED: u16 = picked: word,
    REGROWTH_MS: u32 = regrowth_ms: unsigned,
    FLOWER_COUNT: u16 = flower_count: word,
    LAST_INDEX: u8 = last_index: byte,
    FLOWER_ITEM: &'static str = flower_item: text,
}

impl Callback {
    /// Native rewards issued by a fenced movement command.
    pub fn has_fenced_step_reward(&self) -> bool {
        self.trigger == super::Trigger::StepIn
            && self.actor_kind == super::ActorKind::Player
            && self.requires_world_admission
            && self.effects.item_reward.is_some()
            && (self.selector.native.is_some()
                && self.effects.target_transform.is_some()
                && self
                    .key
                    .strip_prefix(super::witness::AMPHORA_PREFIX)
                    .is_some_and(|tail| {
                        tail.len() == 1
                            && tail.as_bytes()[0].is_ascii_digit()
                            && tail.as_bytes()[0] <= (b'0' + LAST_INDEX)
                    })
                || (self.selector.native.is_some()
                    && self.item_on_target.is_none()
                    && self
                        .effects
                        .item_reward_cycle
                        .as_deref()
                        .is_some_and(|track| {
                            self.clock_reward_epoch(track) && self.has_repeating_clock()
                        }))
                || self.is_tattered_feather_step()
                || self.is_foolish_pie_confiscation()
                || super::super::callback_permits::step_reward(self))
    }

    pub(super) fn is_foolish_pie_confiscation(&self) -> bool {
        if !self.key.starts_with(super::witness::PIE_PREFIX) {
            return false;
        }
        let Some(row) = super::witness::FOOLISH.get(&self.key) else {
            return false;
        };
        let (Some(pie), Some(empty)) = (&row.item_on_target, &row.effects.item_reward) else {
            return false;
        };
        self.quest == row.quest
            && self.selector.native == row.selector.native
            && self.item_on_target.as_ref().is_some_and(|input| {
                input.on_step && input.item == pie.item && input.count == pie.count
            })
            && self.effects.item_reward.as_ref().is_some_and(|reward| {
                reward.item == empty.item
                    && reward.count == empty.count
                    && reward.contents.is_empty()
            })
    }

    fn is_tattered_feather_step(&self) -> bool {
        if !self.key.starts_with(super::witness::FEATHER_PREFIX) {
            return false;
        }
        let Some(row) = super::witness::THREATENED.get(&self.key) else {
            return false;
        };
        self.quest == row.quest
            && self.selector.position.is_some()
            && self.selector.ordinal == row.selector.ordinal
            && self
                .effects
                .item_reward
                .as_ref()
                .zip(row.effects.item_reward.as_ref())
                .is_some_and(|(reward, expected)| {
                    reward.item == expected.item && reward.count == expected.count
                })
    }
    /// Each new native flower revision may grant again after its shared regrowth.
    pub fn has_fenced_regrowth_reward(&self) -> bool {
        self.trigger == super::Trigger::Use
            && self.actor_kind == super::ActorKind::Player
            && self.requires_world_admission
            && self
                .selector
                .native
                .as_ref()
                .is_some_and(|s| s.appearance == FLOWER)
            && self.effects.transform == Some(PICKED)
            && self.effects.reset_after_ms == Some(REGROWTH_MS)
            && self
                .effects
                .item_reward
                .as_ref()
                .is_some_and(|r| r.item == FLOWER_ITEM && r.count == FLOWER_COUNT)
            && self.effects.item_reward_cycle.is_none()
            && self
                .key
                .strip_prefix(super::witness::FLOWER_PREFIX)
                .is_some_and(|tail| {
                    tail.len() == 1 && (b'0'..=(b'0' + LAST_INDEX)).contains(&tail.as_bytes()[0])
                })
    }
    /// Item custody is fenced even when the source writes no personal progress.
    pub fn requires_durable_commit(&self) -> bool {
        self.has_personal_state()
            || self.shared_encounter_offering().is_some()
            || self.effects.shared_ritual.is_some()
            || super::super::dreamer_fire_bug::shared_input(self)
            || super::super::dreamer_carrot::shared_input(self)
            || super::super::world_contributions::pump_coal(self).is_some()
    }

    /// A command cannot manufacture a reward epoch without waiting on the SQL clock.
    pub fn clock_reward_epoch(&self, track: &str) -> bool {
        self.operations()
            .any(|operation| operation.track == track && operation.advances_reward_clock())
    }

    pub fn has_personal_state(&self) -> bool {
        self.has_state()
    }
}

#[cfg(test)]
#[path = "pie_guard_tests.rs"]
mod tests;
