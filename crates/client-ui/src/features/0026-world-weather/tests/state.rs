use super::*;
use oteryn_client_runtime::world_weather::WorldWeather;

const fn active(kind: u8, intensity: u8) -> WorldWeather {
    WorldWeather::Active {
        binding_token: [1; 32],
        absolute_slot: 0,
        kind,
        intensity,
    }
}

#[test]
fn weather_replacement_intensity_and_floors() {
    let mut state = None;
    protocol::apply(&mut state, active(3, 1));
    assert_eq!(sky(state, 7), Some((Sky::Rain, 1)));
    protocol::apply(&mut state, active(3, 3));
    assert_eq!(sky(state, 0), Some((Sky::Rain, 3)));
    assert_eq!(sky(state, 8), None);
    assert_eq!(sky(state, -1), None);
    protocol::apply(&mut state, WorldWeather::Unavailable);
    assert_eq!(sky(state, 7), None);
    assert_eq!(sky(None, 7), None);
}

/// Wire kinds from `oteryn_protocol_oteryn::world_weather::WEATHER_KIND_MAX`.
#[test]
fn every_weather_kind_has_its_own_sky() {
    for (kind, expected) in [
        (1, None),
        (2, Some(Sky::Clouds)),
        (3, Some(Sky::Rain)),
        (4, Some(Sky::Storm)),
        (5, Some(Sky::Fog)),
        (6, Some(Sky::Snow)),
        (7, Some(Sky::Blizzard)),
        (8, None),
        (9, Some(Sky::Sandstorm)),
    ] {
        let seen = sky(Some(active(kind, 2)), 7);
        assert_eq!(seen, expected.map(|sky| (sky, 2)), "{kind}");
    }
}
