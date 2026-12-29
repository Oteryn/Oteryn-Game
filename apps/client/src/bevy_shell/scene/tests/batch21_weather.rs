//! Every weather the server can send, over the wire, in the pixels the map is drawn from.
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::live_client_tests::Server,
    owner::ActivePlay,
};
use oteryn_session::{
    test_support::wire::DomainSnapshot,
    world_weather::{
        CAPABILITY_WORLD_WEATHER_V1, DELTA_TYPE_WORLD_WEATHER_V1, SNAPSHOT_TYPE_WORLD_WEATHER_V1,
        STATE_DOMAIN_WORLD_WEATHER, WorldWeather, encode_world_weather,
    },
};
use std::time::{Duration, Instant};

const CLEAR: u8 = 1;
/// The kinds of `world_weather_v1.proto` that are not clear.
const KINDS: [(u8, &str); 8] = [
    (2, "clouds"),
    (3, "rain"),
    (4, "a storm"),
    (5, "fog"),
    (6, "snow"),
    (7, "a blizzard"),
    (8, "heat haze"),
    (9, "a sandstorm"),
];

fn weather(kind: u8, intensity: u8) -> TestResult<Vec<u8>> {
    encode_world_weather(WorldWeather::Active {
        binding_token: [7; 32],
        absolute_slot: u64::from(kind),
        kind,
        intensity,
    })
    .map_err(|error| format!("{error:?}").into())
}

/// Runs frames until the map is drawn from other pixels than `before`.
fn repainted(play: &mut ActivePlay, before: &[u8], name: &str) -> TestResult<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{name}: {error:?}"))?;
        let drawn = play.view.scene().atlas().rgba();
        if drawn != before {
            return Ok(drawn.to_vec());
        }
        if Instant::now() >= deadline {
            return Err(format!("the map does not change with {name}").into());
        }
        std::thread::yield_now();
    }
}

#[test]
fn no_weather_of_the_server_looks_like_clear_weather() -> TestResult {
    scenario(|| {
        let clear = weather(CLEAR, 1)?;
        let (mut play, mut server) = Server::admit(
            &[6, CAPABILITY_WORLD_WEATHER_V1],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_WEATHER,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_WORLD_WEATHER_V1,
                payload: &clear,
            }],
        )?;
        for _ in 0..10 {
            play.view
                .tick(&play.link)
                .map_err(|error| format!("{error:?}"))?;
        }
        let fair = play.view.scene().atlas().rgba().to_vec();

        let mut seen: Vec<(&str, Vec<u8>)> = vec![("clear weather", fair.clone())];
        let mut revision = 0;
        let mut send = |payload: &[u8]| {
            let base = revision;
            revision += 1;
            server.push(
                STATE_DOMAIN_WORLD_WEATHER,
                base,
                DELTA_TYPE_WORLD_WEATHER_V1,
                payload,
            )
        };
        for (kind, name) in KINDS {
            send(&weather(kind, 2)?)?;
            let drawn = repainted(&mut play, &fair, name)?;
            for (other, pixels) in &seen {
                assert!(*pixels != drawn, "{name} looks like {other}");
            }
            // A heavier one of its kind is another picture.
            send(&weather(kind, 3)?)?;
            repainted(&mut play, &drawn, name)?;
            seen.push((name, drawn));
            // Clear weather again leaves nothing of it.
            send(&clear)?;
            let deadline = Instant::now() + Duration::from_secs(30);
            while play.view.scene().atlas().rgba() != fair {
                assert!(Instant::now() < deadline, "{name} stays in clear weather");
                play.view
                    .tick(&play.link)
                    .map_err(|error| format!("{name}: {error:?}"))?;
                std::thread::yield_now();
            }
        }
        Ok(())
    })
}
