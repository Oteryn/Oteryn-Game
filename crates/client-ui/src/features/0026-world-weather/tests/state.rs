use super::*;
use oteryn_client_runtime::world_weather::WorldWeather;
#[test]
fn weather_replacement_intensity_and_floors() {
    let rain = |intensity| WorldWeather::Active {
        binding_token: [1; 32],
        absolute_slot: 0,
        kind: 3,
        intensity,
    };
    let mut state = None;
    protocol::apply(&mut state, rain(1));
    assert_eq!(overlay(state, 7), Some(([65, 105, 155], 24)));
    protocol::apply(&mut state, rain(3));
    assert_eq!(overlay(state, 0), Some(([65, 105, 155], 72)));
    assert_eq!(overlay(state, 8), None);
    assert_eq!(overlay(state, -1), None);
    protocol::apply(&mut state, WorldWeather::Unavailable);
    assert_eq!(overlay(state, 7), None);
    assert_eq!(overlay(None, 7), None);
    for kind in 1..=9 {
        let weather = WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind,
            intensity: 2,
        };
        assert_eq!(overlay(Some(weather), 7).is_some(), kind != 1);
    }
}

/// Wire kinds from `oteryn_protocol_oteryn::world_weather::WEATHER_KIND_MAX`.
#[test]
fn every_weather_kind_has_its_own_tint() {
    for (kind, name, color) in [
        (2, "cloudy, gray-blue", [100, 110, 125]),
        (3, "rain, blue", [65, 105, 155]),
        (4, "storm, dark blue", [45, 55, 90]),
        (5, "fog, pale gray", [195, 200, 205]),
        (6, "snow, icy white", [220, 235, 255]),
        (7, "blizzard, blue-white", [190, 215, 245]),
        (8, "heat haze, orange", [235, 175, 100]),
        (9, "sandstorm, ochre", [190, 145, 75]),
    ] {
        let weather = WorldWeather::Active {
            binding_token: [1; 32],
            absolute_slot: 0,
            kind,
            intensity: 2,
        };
        assert_eq!(overlay(Some(weather), 7), Some((color, 48)), "{name}");
    }
}
