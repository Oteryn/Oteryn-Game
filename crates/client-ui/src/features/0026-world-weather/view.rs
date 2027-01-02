use oteryn_client_runtime::world_weather::WorldWeather;

/// What the sky lays over the map. Clear weather and heat haze lay nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clouds,
    Rain,
    Storm,
    Fog,
    Snow,
    Blizzard,
    Sandstorm,
}

/// The sky and its intensity, one to three. Native floors 0..=7 are outdoors.
#[must_use]
pub fn sky(weather: Option<WorldWeather>, floor: i16) -> Option<(Sky, u8)> {
    if !(0..=7).contains(&floor) {
        return None;
    }
    let WorldWeather::Active {
        kind, intensity, ..
    } = weather?
    else {
        return None;
    };
    Some((of_kind(kind)?, intensity.clamp(1, 3)))
}

/// Kinds as in `world_weather_v1.proto`.
#[must_use]
pub const fn of_kind(kind: u8) -> Option<Sky> {
    Some(match kind {
        2 => Sky::Clouds,
        3 => Sky::Rain,
        4 => Sky::Storm,
        5 => Sky::Fog,
        6 => Sky::Snow,
        7 => Sky::Blizzard,
        9 => Sky::Sandstorm,
        _ => return None,
    })
}
