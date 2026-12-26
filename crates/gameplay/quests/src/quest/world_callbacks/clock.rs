//! Clock-only callbacks still require the personal fenced writer.
use super::Callback;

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
                    .strip_prefix("oteryn:quest-callback/m44-lions-amphora-")
                    .is_some_and(|tail| {
                        tail.len() == 1
                            && tail.as_bytes()[0].is_ascii_digit()
                            && tail.as_bytes()[0] <= b'7'
                    })
                || self.is_tattered_feather_step()
                || self.is_foolish_pie_confiscation()
                || super::super::callback_permits::step_reward(self))
    }

    pub(super) fn is_foolish_pie_confiscation(&self) -> bool {
        self.quest == "oteryn:quest.what_a_foolish_quest"
            && self.selector.native.as_ref().is_some_and(|anchor| {
                anchor.ordinal == 0
                    && anchor.appearance == 103
                    && anchor.position.floor == -7
                    && anchor.position.y == 31787
                    && matches!(
                        (anchor.position.x, self.key.as_str()),
                        (33190, "oteryn:quest-callback/foolish-confiscate-pies-33190")
                            | (33191, "oteryn:quest-callback/foolish-confiscate-pies-33191")
                            | (33192, "oteryn:quest-callback/foolish-confiscate-pies-33192")
                    )
            })
            && self.item_on_target.as_ref().is_some_and(|input| {
                input.on_step && input.item == "oteryn:item.tibia.i119" && input.count == 1
            })
            && self.effects.item_reward.as_ref().is_some_and(|reward| {
                reward.item == "oteryn:item.tibia.i3135"
                    && reward.count == 1
                    && reward.contents.is_empty()
            })
    }

    fn is_tattered_feather_step(&self) -> bool {
        self.quest == "oteryn:quest.threatened_dreams_quest"
            && self.selector.position.is_some()
            && self.selector.ordinal == Some(0)
            && self.effects.item_reward.as_ref().is_some_and(|reward| {
                reward.item == "oteryn:item.tibia.i25244" && reward.count == 1
            })
            && self
                .key
                .strip_prefix("oteryn:quest-callback/authored-threatened-dreams/swan-feather-")
                .is_some_and(|number| matches!(number, "1" | "2" | "3" | "4" | "5"))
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
                .is_some_and(|s| s.appearance == 21388)
            && self.effects.transform == Some(21935)
            && self.effects.reset_after_ms == Some(60_000)
            && self
                .effects
                .item_reward
                .as_ref()
                .is_some_and(|r| r.item == "oteryn:item.tibia.i21389" && r.count == 1)
            && self.effects.item_reward_cycle.is_none()
            && self
                .key
                .strip_prefix("oteryn:quest-callback/m44-lions-flower-")
                .is_some_and(|tail| tail.len() == 1 && (b'0'..=b'7').contains(&tail.as_bytes()[0]))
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

#[test]
fn foolish_guards_confiscate_only_a_carried_pie_box() -> Result<(), String> {
    const TRACKS: &str = "oteryn:quest-progress/quest/u8_1/what_afoolish_quest";
    let callbacks = super::load()?;
    assert_eq!(
        callbacks
            .iter()
            .filter(|callback| callback.key.contains("foolish-confiscate-pies"))
            .count(),
        3
    );
    for x in 33190..=33192 {
        let key = format!("oteryn:quest-callback/foolish-confiscate-pies-{x}");
        let guard = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or_else(|| format!("missing pie guard {key}"))?;
        assert!(guard.has_fenced_step_reward(), "{key}");
        let anchor = guard.selector.native.as_ref().ok_or("guard tile")?;
        assert_eq!(
            (anchor.position.x, anchor.position.y, anchor.position.floor),
            (x, 31787, -7)
        );
        let input = guard.item_on_target.as_ref().ok_or("carried pie box")?;
        assert_eq!(
            (input.item.as_str(), input.count, input.on_step),
            ("oteryn:item.tibia.i119", 1, true)
        );
        assert!(
            input.alternatives.is_empty() && input.ingredients.is_empty(),
            "{key}"
        );
        let reward = guard.effects.item_reward.as_ref().ok_or("empty box")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i3135", 1)
        );
        // The mission stage is only read; a running timer of any length is cleared.
        assert_eq!(
            guard
                .storage
                .iter()
                .map(|op| (
                    op.track.clone(),
                    op.minimum,
                    op.maximum,
                    op.set,
                    op.preserve
                ))
                .collect::<Vec<_>>(),
            [
                (format!("{TRACKS}/questline"), 5, 5, 5, true),
                (format!("{TRACKS}/pie_box_timer"), 1, i64::MAX, 0, false),
            ],
            "{key}"
        );
    }
    Ok(())
}
