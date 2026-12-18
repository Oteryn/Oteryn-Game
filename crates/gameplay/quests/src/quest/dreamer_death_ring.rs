//! Crystal 201189f: the shared Death Ring room and its UID9234 reset.
use super::world_callbacks::Position;
pub const RESET: &str = "oteryn:quest-callback/dreamers-challenge-death-ring-reset";
pub const JOURNEY_RESET: &str = "oteryn:quest-callback/dreamers-challenge/entrance";
pub const ORDER_RANKS: [&str; 2] = [
    "oteryn:quest-progress/quest/u7_9/brotherhood_outfits/outfits",
    "oteryn:quest-progress/quest/u7_9/nightmare_outfits/outfits",
];
pub(crate) const ENTRANCE_TRACK: &str =
    "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s1";
pub const TREES: [Position; 3] = [
    Position {
        x: 32857,
        y: 32231,
        floor: -11,
    },
    Position {
        x: 32857,
        y: 32232,
        floor: -11,
    },
    Position {
        x: 32857,
        y: 32233,
        floor: -11,
    },
];
pub const DESTINATION: Position = Position {
    x: 32819,
    y: 32347,
    floor: -9,
};

pub fn reset_callback() -> super::world_callbacks::Callback {
    use super::world_callbacks::{Passage, Selector, Trigger};
    let mut callback = super::source_world_objects::uneasy_crystal();
    callback.key = RESET.into();
    callback.quest = super::dreamer_fire_bug::QUEST.into();
    callback.trigger = Trigger::StepIn;
    callback.selector = Selector {
        target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
        native: None,
        position: None,
        unique: Some(9234),
        action: None,
        appearance: None,
    };
    callback.storage.clear();
    callback.effects = Default::default();
    callback.effects.teleport_effect = Some(11);
    callback.passages = TREES
        .into_iter()
        .map(|position| Passage {
            require_state: false,
            position,
            appearance: 3636,
            replacement: None,
            create_on_close: None,
            if_present: false,
            replacement_passable: None,
        })
        .collect();
    callback.teleport = Some(DESTINATION);
    callback.sources=vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/dreamers_challenge_quest/movement_death_ring_teleport.lua:1-28".into()];
    callback
}

pub fn shared_reset(callback: &super::world_callbacks::Callback) -> bool {
    let mut expected = reset_callback();
    if callback.key == JOURNEY_RESET {
        expected.key = JOURNEY_RESET.into();
        expected.storage = vec![
            super::world_callbacks::Storage {
                set_if: None,
                add: None,
                read_only: false,
                track: "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s4".into(),
                minimum: 0,
                maximum: 0,
                set: 0,
                preserve: true,
                increment: false,
                at_least: false,
            },
            super::world_callbacks::Storage {
                set_if: None,
                add: None,
                read_only: false,
                track: ENTRANCE_TRACK.into(),
                minimum: 0,
                maximum: 1,
                set: 1,
                preserve: false,
                increment: false,
                at_least: true,
            },
        ];
    }
    *callback == expected
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn death_ring_reset_is_a_real_registered_step_with_three_source_trees() -> Result<(), String> {
        let callbacks = super::super::world_callbacks::load()?;
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == RESET)
            .ok_or("missing Death Ring reset caller")?;
        assert_eq!(callback.selector.unique, Some(9234));
        assert_eq!(
            callback.trigger,
            super::super::world_callbacks::Trigger::StepIn
        );
        assert_eq!(
            callback
                .passages
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>(),
            TREES
        );
        assert!(!callback.requires_durable_commit());
        Ok(())
    }
}
