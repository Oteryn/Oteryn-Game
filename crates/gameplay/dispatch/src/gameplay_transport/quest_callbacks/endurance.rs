//! Endurance trials of the players who stand in their rooms, in Channel memory only.
//! The row that a passed trial opens owns the durable progress.
use super::*;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
#[cfg(test)]
#[allow(unused_imports)]
use world_callbacks::Endurance;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::endurance::Trials;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called by the source owner cycle; bounded by the players who stand in a trial.
    pub(in crate::gameplay_transport) fn beat_endurance_trials(
        &self,
        map: &BundleMap,
        runtime: &ChannelRuntimeV1,
    ) {
        let beats = {
            let Ok(mut trials) = self.states.quest_callbacks.endurance.lock() else {
                return;
            };
            if trials.0.is_empty() {
                return;
            }
            trials.beat(self.owner_now().get(), |actor, session| {
                runtime.player_control_facts(actor, session).ok()?;
                let at = native(runtime.read_actor_position(actor).ok()?.position())?;
                Some(Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                })
            })
        };
        for beat in beats {
            if let Some(effect) = beat.effect {
                map.facts.emit_movement_effect(tile(beat.at), effect);
            }
            if let Some(text) = beat.text {
                self.states
                    .server_messages
                    .send_current(beat.session, ServerMessage::Advance(text));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SECOND: u64 = 1_000_000;

    const fn at(x: u16) -> Position {
        Position {
            x,
            y: 31500,
            floor: -8,
        }
    }

    fn tar() -> Result<Endurance, serde_json::Error> {
        serde_json::from_value(serde_json::json!({
            "trial": "cults-of-tibia/tar",
            "areas": [{"minimum": {"x": 32737, "y": 31489, "floor": -8},
                "maximum": {"x": 32761, "y": 31512, "floor": -8}}],
            "seconds": 90, "effect": 16,
            "messages": [
                {"at_seconds": 30, "text": "warm"},
                {"at_seconds": 60, "text": "warm"},
                {"at_seconds": 90, "text": "unbearable", "effect": 5}
            ]
        }))
    }

    /// Crystal movements_tar.lua:42-72: beats every 2 seconds, lines at 30, 60 and 90.
    #[test]
    fn a_player_who_stays_passes_after_the_counted_beats() -> TestResult {
        let (_, actor, session) = runtime_with_player(0x71);
        let mut trials = Trials::default();
        trials.start((actor, session), &tar()?, 0);
        let mut lines = Vec::new();
        for beat in 0..60_u64 {
            assert_eq!(trials.next_due(), Some(beat * 2 * SECOND));
            // 45 beats count 90 seconds; the first one falls on the entry itself.
            assert_eq!(
                trials.passed(actor, session, "cults-of-tibia/tar"),
                beat >= 45
            );
            let beats = trials.beat(beat * 2 * SECOND, |_, _| Some(at(32750)));
            assert_eq!(beats.len(), 1);
            assert_eq!(beats[0].effect, Some(if beat == 44 { 5 } else { 16 }));
            lines.extend(beats[0].text.clone().map(|text| (beat, text)));
            assert!(
                trials
                    .beat(beat * 2 * SECOND + 1, |_, _| Some(at(32750)))
                    .is_empty()
            );
        }
        assert_eq!(
            lines,
            [
                (14, "warm".to_owned()),
                (29, "warm".to_owned()),
                (44, "unbearable".to_owned())
            ]
        );
        // The passed trial stays open outside the room, with a slow look at the player only.
        assert!(trials.beat(200 * SECOND, |_, _| Some(at(1))).is_empty());
        assert_eq!(trials.next_due(), Some(260 * SECOND));
        assert!(trials.beat(260 * SECOND, |_, _| Some(at(32750))).is_empty());
        assert!(trials.passed(actor, session, "cults-of-tibia/tar"));
        assert!(!trials.passed(actor, session, "cults-of-tibia/ice"));
        // A player who is gone leaves nothing behind.
        trials.beat(320 * SECOND, |_, _| None);
        assert!(trials.0.is_empty());
        Ok(())
    }

    #[test]
    fn leaving_the_room_before_the_end_starts_over() -> TestResult {
        let (_, actor, session) = runtime_with_player(0x72);
        let mut trials = Trials::default();
        trials.start((actor, session), &tar()?, 0);
        for beat in 0..44_u64 {
            trials.beat(beat * 2 * SECOND, |_, _| Some(at(32750)));
        }
        trials.beat(88 * SECOND, |_, _| Some(at(32762)));
        assert!(trials.0.is_empty());
        trials.start((actor, session), &tar()?, 100 * SECOND);
        trials.beat(100 * SECOND, |_, _| Some(at(32750)));
        assert!(!trials.passed(actor, session, "cults-of-tibia/tar"));
        // A pass that comes late counts one beat.
        assert_eq!(trials.beat(150 * SECOND, |_, _| Some(at(32750))).len(), 1);
        assert_eq!(trials.next_due(), Some(152 * SECOND));
        Ok(())
    }
}
